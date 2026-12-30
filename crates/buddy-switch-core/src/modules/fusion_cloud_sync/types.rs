//! 云同步内核数据模型：条目、清单、本地基线、同步计划动作与条件写描述。
//!
//! 字段语义对齐上游 Magpie `internal/davsync/davsync.go` 的 `state`（行 350-417）
//! 与 `version`（dav.go 行 39-57）：条目按摘要比对，远端版本令牌由后端 ETag /
//! blob SHA 提供；墓碑与 park 冲突信息随条目携带。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::digest::{validate_key, KeyError};

/// 远端版本令牌：WebDAV/S3/Azure 为 ETag，GitHub 为 blob SHA，Drive 为 revision 标签。
/// 上游 `version`（dav.go 行 39-57）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct VersionTag {
    /// 版本标识（ETag / blob SHA / revision id）；空表示后端未给版本。
    pub tag: String,
}

impl VersionTag {
    pub fn new(tag: impl Into<String>) -> Self {
        Self { tag: tag.into() }
    }
    pub fn is_empty(&self) -> bool {
        self.tag.is_empty()
    }
}

/// 条件写前置条件：映射到各后端的 `If-Match` / `If-None-Match` / GitHub `sha` 字段。
///
/// 上游契约：
/// - `CreateOnly`：仅当对象不存在时写入（WebDAV/S3/Azure `If-None-Match: *`，
///   GitHub 请求体不带 `sha`，Drive 按名查询不存在才创建）。
/// - `IfVersionMatch(v)`：仅当远端版本仍为 `v` 时覆盖（`If-Match: v`，GitHub
///   请求体 `"sha": v`，Drive 先读 meta 比对 revision）。
/// - `Unconditional`：不做版本前置（上游 S3 无条件降级路径的 blind 写，dav.go/
///   s3.go 行 296-320；本内核只在调用方明确选择时使用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PutCondition {
    /// 仅创建：对象必须不存在。
    CreateOnly,
    /// 仅当远端版本匹配给定令牌时覆盖。
    IfVersionMatch(String),
    /// 不做版本前置（可能覆盖并发写入，调用方负责）。
    Unconditional,
}

/// 单条目的冲突 / 挂起信息（对应上游 `park.go` 的 parked 记录与
/// `davsync.go` 的 `Replaced` 保留副本契约：冲突方内容绝不静默丢弃）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParkInfo {
    /// 冲突原因（上游 Notice 文案语义：双方自上次基线后都改 / 删改互撞）。
    pub reason: String,
    /// 本地一侧摘要。
    pub local_digest: String,
    /// 远端一侧摘要。
    pub remote_digest: String,
    /// 记录挂起时间（`now_ms` 注入）。
    pub at_ms: u64,
}

/// 同步空间内的一个逻辑文件条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// 逻辑路径键（已通过 `validate_key` 校验）。
    pub key: String,
    /// 内容 SHA-256 十六进制；墓碑条目为空串。
    pub digest: String,
    /// 字节长度；墓碑为 0。
    pub size: u64,
    /// 上次读取到的远端版本令牌；本地新建条目为 `None`。
    pub version: Option<VersionTag>,
    /// 最后写入 / 持有该条目的设备 id。
    pub owner_device: String,
    /// 删除墓碑：`true` 表示该条目在上次共同祖先之后被删除。
    pub deleted: bool,
    /// 墓碑时间戳（`now_ms` 注入）。
    pub deleted_at_ms: Option<u64>,
    /// 条目内容最后修改时间（`now_ms` 注入）。
    pub modified_at_ms: u64,
    /// 冲突挂起信息（若该条目处于冲突态）。
    pub park: Option<ParkInfo>,
}

