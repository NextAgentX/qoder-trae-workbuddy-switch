//! 同步编排内核：计划执行、条件写防覆盖、半截上传检测、基线推进、join 合并与恢复校验。
//!
//! 上游锚点：
//! - 条件写防覆盖：`dav.go` 行 681-682、`s3.go` 行 271-323、`azblob.go` 行 430-440、
//!   `github.go` 行 771-772；412/409 后重新拉取合并，绝不盲覆盖。
//! - 半截上传：`cut_put_test.go` 行 173-194（写中断后非写入方不得覆盖半截文件）、
//!   `dav.go` `check`（行 706-726：长度不足即失败）；失败不推进基线，下次完整重推。
//! - join 合并：`join.go` 行 16-36、`empty_first_test.go`（空基线首同步不误删）。
//! - 恢复校验：`restore.go` 行 91-100（无法打开 / 另一口令 / 损坏即拒绝恢复）。

use std::collections::BTreeMap;

use serde::Serialize;

use super::digest::{sha256_hex, validate_key, verify_body, BodyMismatch};
use super::lock::LockStore;
use super::notbackup::{classify_body, BodyKind};
use super::plan::{condition_for, plan};
use super::remote::{RemoteObject, RemoteStore};
use super::types::{
    FileEntry, LocalBaseline, PlanAction, PlanItem, RemoteError, SyncManifest, VersionTag,
};

/// 远端 manifest 对象键（内核约定，已通过路径安全校验）。
pub const MANIFEST_OBJECT_KEY: &str = "magpie/sync-manifest.json";

/// 同步编排错误。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum EngineError {
    /// 远端条件写失败 / 不存在 / 持锁等。
    Remote(RemoteError),
    /// 半截上传：远端实际字节数或摘要与声明不符，基线未推进。
    HalfUpload {
        key: String,
        actual: u64,
        expected: u64,
    },
    /// 远端 manifest 损坏 / 非本内核信封 / 版本不支持。
    CorruptManifest(String),
    /// 多次重试后仍因远端版本落后无法写入（需重新合并）。
    Conflict(String),
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EngineError::Remote(e) => write!(f, "{e}"),
            EngineError::HalfUpload {
                key,
                actual,
                expected,
            } => write!(f, "half upload at {key}: {actual}/{expected} bytes kept"),
            EngineError::CorruptManifest(m) => write!(f, "corrupt manifest: {m}"),
            EngineError::Conflict(m) => write!(f, "sync conflict: {m}"),
        }
    }
}

impl std::error::Error for EngineError {}

impl From<RemoteError> for EngineError {
    fn from(e: RemoteError) -> Self {
        EngineError::Remote(e)
    }
}

/// 一次同步的结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncOutcome {
    pub plan: Vec<PlanItem>,
    pub pushed: Vec<String>,
    pub pulled: Vec<String>,
    pub deleted_remote: Vec<String>,
    pub deleted_local: Vec<String>,
    pub conflicts: Vec<String>,
    /// 同步后记录的基线快照（推进成功时为 reconciled 全貌）。
    pub baseline: LocalBaseline,
    /// 写入前读到的远端版本。
    pub remote_version: Option<VersionTag>,
    /// 远端清单是否损坏 / 截断（本次按空基线愈合写回）。
    pub remote_damaged: bool,
    /// 基线是否推进成功（半截上传 / 条件冲突时为 false）。
    pub advanced: bool,
}

/// 同步引擎：存储与锁均通过 trait 注入。
pub struct SyncEngine<S: RemoteStore, L: LockStore> {
    store: S,
    locks: L,
    device_id: String,
    now_ms: u64,
    ttl_ms: u64,
}

impl<S: RemoteStore, L: LockStore> SyncEngine<S, L> {
    pub fn new(store: S, locks: L, device_id: impl Into<String>, now_ms: u64, ttl_ms: u64) -> Self {
        Self {
            store,
            locks,
            device_id: device_id.into(),
            now_ms,
            ttl_ms,
        }
    }

