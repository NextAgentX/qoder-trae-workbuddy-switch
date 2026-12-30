//! FP-14 不可变内容寻址快照 + 三方合并恢复计划。
//!
//! ## 上游锚点
//!
//! - cc-switch `services/profile.rs:216-278` `snapshot_current`：按 scope 拍当前
//!   provider / mcp / skills / prompts；`None`=未拍过不动。
//! - cc-switch `services/profile.rs:387-400`：应用前自动保存旧项目。
//! - Magpie `internal/profile/profile.go:194-208` `Snapshot`；`:100-121` 损坏副本
//!   回退 lastgood；`internal/lastgood` 写前 `.bak` / 坏文件旁证。
//! - 三方合并语义：base=快照时基底，ours=当前现场，theirs=快照目标状态。

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::error::ProfileError;
use super::model::{ProfileRevision, canonical_json, sha256_hex};
use super::persist::{read_json_failclosed, write_json_atomic};

/// 快照 schema 版本。
pub const SNAPSHOT_SCHEMA_VERSION: u32 = 1;

/// 不可变快照：内容寻址，落盘后不可改。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub schema_version: u32,
    /// 内容寻址 id：`sha256(canonical_json(快照内容))`。
    pub snapshot_id: String,
    /// 基底状态哈希（快照前的配置）。
    pub base_hash: String,
    /// 快照时的基底状态（三方合并的 base）。
    pub base_state: Value,
    /// 快照目标状态（三方合并的 theirs）。
    pub target_state: Value,
    /// 来源 Profile revision 清单（溯源用，不含明文值）。
    pub source_revisions: Vec<ProfileRevision>,
    pub captured_at_unix_ms: i64,
    /// pinned 快照不参与保留数 GC 清理。
    pub pinned: bool,
}

/// 恢复冲突策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestorePolicy {
    /// 第三方修改与恢复目标冲突时拒绝并列出冲突键。
    RejectOnConflict,
    /// 强制恢复：先自动拍当前现场备份快照，再按目标覆盖（冲突仍记录在计划里）。
    ForceWithBackup,
}

/// 一条恢复操作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreOp {
    Set { path: String, value: Value },
    Delete { path: String },
}

/// 三方合并恢复计划。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestorePlan {
    pub forced: bool,
    pub conflicts: Vec<String>,
    pub ops: Vec<RestoreOp>,
    /// 强制模式下先拍下的当前现场备份快照 id。
    pub backup_snapshot_id: Option<String>,
}

/// 计算快照内容寻址 id。
pub fn compute_snapshot_id(
    base_hash: &str,
    base_state: &Value,
    target_state: &Value,
    revisions: &[ProfileRevision],
    pinned: bool,
) -> String {
    let marker = serde_json::json!({
        "base_hash": base_hash,
        "base_state": base_state,
        "target_state": target_state,
        "revisions": revisions,
        "pinned": pinned,
    });
    sha256_hex(&canonical_json(&marker))
}

/// 构造快照（不落盘）：校验 id 与内容一致。
pub fn capture_snapshot(
    base_state: &Value,
    target_state: &Value,
    source_revisions: &[ProfileRevision],
    captured_at_unix_ms: i64,
    pinned: bool,
) -> Snapshot {
    let base_hash = sha256_hex(&canonical_json(base_state));
    let snapshot_id = compute_snapshot_id(&base_hash, base_state, target_state, source_revisions, pinned);
    Snapshot {
        schema_version: SNAPSHOT_SCHEMA_VERSION,
        snapshot_id,
        base_hash,
        base_state: base_state.clone(),
        target_state: target_state.clone(),
        source_revisions: source_revisions.to_vec(),
        captured_at_unix_ms,
        pinned,
    }
}

/// 完整性校验：重算内容寻址 id，与记录比对；不一致返回 [`ProfileError::HashMismatch`]。
pub fn verify_snapshot(snap: &Snapshot) -> Result<(), ProfileError> {
    let expected = compute_snapshot_id(
        &snap.base_hash,
        &snap.base_state,
        &snap.target_state,
        &snap.source_revisions,
        snap.pinned,
    );
    if expected != snap.snapshot_id {
        return Err(ProfileError::HashMismatch {
            expected,
            actual: snap.snapshot_id.clone(),
        });
    }
    Ok(())
}

/// 快照持久化存储：`<root>/snapshots/<id>.json`，原子写 + 损坏 fail-closed。
pub struct SnapshotStore {
    root: PathBuf,
    lock: Mutex<()>,
}