impl FileEntry {
    /// 新建一个存活条目。
    pub fn new(
        key: impl Into<String>,
        digest: impl Into<String>,
        size: u64,
        owner_device: impl Into<String>,
        modified_at_ms: u64,
    ) -> Self {
        Self {
            key: key.into(),
            digest: digest.into(),
            size,
            version: None,
            owner_device: owner_device.into(),
            deleted: false,
            deleted_at_ms: None,
            modified_at_ms,
            park: None,
        }
    }

    /// 新建删除墓碑。
    pub fn tombstone(
        key: impl Into<String>,
        owner_device: impl Into<String>,
        deleted_at_ms: u64,
    ) -> Self {
        Self {
            key: key.into(),
            digest: String::new(),
            size: 0,
            version: None,
            owner_device: owner_device.into(),
            deleted: true,
            deleted_at_ms: Some(deleted_at_ms),
            modified_at_ms: deleted_at_ms,
            park: None,
        }
    }

    /// 条目是否存活（非墓碑）。
    pub fn is_present(&self) -> bool {
        !self.deleted
    }

    /// 校验条目键与内部一致性。
    pub fn validate(&self) -> Result<(), KeyError> {
        validate_key(&self.key)?;
        if self.deleted {
            if !self.digest.is_empty() || self.size != 0 {
                return Err(KeyError::Empty);
            }
        }
        Ok(())
    }
}

/// 同步计划动作（逐条目）。
///
/// 对齐上游 `plan.go` 的 `Do` 语义（`in` / `up` / `same` / `off`），并按本内核
/// 三方比对细化为删除传播与冲突保留动作。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanAction {
    /// 双方一致（同摘要或都未变），不动作。
    Keep,
    /// 仅本地新增 / 本地改动：推送本地到远端。
    PushLocal,
    /// 仅远端新增 / 远端改动：拉取远端到本地。
    PullRemote,
    /// 本地删除已生效：把墓碑传播到远端（远端删除）。
    DeleteRemote,
    /// 远端删除已生效：把墓碑传播到本地（本地删除）。
    DeleteLocal,
    /// 双方自基线后都新增 / 都改动且内容不同：保留双方（本地冲突副本 + 远端原样），挂起不丢数据。
    ConflictPreserveBoth,
    /// 一端删除、另一端修改：禁止静默删除修改端；保留修改侧，墓碑挂起待裁决。
    ConflictDeleteModify,
}

/// 一条计划条目：动作 + 两侧快照引用（本地 / 远端可能为 `None`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanItem {
    pub key: String,
    pub action: PlanAction,
    pub local: Option<FileEntry>,
    pub remote: Option<FileEntry>,
    /// 人类可读说明（对齐上游 Notice 文案，便于排查）。
    pub note: String,
}

impl PlanItem {
    pub fn new(key: impl Into<String>, action: PlanAction, note: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            action,
            local: None,
            remote: None,
            note: note.into(),
        }
    }
}

/// 远端清单：跨设备同步空间的当前全貌。字段名对齐上游 `state`（davsync.go）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncManifest {
    /// 清单主版本（`digest::MANIFEST_VERSION`）。
    pub version: u32,
    /// 最近一次写入该清单的设备 id。
    pub device_id: String,
    /// 单调递增更新序号（每次成功条件写后 +1）。
    pub seq: u64,
    /// 条目表（按键排序，确定性输出）。
    pub entries: BTreeMap<String, FileEntry>,
}

impl SyncManifest {
    pub fn new(device_id: impl Into<String>) -> Self {
        Self {
            version: super::digest::MANIFEST_VERSION,
            device_id: device_id.into(),
            seq: 0,
            entries: BTreeMap::new(),
        }
    }

    /// 校验清单版本与全部条目键。
    pub fn validate(&self) -> Result<(), String> {
        super::digest::validate_manifest_version(self.version)?;
        for (k, e) in &self.entries {
            if e.key != *k {
                return Err(format!("manifest key {k} does not match entry key {}", e.key));
            }
            e.validate().map_err(|err| format!("{k}: {err}"))?;
        }
        Ok(())
    }
}