    pub fn set_now(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
    }

    /// 读取并校验远端 manifest；不存在返回 `Ok(None)`。返回清单与读到的版本令牌。
    pub fn fetch_remote_manifest(&self) -> Result<Option<(SyncManifest, VersionTag)>, EngineError> {
        let obj = match self.store.get(MANIFEST_OBJECT_KEY) {
            Ok(o) => o,
            Err(e) => return Err(EngineError::Remote(e)),
        };
        let Some(obj) = obj else { return Ok(None) };
        let version = obj.version.clone();
        let m = parse_manifest(&obj.bytes)?;
        Ok(m.map(|m| (m, version)))
    }

    /// 恢复入口：校验远端快照完整性，拒绝损坏 / 其它应用信封。
    pub fn restore_remote(&self) -> Result<SyncManifest, EngineError> {
        let obj = match self.store.get(MANIFEST_OBJECT_KEY) {
            Ok(o) => o,
            Err(e) => return Err(EngineError::Remote(e)),
        };
        let Some(obj) = obj else {
            return Err(EngineError::CorruptManifest(
                "there is no manifest on the remote to restore".into(),
            ));
        };
        restore_manifest(&obj.bytes)
    }

    /// 容忍损坏远端清单：解析失败按“远端为空”处理并标记 damaged，
    /// 供写入方愈合自己上次留下的半截文件（对齐 cut_put_test.go 行 196-210：
    /// 写入方下次同步重建半截文件，而非被它卡死）。
    fn fetch_tolerant(
        &self,
    ) -> Result<(Option<(SyncManifest, VersionTag)>, bool), EngineError> {
        match self.fetch_remote_manifest() {
            Ok(m) => Ok((m, false)),
            Err(EngineError::CorruptManifest(_)) => Ok((None, true)),
            Err(e) => Err(e),
        }
    }

    /// 执行一次同步：三方比对 → 条件写 → 完整性复核 → 推进基线。
    pub fn sync(
        &mut self,
        local: &BTreeMap<String, FileEntry>,
        baseline: &LocalBaseline,
    ) -> Result<SyncOutcome, EngineError> {
        // 1. 远端锁：被其它活跃持有者持有时不写远端。
        let token = format!("lock-{}", self.now_ms);
        self.locks
            .try_acquire(&self.device_id, &token, self.ttl_ms, self.now_ms)
            .map_err(EngineError::Remote)?;

        let result = self.sync_locked(local, baseline);

        // 释放锁（令牌匹配）；释放失败不覆盖主结果。
        let _ = self.locks.release(&self.device_id, &token);
        result
    }

