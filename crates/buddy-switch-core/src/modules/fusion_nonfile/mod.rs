//! Magpie 非文件型 Agent 三类接入通道（主方案 `docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md` FP-02 COMP-04）。
//!
//! 三类通道统一实现 [`backend::AgentAdapterBackend`] 四阶段契约（`dry_run` / `apply` / `verify` / `restore`）：
//! 1. [`sqlite_channel::SqliteConfigChannel`]：SQLite 配置存储后端（只读快照与写前一致性备份、参数化 SQL、IMMEDIATE 事务、
//!    失败整体回滚与幂等恢复、跨进程互斥锁文件、WAL 保护）；
//! 2. [`import_link_channel::ImportLinkChannel`]：导入链接唤起通道（生成目标 App 深链如 `cindy://provider/import?v=1&data=...`、
//!    弹窗打开而非静默直写；`Added` 三态探测忠实移植上游 `func() (added, known bool)`：`nil` 或 `known=false` 一律为未知态，
//!    UI 显示“请在目标应用确认”，**绝不谎报“已接入”或“未接入”**）；
//! 3. [`local_api_channel::LocalApiChannel`]：本地运行 API 通道（Alma `localhost:23001` `/api/providers` 与 `/api/settings` 动态增删与恢复、
//!    Shelley Unix socket 候选探测与 `custom-models`/`profiles` 增删改及恢复；未运行时如实区分未知/未运行，绝不假装成功）。
//!
//! 另提供 [`registry::AgentRegistry`] 收口上游 109 个内置 `onMachine` Agent ID 与 4 类动态实例前缀生成规则
//! （`hermes#<profile>`、`omp#<profile>`、`<base>@wsl:<distro>`、`agentplug` `idOK` 插件 Agent），并做全局唯一性校验。
//!
//! 上游依据（固定 SHA `1161d7fa`）：
//! - `internal/agent/agent.go`（`Import func() string`、`Added func() (added, known bool)`、`Restore` 语义与 `known=false` 绝不等于未接入）；
//! - `internal/agent/alma.go`（`http://localhost:23001`、1500ms 超时、`/api/providers` POST/PUT/DELETE 与 `/api/providers/:id/models`、`/api/settings`
//!   的 `chat.defaultModel = "<providerId>:<model>"`、`almaPresetID = "magpie"`、`almaMade(p)` = `p.Name == "magpie"`、`repoint` 后重放模型列表、
//!   用户预设被 magpie 打开后 `alma.wasoff` 在 off 时关回）；
//! - `internal/agent/shelley.go`（`$SHELLEY_SOCKET` / `$XDG_CONFIG_HOME/shelley` / `~/.config/shelley` 下 `shelley.sock` 与 `shelley-2..5.sock` 共 5 候选、
//!   `http://shelley` HTTP over Unix socket、3s 超时与 16 MiB 体上限、`/api/custom-models` POST/PUT/DELETE、`/api/profiles` 默认 profile 恢复与
//!   `shelleyWasKey`/`shelleyTakeOut` stash）；
//! - `internal/agent/cindy.go`（`cindy://provider/import?v=1&data=<base64url>` 及 `CindyLink` JSON 载荷格式、`cindyHas` 只读 SQL）；
//! - `internal/agent/hermes.go`（`"hermes#" + name`）、`internal/agent/omp.go`（`"omp#" + name`）、`internal/agent/wsl.go`（`k.id + "@wsl:" + d.Name`）、
//!   `internal/agentplug/agentplug.go`（`idOK = ^[a-z0-9][a-z0-9._-]{0,63}$` 与 `pluggedAgents` 与内置 ID/别名冲突拒绝规则）。

pub mod backend;
pub mod builtin_ids_gen;
pub mod import_link_channel;
pub mod local_api_channel;
pub mod registry;
pub mod sqlite_channel;

pub use backend::{
    AddedStatus, AgentAdapterBackend, ApplyReceipt, BackendError, ChannelKind, ConnectPlan, DryRunPlan,
    RestoreReport, VerifyReport,
};
pub use registry::AgentRegistry;
