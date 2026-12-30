//! Wave 7 · P1：统一配置事务写盘与启动恢复入口 `fusion_config_io`。
//!
//! 本模块把方案 FP-01「配置保真底座」中已分散实现的能力串成一个可被宿主直接调用的
//! 统一入口：
//!
//! - 软链保护：写入前逐级解析软链到真实落点，事务 rename 替换真实目标文件，软链本身不破链；
//! - 形状预检：按显式指定或扩展名自动识别 TOML / JSON / YAML / DotEnv，写前整文件解析；
//! - CAS 前置哈希：可选 `expected_before_sha256`，忽略大小写比对，缺失即拒绝；
//! - 多文件事务 journal / 逆序回滚 / 崩溃恢复：复用 `fusion_txn_recovery` 的 begin/commit/
//!   `recover_txn_root`；写前先恢复上次未完成的残留事务；
//! - 启动恢复入口 [`recover_on_startup`]：供宿主启动时扫描清理崩溃残留；
//! - 非事务兼容包装：单文件快速原子写对接主仓 `config::atomic_write_bytes`。
//!
//! ## 线程与所有权约束
//!
//! 底层事务类型 `ActiveTxn` 内部持有 `Rc<dyn Fn(Duration)>`，**不是 `Send`**。本模块的全部
//! 入口都是同步函数，`ActiveTxn` 只活在函数栈内，**绝不跨 `.await` 持有，也绝不跨线程传递**。
//! 并发场景下每个线程在自己的闭包内独立调用 [`write_config_transactional`]。
//!
//! 错误与报告结构均实现 `serde::Serialize`，可直接经 Tauri / HTTP 返回；错误消息、`Debug`、
//! JSON 序列化都不回显配置里的密钥或值原文。

pub mod error;
pub mod locking;
pub mod options;
pub mod plan;
pub mod preview;
pub mod roots;
pub mod txn_write;

pub use error::ConfigIoError;
pub use locking::RootFileLock;
pub use options::{ConfigIoOptions, WriteItem};
pub use plan::{plan_config_write, ConfigWriteOutcome, PlannedTarget};
pub use preview::config_io_transaction_preview;
pub use roots::{
    validate_write_roots, write_config_transactional_in_roots, WriteRootPolicy,
};
pub use txn_write::{
    recover_on_startup, write_bytes_with_config_atomic, write_config_transactional,
    write_text_preserving_symlink,
};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_b1;