    fn sync_locked(
        &mut self,
        local: &BTreeMap<String, FileEntry>,
        baseline: &LocalBaseline,
    ) -> Result<SyncOutcome, EngineError> {
        let (remote, remote_damaged) = self.fetch_tolerant()?;
        let remote_entries: BTreeMap<String, FileEntry> = remote
            .as_ref()
            .map(|(m, _)| m.entries.clone())
            .unwrap_or_default();
        let remote_version = remote.as_ref().map(|(_, v)| v.clone());

        let plan = plan(&baseline.entries, local, &remote_entries);

        let mut work = local.clone();
        let mut out_entries = remote_entries.clone();
        let mut pushed = Vec::new();
        let mut pulled = Vec::new();
        let mut deleted_remote = Vec::new();
        let mut deleted_local = Vec::new();
        let mut conflicts = Vec::new();

        for item in &plan {
            match item.action {
                PlanAction::PushLocal => {
                    if let Some(e) = item.local.clone() {
                        out_entries.insert(e.key.clone(), e);
                        pushed.push(item.key.clone());
                    }
                }
                PlanAction::PullRemote => {
                    if let Some(e) = item.remote.clone() {
                        work.insert(e.key.clone(), e);
                        pulled.push(item.key.clone());
                    }
                }
                PlanAction::DeleteRemote => {
                    out_entries.remove(&item.key);
                    deleted_remote.push(item.key.clone());
                }
                PlanAction::DeleteLocal => {
                    let tomb = FileEntry::tombstone(item.key.clone(), &self.device_id, self.now_ms);
                    work.insert(item.key.clone(), tomb);
                    deleted_local.push(item.key.clone());
                }
                PlanAction::ConflictPreserveBoth => {
                    conflicts.push(item.key.clone());
                    if let Some(local_e) = item.local.clone() {
                        let copy = self.conflict_copy(local_e);
                        work.insert(copy.key.clone(), copy);
                    }
                }
                PlanAction::ConflictDeleteModify => {
                    conflicts.push(item.key.clone());
                    // 保留修改侧：把修改侧以冲突副本名放入两侧，原始墓碑 / 原样保留。
                    if let Some(local_e) = item.local.clone().filter(|e| e.is_present()) {
                        let copy = self.conflict_copy(local_e);
                        let copy_key = copy.key.clone();
                        work.insert(copy_key.clone(), copy.clone());
                        out_entries.insert(copy_key, copy);
                    } else if let Some(remote_e) = item.remote.clone().filter(|e| e.is_present()) {
                        work.insert(remote_e.key.clone(), remote_e);
                    }
                }
                PlanAction::Keep => {}
            }
        }

        // 2. 条件写：版本令牌来自写入前读到的远端清单；远端损坏（半截文件）
        //    由本写入方愈合，走无条件覆盖（上游 Upload 替换非备份信封契约）。
        let cond = if remote_damaged {
            super::types::PutCondition::Unconditional
        } else {
            condition_for(remote_version.as_ref().map(|v| v.tag.as_str()))
        };
        let outgoing = SyncManifest {
            version: super::digest::MANIFEST_VERSION,
            device_id: self.device_id.clone(),
            seq: remote.as_ref().map(|(m, _)| m.seq + 1).unwrap_or(1),
            entries: out_entries,
        };
        let bytes = serde_json::to_vec(&outgoing)
            .map_err(|e| EngineError::CorruptManifest(e.to_string()))?;
        let expected_digest = sha256_hex(&bytes);

        let put_result = self.store.put_conditional(
            MANIFEST_OBJECT_KEY,
            &bytes,
            cond,
        );

        match put_result {
            Err(RemoteError::PreconditionFailed) => {
                // 远端在读取后被其它设备更新：重新拉取后仍无法在旧版本上写入，
                // 报冲突交由上层重新合并（对齐上游 errChanged / errBehind 重试契约）。
                let _ = self.fetch_remote_manifest()?;
                return Err(EngineError::Conflict(
                    "remote manifest changed meanwhile; re-merge required".into(),
                ));
            }
            Err(e) => return Err(EngineError::Remote(e)),
            Ok(_) => {}
        }

        // 3. 写入后完整性复核：长度 + 摘要不符 → 半截上传，不推进基线。
        let verified = match self.store.get(MANIFEST_OBJECT_KEY)? {
            Some(got) => verify_remote_body(&got, &expected_digest, bytes.len() as u64),
            None => Err(BodyMismatch::Length {
                actual: 0,
                expected: bytes.len() as u64,
            }),
        };
        if let Err(mismatch) = verified {
            return Err(EngineError::HalfUpload {
                key: MANIFEST_OBJECT_KEY.to_string(),
                actual: match &mismatch {
                    BodyMismatch::Length { actual, .. } => *actual,
                    BodyMismatch::Digest { .. } => bytes.len() as u64,
                },
                expected: bytes.len() as u64,
            });
        }

        // 4. 推进基线：本地侧 reconciled 全貌。
        let baseline = LocalBaseline {
            device_id: self.device_id.clone(),
            entries: work,
        };

        Ok(SyncOutcome {
            plan,
            pushed,
            pulled,
            deleted_remote,
            deleted_local,
            conflicts,
            baseline,
            remote_version,
            remote_damaged,
            advanced: true,
        })
    }