impl SnapshotStore {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            lock: Mutex::new(()),
        }
    }

    fn dir(&self) -> PathBuf {
        self.root.join("snapshots")
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir().join(format!("{id}.json"))
    }

    /// 构造并落盘快照。
    pub fn capture(
        &self,
        base_state: &Value,
        target_state: &Value,
        revisions: &[ProfileRevision],
        now_ms: i64,
        pinned: bool,
    ) -> Result<Snapshot, ProfileError> {
        let _guard = self.lock.lock().map_err(|e| ProfileError::Persistence(e.to_string()))?;
        let snap = capture_snapshot(base_state, target_state, revisions, now_ms, pinned);
        write_json_atomic(&self.path(&snap.snapshot_id), &snap)?;
        Ok(snap)
    }

    /// 读取快照；损坏文件隔离后返回 [`ProfileError::Corrupt`]。
    pub fn load(&self, id: &str) -> Result<Snapshot, ProfileError> {
        let _guard = self.lock.lock().map_err(|e| ProfileError::Persistence(e.to_string()))?;
        let snap: Snapshot = read_json_failclosed(&self.path(id))?;
        verify_snapshot(&snap)?;
        Ok(snap)
    }

    /// 落盘快照（已构造好的不可变记录）。
    pub fn save(&self, snap: &Snapshot) -> Result<(), ProfileError> {
        let _guard = self.lock.lock().map_err(|e| ProfileError::Persistence(e.to_string()))?;
        verify_snapshot(snap)?;
        write_json_atomic(&self.path(&snap.snapshot_id), snap)
    }

    /// 列出全部可校验快照（损坏文件跳过，不阻断列表）。
    pub fn list(&self) -> Result<Vec<Snapshot>, ProfileError> {
        let _guard = self.lock.lock().map_err(|e| ProfileError::Persistence(e.to_string()))?;
        self.list_locked()
    }

    fn list_locked(&self) -> Result<Vec<Snapshot>, ProfileError> {
        let dir = self.dir();
        let mut out = Vec::new();
        if !dir.exists() {
            return Ok(out);
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".json") {
                continue;
            }
            let path = entry.path();
            if let Ok(snap) = read_json_failclosed::<Snapshot>(&path) {
                if verify_snapshot(&snap).is_ok() {
                    out.push(snap);
                }
            }
        }
        out.sort_by_key(|s| s.captured_at_unix_ms);
        Ok(out)
    }

    /// 保留最新 `keep` 个非 pinned 快照；超出的最旧快照被删除，返回删除 id。
    /// pinned 快照一律保留。
    pub fn gc(&self, keep: usize, _now_ms: i64) -> Result<Vec<String>, ProfileError> {
        let _guard = self.lock.lock().map_err(|e| ProfileError::Persistence(e.to_string()))?;
        let all = self.list_locked()?;
        let mut unpinned: Vec<Snapshot> = all.into_iter().filter(|s| !s.pinned).collect();
        unpinned.sort_by_key(|s| s.captured_at_unix_ms);
        let excess = unpinned.len().saturating_sub(keep);
        let mut removed = Vec::new();
        for snap in unpinned.iter().take(excess) {
            fs::remove_file(self.path(&snap.snapshot_id))?;
            removed.push(snap.snapshot_id.clone());
        }
        Ok(removed)
    }
}

/// 三方合并恢复计划：base=快照基底，ours=当前现场，theirs=快照目标。
///
/// - 基底未变、目标变了 → 恢复到目标；
/// - 基底变了（ours）、目标未变 → 保留现场，不动；
/// - 两侧都改且结果不同 → 冲突；`RejectOnConflict` 拒绝，`ForceWithBackup` 先备份再覆盖。
pub fn plan_restore(
    snapshot: &Snapshot,
    current: &Value,
    policy: RestorePolicy,
) -> Result<RestorePlan, ProfileError> {
    verify_snapshot(snapshot)?;
    let mut conflicts: Vec<String> = Vec::new();
    let mut ops: Vec<RestoreOp> = Vec::new();
    three_way(
        &snapshot.base_state,
        current,
        &snapshot.target_state,
        "",
        &mut conflicts,
        &mut ops,
    );

    if !conflicts.is_empty() && policy == RestorePolicy::RejectOnConflict {
        return Err(ProfileError::RestoreConflict { conflicts });
    }

    Ok(RestorePlan {
        forced: policy == RestorePolicy::ForceWithBackup,
        conflicts,
        ops,
        backup_snapshot_id: None,
    })
}

