//! Wave 6 轨道 G：`fusion_mig_undo` —— COMP-11 C-MIG 按表统计、insert/update 区分、
//! 事务 Undo 逆向恢复、会话游标/去重台账迁移内核、pluginLeft 重装恢复。
//!
//! 本模块自包含：只依赖标准库与白名单 crate（`serde` / `serde_json` / `sha2` /
//! `hmac` / `base64` / `urlencoding`），不引用任何其它 `fusion_*` 模块。
//!
//! 子模块：
//! - `schema`：上游固定 DDL 表元数据、主键、列名与 `app_type` 归一；
//! - `hash`：行规范序列化与 SHA-256 行哈希、自写 hex；
//! - `store`：`MigrationStore` 抽象 + 克隆后原子提交的 `InMemoryStore`；
//! - `stats`：按表统计与总量闭合；
//! - `engine`：迁移编排（insert/update/unchanged 区分、dry-run、台账生成）；
//! - `journal`：事务台账持久化与逆向 Undo（冲突保护、幂等、原子回滚）；
//! - `redact`：MCP env 脱敏、`SecretSink` 抽象、provider 秘密抽离；
//! - `session`：会话用量台账内存模型（rollup / sync 游标 / dedup）；
//! - `plugin_left`：Magpie `pluginLeft` 绑定保留/重装恢复状态机；
//! - `preview`：跨层预览与零偏差自检接口。

pub mod engine;
pub mod hash;
pub mod journal;
pub mod plugin_left;
pub mod preview;
pub mod redact;
pub mod schema;
pub mod session;
pub mod source_snapshot;
pub mod sqlite_runner;
pub mod stats;
pub mod store;
pub mod sqlite_store;
#[cfg(test)]
mod sqlite_tests;
#[cfg(test)]
mod b1_tests;

pub use engine::{parse_tables_json, run_migration, MigrationOutcome, TableRows};
pub use hash::{pk_key, row_hash};
pub use journal::{
    load_journal, save_journal, undo_batch, ConflictRecord, JournalEntry, MigrationBatchJournal,
    UndoConflictMode, UndoReport,
};
pub use plugin_left::{LeftRecord, PluginLeftStore, ProviderRec, TakeBackReport};
pub use preview::{migration_preview_with_stats, session_rescan_zero_drift_selftest};
pub use redact::{
    extract_provider_secrets, redact_mcp_env_json, redact_row_for_report, MockEncryptedSecretStore,
    SecretSink,
};
pub use schema::{normalize_app_type, MIGRATED_TABLE_COUNT, TABLE_SPECS};
pub use session::{LedgerModel, ScanMode, UsageRecord};
pub use source_snapshot::{
    create_encrypted_source_snapshot, discover_cc_switch_sources, open_encrypted_source_snapshot,
    DiscoveredSource, SnapshotReceipt,
};
pub use sqlite_runner::{
    run_sqlite_file_migration, undo_sqlite_file_migration, SqliteRunReport, UndoSqliteReport,
};
pub use stats::{MigrationReport, RedactedError, TableMigrationStat};
pub use store::{InMemoryStore, MigrationStore, PlannedWrite};
