//! Wave 8 执行内核（COMP-22 / COMP-27 / COMP-28）。
//!
//! 本模块只做「执行内核」：CLI 真实入口预检与帮助分派、Claude 会话目录搬迁的
//! 真实文件事务（Plan / Execute / 崩溃恢复 / Undo）、深链导入草稿事务与网页
//! fragment 导入桥。业务动作（起网关、写账号库、安装插件）一律不在本模块内触发。
//!
//! 边界：
//! - 只读调用 `fusion_cli_contract`（命令树 / help 契约）、`fusion_relocate`（slug
//!   编码规则）、`fusion_deeplink`（深链解析）、`crypto_at_rest`（落盘密封信封）。
//! - 不修改任何上述模块的源码；跨模块接线由主 Agent 统一收口。

pub mod cli_entry;
pub mod relocate_exec;
pub mod deeplink_txn;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