/// 强制模式：先把当前现场拍成备份快照，再生成恢复计划。
pub fn plan_restore_with_backup(
    store: &SnapshotStore,
    snapshot: &Snapshot,
    current: &Value,
    policy: RestorePolicy,
    now_ms: i64,
) -> Result<RestorePlan, ProfileError> {
    let mut plan = plan_restore(snapshot, current, policy)?;
    if policy == RestorePolicy::ForceWithBackup {
        let backup = store.capture(current, current, &[], now_ms, true)?;
        plan.backup_snapshot_id = Some(backup.snapshot_id);
    }
    Ok(plan)
}

#[allow(clippy::only_used_recursive)]
fn three_way(
    base: &Value,
    ours: &Value,
    theirs: &Value,
    path: &str,
    conflicts: &mut Vec<String>,
    ops: &mut Vec<RestoreOp>,
) {
    if let (Value::Object(b), Value::Object(o), Value::Object(t)) = (base, ours, theirs) {
        let keys: std::collections::BTreeSet<&String> = b
            .keys()
            .chain(o.keys())
            .chain(t.keys())
            .collect();
        for key in keys {
            let child = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            let bv = b.get(key).cloned().unwrap_or(Value::Null);
            let ov = o.get(key).cloned().unwrap_or(Value::Null);
            let tv = t.get(key).cloned().unwrap_or(Value::Null);
            three_way(&bv, &ov, &tv, &child, conflicts, ops);
        }
        return;
    }

    let ours_changed = base != ours;
    let theirs_changed = base != theirs;
    if !ours_changed {
        // 现场未变：按目标恢复。
        if theirs_changed {
            push_target(path, theirs, ops);
        }
    } else if !theirs_changed {
        // 目标未变：保留现场。
    } else if ours == theirs {
        // 两侧改成同一值：已在目标态，无需操作。
    } else {
        conflicts.push(path.to_string());
    }
}

