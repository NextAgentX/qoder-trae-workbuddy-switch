//! COMP-02 基础实现：Stack 叠加引擎与直连/路由/Stack 模式切换、崩溃恢复状态内核。
//!
//! 本模块忠实移植 cc-switch 固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`
//! 上游 `src-tauri/src/mode/` 下的 `stack.rs`、`state.rs`、`contract.rs`、`operation.rs`
//! 的纯规则与状态模型；数据库、代理服务、文件系统副作用通过 trait 注入。
//!
//! 合入主仓时只需在 `buddy-switch-core` 的模块入口加一行：
//! `pub mod fusion_mode_stack;`
//! 后续可由 `fusion_cfg_env` 调用本内核；本轨道不改动 `fusion_cfg_env`。

pub mod contract;
pub mod fs;
pub mod model;
pub mod operation;
pub mod stack;
pub mod state;
pub mod switch;

pub use model::{AppType, Provider, ProviderMeta, StackModelEntry, DesktopModelRoute};
pub use state::{
    AppLiveState, Contract, LiveState, Mode, ModeState, Pending, PendingFile, PendingTarget,
    StackRoleBindings, StackRoleTarget, StackState, Written, STATE_VERSION,
};
pub use switch::{CoreConfig, ModeControllerCore};

/// 模块版本标识（与上游 `STATE_VERSION` 对齐）。
pub const MODULE_VERSION: u32 = STATE_VERSION;
