//! # `fusion_cloud_sync` — 五后端云同步基础内核
//!
//! 双上游（Magpie `/ internal/davsync`）移植的纯逻辑 + 存储 / HTTP trait 注入内核：
//!
//! - 三路（base / local / remote）比对同步计划（`plan`）
//! - 双端异改冲突保留双方 / 挂起不丢数据，删改互撞保护修改侧
//! - 远端 SHA-256 摘要与 manifest 路径安全校验
//! - ETag / 版本条件写（`CreateOnly` / `IfVersionMatch` / `Unconditional`），
//!   412 / 409 绝不盲覆盖
//! - 半截 PUT / 截断上传检测：不推进基线，下次完整重推
//! - 远端锁 TTL 与释放；新设备 join 合并；快照恢复完整性校验
//! - 五后端（WebDAV 含坚果云 / S3 / Google Drive / Azure Blob / GitHub）
//!   URL、对象键、条件头 / 查询 / body 字段纯函数构造
//!
//! 本模块不发真实外网请求；存储与传输通过 [`remote::RemoteStore`] 与
//! [`lock::LockStore`] trait 注入，测试在内存 Mock 远端上验证全部并发 / 故障语义。
//!
//! 主仓挂载方式：`pub mod fusion_cloud_sync;`（与同级模块一致）。

pub mod backends;
pub mod ccswitch_v2;
pub mod digest;
pub mod engine;
pub mod lock;
pub mod notbackup;
pub mod plan;
pub mod remote;
pub mod types;

pub use backends::{BackendEndpoint, BackendKind};
pub use ccswitch_v2::{decrypt_ccswitch_v2, encrypt_ccswitch_v2, import_ccswitch_v2_json, is_ccswitch_encrypted};
pub use digest::{sha256_hex, validate_key, verify_body};
pub use engine::{EngineError, SyncEngine, SyncOutcome, MANIFEST_OBJECT_KEY};
pub use lock::{InMemoryLockKeeper, LockStore, RemoteLock};
pub use plan::plan;
pub use remote::{InMemoryRemoteStore, RemoteObject, RemoteStore};
pub use types::{
    FileEntry, LocalBaseline, ParkInfo, PlanAction, PlanItem, PutCondition, RemoteError,
    SyncManifest, VersionTag,
};
