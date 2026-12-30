//! Wave 2 FP-14：工作区 Profile 三合一（项目覆写 + 快照 + 情景）核心。
//!
//! 与正交的 `fusion_cfg_env::mode_state`（设备接入模式状态机）保持边界：本模块专注
//! **配置工作区 Profile 覆写合并、不可变快照与回滚、情景组合切换**，不碰设备模式。
//!
//! ## 子模块
//!
//! - [`model`]：[`WorkspaceProfile`] / [`Scenario`] / 引用、校验、路径规范化、
//!   规范化 JSON 与 SHA-256 工具。
//! - [`overlay`]：覆写合并引擎（RFC 7396 / 严格模式、数组策略、锁定键、继承环检测、
//!   脱敏审计 diff、防 TOCTOU 反打补丁）。
//! - [`snapshot`]：内容寻址不可变快照、完整性校验、保留数 GC、三方合并恢复计划。
//! - [`engine`]：激活事务四阶段状态机（CAS revision + pre-switch 自动快照 +
//!   Applying 中断恢复幂等回滚）。
//! - [`persist`]：原子写与损坏 fail-closed 读取基座（本模块自包含）。
//! - [`error`]：统一类型化错误。
//!
//! ## 上游锚点（固定 SHA 快照）
//!
//! - cc-switch `c4c6674d`：`src-tauri/src/services/profile.rs`（ProfileScope /
//!   ProfilePayload / snapshot_current / merge_scope_from / scope_captured / apply）；
//!   `src-tauri/src/commands/profile.rs`（PROFILE_LOCK / emit_profile_apply_events）。
//! - Magpie `1161d7fa`：`internal/profile/profile.go`（Profile / Snapshot / Apply /
//!   ApplyFields）；`internal/agent/agent.go`（Field / Follows / Own）。

pub mod engine;
pub mod error;
pub mod model;
pub mod overlay;
pub mod persist;
pub mod snapshot;

pub use engine::{
    ActiveProfileSet, ActiveStore, PendingSwitch, RecoveryAction, RecoveryOutcome,
    SwitchExecutor, SwitchPhase, SwitchPlan,
};
pub use error::ProfileError;
pub use model::{
    ArrayStrategy, MergeMode, ProfileRefs, ProfileRevision, Scenario, ValueKind,
    WorkspaceProfile, canonical_json, normalize_workspace, sha256_hex, validate_id,
    validate_name,
};
pub use overlay::{
    apply_overlays, apply_overlays_result, apply_revert_patch, ChangeEntry,
    MergeReport, OverlayPolicy, RemovedEntry, RevertOp, RevertPatch, resolve_extends_chain,
    ScopedOverlay,
};
pub use snapshot::{
    capture_snapshot, plan_restore, plan_restore_with_backup, RestoreOp, RestorePlan,
    RestorePolicy, Snapshot, SnapshotStore, verify_snapshot,
};