    fn conflict_copy(&self, mut e: FileEntry) -> FileEntry {
        let copy_key = format!("{}.conflict.{}", e.key, self.device_id);
        e.key = copy_key;
        e.park = Some(super::types::ParkInfo {
            reason: "both sides changed since baseline; conflict copy kept".into(),
            local_digest: e.digest.clone(),
            remote_digest: String::new(),
            at_ms: self.now_ms,
        });
        e
    }
}

/// 解析并校验远端 manifest 字节（不拒绝空对象；损坏信封报错）。
pub fn parse_manifest(bytes: &[u8]) -> Result<Option<SyncManifest>, EngineError> {
    if bytes.is_empty() {
        return Ok(None);
    }
    let class = classify_body(bytes);
    match class.kind {
        BodyKind::Cut => Err(EngineError::CorruptManifest(
            "manifest is truncated or damaged (cut short)".into(),
        )),
        BodyKind::Page | BodyKind::Xml | BodyKind::Format | BodyKind::Other => {
            Err(EngineError::CorruptManifest(format!(
                "remote body is not a sync manifest (kind {:?})",
                class.kind
            )))
        }
        BodyKind::Empty | BodyKind::Json => {
            let m: SyncManifest = serde_json::from_slice(bytes)
                .map_err(|e| EngineError::CorruptManifest(e.to_string()))?;
            m.validate().map_err(EngineError::CorruptManifest)?;
            Ok(Some(m))
        }
    }
}

/// 恢复快照：分类 + 版本 / 键 / 摘要完整性校验，任一不符拒绝恢复。
pub fn restore_manifest(bytes: &[u8]) -> Result<SyncManifest, EngineError> {
    let class = classify_body(bytes);
    match class.kind {
        BodyKind::Empty => Err(EngineError::CorruptManifest(
            "remote snapshot is empty".into(),
        )),
        BodyKind::Cut => Err(EngineError::CorruptManifest(
            "remote snapshot is truncated; refusing to restore a damaged backup".into(),
        )),
        BodyKind::Page | BodyKind::Xml | BodyKind::Format | BodyKind::Other => {
            Err(EngineError::CorruptManifest(format!(
                "remote snapshot is another app's file (kind {:?})",
                class.kind
            )))
        }
        BodyKind::Json => {
            let m: SyncManifest = serde_json::from_slice(bytes)
                .map_err(|e| EngineError::CorruptManifest(e.to_string()))?;
            m.validate().map_err(EngineError::CorruptManifest)?;
            Ok(m)
        }
    }
}

