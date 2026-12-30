//! Wave 6 轨道 D：备份恢复合并、`keysHere` 网关 Key 保护、跨 OS MCP 转换与
//! 插件/登录态恢复内核（COMP-25）。
//!
//! 本模块自包含：只依赖标准库与白名单 crate（`serde` / `serde_json`），
//! 不引用任何其它 `fusion_*` 模块。上游对照：
//!
//! - `internal/backup/backup.go` — `Bundle` / `Parts` / `Result` / `Restore` / `keysHere`
//! - `internal/library/cmdvars.go` / `envref.go` — 命令变量与引用语法
//! - `internal/library/mcp_os.go` / `mcp_here.go` / `mcp_local.go` — 跨 OS 启动方式搬运
//! - `internal/plugin/store.go` / `gituser.go` — 插件 spec 命名与展示
//! - `internal/cli/backup_cmd.go` — `restore` 参数矩阵

pub mod bundle;
pub mod carry;
pub mod keys;
pub mod names;
pub mod restore;

pub use bundle::{
    AccountGroup, Bundle, Key, LibraryBundle, Parts, PluginEntry, Provider, Result, Server, SignIns,
    SignInsResult, Start, Usage,
};
pub use carry::{
    foreign_start, home_env, home_here, home_of, home_var, join, leaves, leaving, same_start,
    same_written, start_here, start_os, to_agent, unwrapped, with, RefSyntax, TargetOs,
};
pub use keys::keys_here;
pub use names::{name, new_plugins, one_line, plugins_not_in_file, shown_names, shown_spec};
pub use restore::{
    apply_restore_plan, format_plugins_not_installed_line, parse_restore_args,
    parse_restore_args_preview, plan_restore, restore_plan_preview, LocalState, MockInstaller,
    NoopInstaller, PluginInstaller, RestoreArgs,
};
