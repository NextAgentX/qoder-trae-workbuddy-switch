//! 结构化错误类型 [`ConfigIoError`]。
//!
//! `code` 为稳定机读分类；`message` 为人类可读描述（**不含配置里的密钥 / 值原文片段**）；
//! `line` 携带预检失败的行号（若有）；`path` 携带出错目标路径。结构实现 `serde::Serialize`，
//! 可直接经 Tauri / HTTP 返回。

use serde::Serialize;
use std::path::PathBuf;

/// 稳定错误分类码。
pub mod codes {
    /// 整文件形状预检失败（语法错误 / 多文档 / 尾随垃圾 / 非 UTF-8 等）。
    pub const PRECHECK_FAILED: &str = "precheck_failed";
    /// CAS 前置哈希不符，或目标缺失但预期存在。
    pub const CAS_MISMATCH: &str = "cas_mismatch";
    /// 软链解析成环 / 跳数超限 / 逃逸出允许根目录。
    pub const SYMLINK_ESCAPE: &str = "symlink_escape";
    /// 文本配置内容含 NUL 字节。
    pub const NUL_BYTE: &str = "nul_byte";
    /// 多文件事务提交失败（内部错误、存储满、坏 manifest 等）。
    pub const TXN_FAILED: &str = "txn_failed";
    /// 启动恢复 / 写前恢复本身失败，fail-closed。
    pub const RECOVERY_FAILED: &str = "recovery_failed";
    /// 参数非法（空路径、空文件列表等）。
    pub const INVALID_ARG: &str = "invalid_arg";
    /// 文件系统 IO 错误。
    pub const IO: &str = "io";
    /// 落点逃逸出允许的根目录集合（fail-closed）。
    pub const ROOT_ESCAPE: &str = "root_escape";
    /// 等待跨进程排他文件锁超时。
    pub const LOCK_TIMEOUT: &str = "lock_timeout";
}

/// 统一配置 IO 错误。
#[derive(Debug, Clone, Serialize)]
pub struct ConfigIoError {
    /// 稳定错误分类码（见 [`codes`]）。
    pub code: String,
    /// 人类可读描述；不包含配置密钥 / 值原文。
    pub message: String,
    /// 预检失败所在行号（若解析器可得）。
    pub line: Option<usize>,
    /// 出错目标路径（若有）。
    pub path: Option<PathBuf>,
}

impl ConfigIoError {
    /// 构造一个结构化错误。
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            line: None,
            path: None,
        }
    }

    /// 附加出错路径。
    pub fn with_path(mut self, path: &std::path::Path) -> Self {
        self.path = Some(path.to_path_buf());
        self
    }

    /// 附加行号。
    pub fn with_line(mut self, line: Option<usize>) -> Self {
        self.line = line;
        self
    }
}

impl std::fmt::Display for ConfigIoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.path {
            Some(p) => write!(f, "[{}] {}: {}", self.code, p.display(), self.message),
            None => write!(f, "[{}] {}", self.code, self.message),
        }
    }
}

impl std::error::Error for ConfigIoError {}

impl From<std::io::Error> for ConfigIoError {
    fn from(e: std::io::Error) -> Self {
        Self::new(codes::IO, e.to_string())
    }
}