/// 本地基线：上次成功同步时记录的共同祖先快照（三方比对的 base 侧）。
/// 上游 `lastSeen`（join.go 行 275-285）：远端文件作为上次基线被缓存，
/// 双方分歧都 against 它合并。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalBaseline {
    /// 基线所属设备 id。
    pub device_id: String,
    /// 基线条目快照（按键排序）。
    pub entries: BTreeMap<String, FileEntry>,
}

impl LocalBaseline {
    pub fn new(device_id: impl Into<String>) -> Self {
        Self {
            device_id: device_id.into(),
            entries: BTreeMap::new(),
        }
    }
}

/// 远端操作错误：状态码语义映射（404 → NotFound；409/412 → PreconditionFailed；
/// 持锁 → Locked；其它携带后端文案）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteError {
    /// 对象不存在（404 / S3 NoSuchKey / Drive 404 / GitHub 404）。
    NotFound,
    /// 条件写被拒：版本不符（412 PreconditionFailed / 409 Conflict），绝不盲覆盖。
    PreconditionFailed,
    /// 被其它活跃持有者持锁，本次不写远端。
    Locked,
    /// 其它后端错误（文案透传，不含凭据）。
    Other(String),
}

impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RemoteError::NotFound => write!(f, "remote object not found"),
            RemoteError::PreconditionFailed => {
                write!(f, "remote precondition failed: version changed meanwhile")
            }
            RemoteError::Locked => write!(f, "remote lock held by another active holder"),
            RemoteError::Other(msg) => write!(f, "remote error: {msg}"),
        }
    }
}

impl std::error::Error for RemoteError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_basic_construction_and_validation() {
        let e = FileEntry::new("a/b.json", "deadbeef", 12, "dev-1", 1000);
        assert!(e.is_present());
        assert!(e.validate().is_ok());
        let t = FileEntry::tombstone("a/b.json", "dev-1", 2000);
        assert!(!t.is_present());
        assert!(t.validate().is_ok());
    }

    #[test]
    fn tombstone_must_have_empty_digest() {
        let mut t = FileEntry::tombstone("x", "d", 1);
        t.digest = "x".to_string();
        assert!(t.validate().is_err());
    }

    #[test]
    fn manifest_validation_round_trip() {
        let mut m = SyncManifest::new("dev-1");
        m.entries.insert(
            "providers.json".to_string(),
            FileEntry::new("providers.json", "abc", 3, "dev-1", 1),
        );
        assert!(m.validate().is_ok());
        m.version = 99;
        assert!(m.validate().is_err());
    }

    #[test]
    fn manifest_key_mismatch_rejected() {
        let mut m = SyncManifest::new("dev-1");
        m.entries.insert(
            "wrong".to_string(),
            FileEntry::new("right", "abc", 3, "dev-1", 1),
        );
        assert!(m.validate().is_err());
    }

    #[test]
    fn condition_variants_are_distinct() {
        assert_eq!(PutCondition::CreateOnly, PutCondition::CreateOnly);
        assert_ne!(
            PutCondition::IfVersionMatch("v1".into()),
            PutCondition::Unconditional
        );
    }

    #[test]
    fn version_tag_empty_and_new() {
        assert!(VersionTag::new("").is_empty());
        assert!(!VersionTag::new("etag-1").is_empty());
        assert_eq!(VersionTag::new("v").tag, "v");
    }

    #[test]
    fn tombstone_nonzero_size_rejected() {
        let mut t = FileEntry::tombstone("x", "d", 1);
        t.size = 4;
        assert!(t.validate().is_err());
    }

    #[test]
    fn remote_error_display_carries_detail() {
        assert_eq!(RemoteError::NotFound.to_string(), "remote object not found");
        assert!(RemoteError::Other("boom".into()).to_string().contains("boom"));
        assert!(RemoteError::Locked.to_string().contains("holder"));
    }
}