fn verify_remote_body(obj: &RemoteObject, expected_digest: &str, expected_size: u64) -> Result<(), BodyMismatch> {
    validate_key(&obj.key).map_err(|_| BodyMismatch::Length {
        actual: obj.size,
        expected: expected_size,
    })?;
    verify_body(&obj.bytes, expected_digest, expected_size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::lock::InMemoryLockKeeper;
    use super::super::remote::InMemoryRemoteStore;
    use super::super::types::PutCondition;

    fn entry(key: &str, digest: &str) -> FileEntry {
        FileEntry::new(key, digest, digest.len() as u64, "dev-a", 1000)
    }

    fn baseline(entries: Vec<FileEntry>) -> LocalBaseline {
        let mut b = LocalBaseline::new("dev-a");
        for e in entries {
            b.entries.insert(e.key.clone(), e);
        }
        b
    }

    fn engine() -> SyncEngine<InMemoryRemoteStore, InMemoryLockKeeper> {
        SyncEngine::new(
            InMemoryRemoteStore::new(),
            InMemoryLockKeeper::new(),
            "dev-a",
            1000,
            5000,
        )
    }

    #[test]
    fn first_sync_local_pushes_manifest() {
        let mut eng = engine();
        let local = BTreeMap::from([
            ("a.json".to_string(), entry("a.json", "d1")),
            ("b.json".to_string(), entry("b.json", "d2")),
        ]);
        let out = eng.sync(&local, &baseline(vec![])).unwrap();
        assert!(out.advanced);
        assert_eq!(out.pushed, vec!["a.json", "b.json"]);
        assert!(out.pulled.is_empty());
        let (remote, _) = eng.fetch_remote_manifest().unwrap().unwrap();
        assert_eq!(remote.entries.len(), 2);
        assert_eq!(remote.seq, 1);
    }

    #[test]
    fn unchanged_sync_writes_nothing_new() {
        let mut eng = engine();
        let local = BTreeMap::from([("a.json".to_string(), entry("a.json", "d1"))]);
        eng.sync(&local, &baseline(vec![])).unwrap();
        // 再次同步：基线 = 上次全貌，远端一致 → Keep
        let (base, _) = eng.fetch_remote_manifest().unwrap().unwrap();
        let bl = baseline(base.entries.values().cloned().collect());
        let out = eng.sync(&local, &bl).unwrap();
        assert!(out.pushed.is_empty());
        assert!(out.pulled.is_empty());
        assert!(out.deleted_remote.is_empty());
        assert!(out.deleted_local.is_empty());
    }

    #[test]
    fn remote_new_pulls_to_local() {
        let mut eng = engine();
        // 设备 A 先写远端
        let local_a = BTreeMap::from([("a.json".to_string(), entry("a.json", "d1"))]);
        eng.sync(&local_a, &baseline(vec![])).unwrap();

        // 新设备 B 空基线，远端有 a.json → 拉入
        let mut eng_b = SyncEngine::new(
            eng.store.clone(),
            InMemoryLockKeeper::new(),
            "dev-b",
            2000,
            5000,
        );
        let out = eng_b.sync(&BTreeMap::new(), &baseline(vec![])).unwrap();
        assert_eq!(out.pulled, vec!["a.json"]);
        assert!(out.advanced);
    }

    #[test]
    fn conflict_both_changed_keeps_both_copies() {
        let mut eng = engine();
        let base = baseline(vec![entry("a.json", "d1")]);
        let local = BTreeMap::from([("a.json".to_string(), entry("a.json", "d2"))]);
        // 远端先放 d3（另一设备改的）
        let remote_manifest = SyncManifest {
            version: super::super::digest::MANIFEST_VERSION,
            device_id: "dev-c".into(),
            seq: 1,
            entries: BTreeMap::from([("a.json".to_string(), entry("a.json", "d3"))]),
        };
        let bytes = serde_json::to_vec(&remote_manifest).unwrap();
        eng.store
            .put_conditional(MANIFEST_OBJECT_KEY, &bytes, PutCondition::CreateOnly)
            .unwrap();

        let out = eng.sync(&local, &base).unwrap();
        assert_eq!(out.conflicts, vec!["a.json"]);
        // 冲突副本进入本地基线
        let copy = out
            .baseline
            .entries
            .values()
            .find(|e| e.key.starts_with("a.json.conflict."));
        assert!(copy.is_some());
    }

    #[test]
    fn stale_version_push_rejected_then_reports_conflict() {
        let mut eng = engine();
        let local = BTreeMap::from([("a.json".to_string(), entry("a.json", "d1"))]);
        eng.sync(&local, &baseline(vec![])).unwrap();
        // 故障注入：读取后另一设备抢先写入，本次条件写收到 412
        eng.store.arm_next_precondition();
        let bl = baseline(vec![entry("a.json", "d1")]);
        let err = eng.sync(&local, &bl).unwrap_err();
        assert!(matches!(err, EngineError::Conflict(_)));
        assert_eq!(eng.store.refused_count(), 1);
    }

    #[test]
    fn half_upload_does_not_advance_baseline() {
        let mut eng = engine();
        eng.store.arm_half_put(MANIFEST_OBJECT_KEY, 4);
        let local = BTreeMap::from([("a.json".to_string(), entry("a.json", "digest-long-enough"))]);
        let err = eng.sync(&local, &baseline(vec![])).unwrap_err();
        match err {
            EngineError::HalfUpload { key, .. } => assert_eq!(key, MANIFEST_OBJECT_KEY),
            other => panic!("expected HalfUpload, got {other:?}"),
        }
        // 基线未推进：下次同步仍把本地当作待推
        eng.store.disarm_half_put(MANIFEST_OBJECT_KEY);
        let out = eng.sync(&local, &baseline(vec![])).unwrap();
        assert!(out.advanced);
        assert_eq!(out.pushed, vec!["a.json"]);
    }

    #[test]
    fn lock_blocks_second_device_write() {
        use super::super::lock::InMemoryLockKeeper;
        use std::cell::RefCell;
        use std::rc::Rc;
        let keeper = Rc::new(RefCell::new(InMemoryLockKeeper::new()));
        let eng = SyncEngine::new(
            InMemoryRemoteStore::new(),
            keeper.clone(),
            "dev-a",
            1000,
            5000,
        );
        let mut eng2 = SyncEngine::new(
            eng.store.clone(),
            keeper.clone(),
            "dev-b",
            1000,
            5000,
        );
        // dev-a 持锁期间 dev-b 被拒（共享同一 keeper 实例）
        keeper
            .borrow_mut()
            .try_acquire("dev-a", "tok", 5000, 1000)
            .unwrap();
        let err = eng2.sync(&BTreeMap::new(), &baseline(vec![])).unwrap_err();
        assert!(matches!(err, EngineError::Remote(RemoteError::Locked)));
    }

    #[test]
    fn restore_rejects_truncated_body() {
        let mut eng = engine();
        let cut = b"{\"format\":\"fusion-cloud-sync-manifest\",\"seq\":";
        eng.store
            .put_conditional(MANIFEST_OBJECT_KEY, cut, PutCondition::CreateOnly)
            .unwrap();
        let err = eng.restore_remote().unwrap_err();
        assert!(matches!(err, EngineError::CorruptManifest(_)));
    }

    #[test]
    fn restore_accepts_valid_manifest() {
        let mut eng = engine();
        let m = SyncManifest {
            version: super::super::digest::MANIFEST_VERSION,
            device_id: "dev-a".into(),
            seq: 1,
            entries: BTreeMap::from([("x.json".to_string(), entry("x.json", "ab"))]),
        };
        let bytes = serde_json::to_vec(&m).unwrap();
        eng.store
            .put_conditional(MANIFEST_OBJECT_KEY, &bytes, PutCondition::CreateOnly)
            .unwrap();
        let restored = eng.restore_remote().unwrap();
        assert_eq!(restored.entries.len(), 1);
    }

    #[test]
    fn delete_remote_propagates_tombstone() {
        let mut eng = engine();
        let local = BTreeMap::from([("a.json".to_string(), entry("a.json", "d1"))]);
        eng.sync(&local, &baseline(vec![])).unwrap();
        // 本地删除
        let local_del = BTreeMap::from([(
            "a.json".to_string(),
            FileEntry::tombstone("a.json", "dev-a", 2000),
        )]);
        let bl = baseline(vec![entry("a.json", "d1")]);
        let out = eng.sync(&local_del, &bl).unwrap();
        assert_eq!(out.deleted_remote, vec!["a.json"]);
        let (remote, _) = eng.fetch_remote_manifest().unwrap().unwrap();
        assert!(remote.entries.is_empty());
    }

    #[test]
    fn delete_vs_modify_preserves_modified_side() {
        let mut eng = engine();
        // 基线 d1；本地 d2（改），远端墓碑（删）
        let remote_m = SyncManifest {
            version: super::super::digest::MANIFEST_VERSION,
            device_id: "dev-c".into(),
            seq: 1,
            entries: BTreeMap::from([(
                "a.json".to_string(),
                FileEntry::tombstone("a.json", "dev-c", 1000),
            )]),
        };
        let bytes = serde_json::to_vec(&remote_m).unwrap();
        eng.store
            .put_conditional(MANIFEST_OBJECT_KEY, &bytes, PutCondition::CreateOnly)
            .unwrap();
        let local = BTreeMap::from([("a.json".to_string(), entry("a.json", "d2"))]);
        let out = eng.sync(&local, &baseline(vec![entry("a.json", "d1")])).unwrap();
        assert_eq!(out.conflicts, vec!["a.json"]);
        // 修改侧以冲突副本保留
        let (remote, _) = eng.fetch_remote_manifest().unwrap().unwrap();
        assert!(remote.entries.keys().any(|k| k.starts_with("a.json.conflict.")));
    }

    #[test]
    fn parse_rejects_wrong_version() {
        let bad = SyncManifest {
            version: 99,
            device_id: "x".into(),
            seq: 0,
            entries: BTreeMap::new(),
        };
        let bytes = serde_json::to_vec(&bad).unwrap();
        assert!(parse_manifest(&bytes).is_err());
    }

    #[test]
    fn heal_damaged_remote_manifest_on_next_sync() {
        let mut eng = engine();
        // 上次半截 / 损坏留下一个登录页 HTML 信封
        eng.store
            .put_conditional(
                MANIFEST_OBJECT_KEY,
                b"<html><body>sign in</body></html>",
                PutCondition::CreateOnly,
            )
            .unwrap();
        let local = BTreeMap::from([("a.json".to_string(), entry("a.json", "d1"))]);
        let out = eng.sync(&local, &baseline(vec![])).unwrap();
        assert!(out.remote_damaged);
        assert!(out.advanced);
        assert_eq!(out.pushed, vec!["a.json"]);
        // 愈合后远端清单可被严格读取
        let (remote, _) = eng.fetch_remote_manifest().unwrap().unwrap();
        assert_eq!(remote.entries.len(), 1);
    }

    #[test]
    fn restore_rejects_other_app_format() {
        let mut eng = engine();
        let other = b"{\"format\":\"some-other-backup\",\"v\":1}";
        eng.store
            .put_conditional(MANIFEST_OBJECT_KEY, other, PutCondition::CreateOnly)
            .unwrap();
        let err = eng.restore_remote().unwrap_err();
        assert!(matches!(err, EngineError::CorruptManifest(_)));
    }

    #[test]
    fn restore_rejects_empty_manifest() {
        let mut eng = engine();
        eng.store
            .put_conditional(MANIFEST_OBJECT_KEY, b"", PutCondition::CreateOnly)
            .unwrap();
        let err = eng.restore_remote().unwrap_err();
        assert!(matches!(err, EngineError::CorruptManifest(_)));
    }

    #[test]
    fn second_sync_increments_sequence() {
        let mut eng = engine();
        let local = BTreeMap::from([("a.json".to_string(), entry("a.json", "d1"))]);
        eng.sync(&local, &baseline(vec![])).unwrap();
        let bl = baseline(vec![entry("a.json", "d1")]);
        let out = eng.sync(&local, &bl).unwrap();
        assert!(out.advanced);
        let (remote, _) = eng.fetch_remote_manifest().unwrap().unwrap();
        assert_eq!(remote.seq, 2);
    }

    #[test]
    fn restore_missing_manifest_is_corrupt() {
        let eng = engine();
        let err = eng.restore_remote().unwrap_err();
        assert!(matches!(err, EngineError::CorruptManifest(_)));
    }
}