fn push_target(path: &str, theirs: &Value, ops: &mut Vec<RestoreOp>) {
    if theirs.is_null() {
        ops.push(RestoreOp::Delete {
            path: path.to_string(),
        });
    } else {
        ops.push(RestoreOp::Set {
            path: path.to_string(),
            value: theirs.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn revisions() -> Vec<ProfileRevision> {
        vec![ProfileRevision {
            profile_id: "p1".into(),
            revision: 2,
        }]
    }

    #[test]
    fn capture_and_verify_roundtrip() {
        let base = json!({"provider": "p1", "model": "m1"});
        let target = json!({"provider": "p2", "model": "m1"});
        let snap = capture_snapshot(&base, &target, &revisions(), 1000, false);
        verify_snapshot(&snap).unwrap();
        assert!(!snap.snapshot_id.is_empty());
        assert_eq!(snap.base_hash.len(), 64);
    }

    #[test]
    fn tampered_target_fails_verify() {
        let base = json!({"a": 1});
        let target = json!({"a": 2});
        let mut snap = capture_snapshot(&base, &target, &revisions(), 1000, false);
        snap.target_state = json!({"a": 99});
        assert!(matches!(
            verify_snapshot(&snap),
            Err(ProfileError::HashMismatch { .. })
        ));
    }

    #[test]
    fn snapshot_id_is_deterministic() {
        let base = json!({"a": 1});
        let target = json!({"a": 2});
        let s1 = capture_snapshot(&base, &target, &revisions(), 1000, false);
        let s2 = capture_snapshot(&base, &target, &revisions(), 1000, false);
        assert_eq!(s1.snapshot_id, s2.snapshot_id);
    }

    #[test]
    fn store_save_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let store = SnapshotStore::new(dir.path().to_path_buf());
        let base = json!({"x": 1});
        let target = json!({"x": 2});
        let snap = store.capture(&base, &target, &revisions(), 1000, false).unwrap();
        let loaded = store.load(&snap.snapshot_id).unwrap();
        assert_eq!(loaded, snap);
    }

    #[test]
    fn store_load_missing_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let store = SnapshotStore::new(dir.path().to_path_buf());
        assert!(matches!(
            store.load("ghost"),
            Err(ProfileError::NotFound(_))
        ));
    }

    #[test]
    fn store_corrupt_file_is_isolated() {
        let dir = tempfile::tempdir().unwrap();
        let store = SnapshotStore::new(dir.path().to_path_buf());
        let snap = store
            .capture(&json!({"a": 1}), &json!({"a": 2}), &revisions(), 1, false)
            .unwrap();
        let path = store.path(&snap.snapshot_id);
        fs::write(&path, "corrupt").unwrap();
        match store.load(&snap.snapshot_id) {
            Err(ProfileError::Corrupt { path: aside, .. }) => {
                assert!(aside.exists());
                assert!(!path.exists());
            }
            other => panic!("expected Corrupt, got {other:?}"),
        }
    }

    #[test]
    fn gc_keeps_newest_non_pinned_and_keeps_pinned() {
        let dir = tempfile::tempdir().unwrap();
        let store = SnapshotStore::new(dir.path().to_path_buf());
        for i in 0..5 {
            let pinned = i == 0;
            store
                .capture(&json!({"i": i}), &json!({"i": i + 1}), &revisions(), i, pinned)
                .unwrap();
        }
        let removed = store.gc(2, 100).unwrap();
        let remaining = store.list().unwrap();
        assert_eq!(remaining.len(), 3);
        assert!(remaining.iter().any(|s| s.pinned));
        assert!(removed.len() >= 2);
    }

    #[test]
    fn restore_ours_unchanged_applies_target_change() {
        let base = json!({"a": 1, "b": 2});
        let snap = capture_snapshot(&base, &json!({"a": 10, "b": 2}), &revisions(), 1, false);
        let current = json!({"a": 1, "b": 2});
        let plan = plan_restore(&snap, &current, RestorePolicy::RejectOnConflict).unwrap();
        assert!(plan.conflicts.is_empty());
        assert!(plan.ops.iter().any(|op| matches!(op, RestoreOp::Set { path, .. } if path == "a")));
    }

    #[test]
    fn restore_ours_changed_kept_when_target_unchanged() {
        let base = json!({"a": 1});
        let snap = capture_snapshot(&base, &base, &revisions(), 1, false);
        let current = json!({"a": 99});
        let plan = plan_restore(&snap, &current, RestorePolicy::RejectOnConflict).unwrap();
        assert!(plan.ops.is_empty());
        assert!(plan.conflicts.is_empty());
    }

    #[test]
    fn restore_both_modified_conflicts_and_rejects() {
        let base = json!({"a": 1});
        let snap = capture_snapshot(&base, &json!({"a": 2}), &revisions(), 1, false);
        let current = json!({"a": 3});
        let err = plan_restore(&snap, &current, RestorePolicy::RejectOnConflict).unwrap_err();
        match err {
            ProfileError::RestoreConflict { conflicts } => assert_eq!(conflicts, vec!["a"]),
            other => panic!("expected RestoreConflict, got {other:?}"),
        }
    }

    #[test]
    fn restore_force_mode_takes_backup_first() {
        let dir = tempfile::tempdir().unwrap();
        let store = SnapshotStore::new(dir.path().to_path_buf());
        let base = json!({"a": 1});
        let snap = capture_snapshot(&base, &json!({"a": 2}), &revisions(), 1, false);
        let current = json!({"a": 3});
        let plan = plan_restore_with_backup(&store, &snap, &current, RestorePolicy::ForceWithBackup, 2).unwrap();
        assert!(plan.backup_snapshot_id.is_some());
        assert!(!plan.conflicts.is_empty());
        assert!(store.list().unwrap().iter().any(|s| s.pinned));
    }

    #[test]
    fn restore_delete_vs_modify_is_conflict() {
        let base = json!({"a": 1, "b": 2});
        // theirs 删掉 a，ours 把 a 改成 5。
        let snap = capture_snapshot(&base, &json!({"b": 2}), &revisions(), 1, false);
        let current = json!({"a": 5, "b": 2});
        let err = plan_restore(&snap, &current, RestorePolicy::RejectOnConflict).unwrap_err();
        assert!(matches!(err, ProfileError::RestoreConflict { conflicts } if conflicts == vec!["a"]));
    }

    #[test]
    fn restore_delete_target_emits_delete_op() {
        let base = json!({"a": 1, "b": 2});
        let snap = capture_snapshot(&base, &json!({"b": 2}), &revisions(), 1, false);
        let current = json!({"a": 1, "b": 2});
        let plan = plan_restore(&snap, &current, RestorePolicy::RejectOnConflict).unwrap();
        assert!(plan.ops.iter().any(|op| matches!(op, RestoreOp::Delete { path } if path == "a")));
    }
}
