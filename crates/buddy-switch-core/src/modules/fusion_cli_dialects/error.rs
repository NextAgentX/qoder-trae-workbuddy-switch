//! 方言层结构化错误。
//!
//! 错误消息**不回显** API Key / 令牌等敏感值：只携带类别码与无值的描述，
//! 与上游 cc-switch `AppError::Config` 的脱敏口径一致（见 `fusion_cfg_env::precheck`）。

use std::fmt;

/// 方言转换 / 预检失败的结构化错误。
#[derive(Debug, Clone)]
pub struct DialectError {
    /// 稳定错误类别码（发布后不得改名）。
    pub code: &'static str,
    /// 人类可读描述；不含密钥原文片段。
    pub message: String,
}

impl DialectError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// 形状 / 解析失败：fail-closed，调用方不得覆盖原文件。
    pub fn shape(message: impl Into<String>) -> Self {
        Self::new("dialect_shape", message)
    }

    /// 入参无效（id、URL、枚举档位等）。
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("dialect_invalid", message)
    }

    /// 目标客户端方言尚未接入该字段 / 位置。
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new("dialect_unsupported", message)
    }
}

impl fmt::Display for DialectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}]: {}", self.code, self.message)
    }
}

impl std::error::Error for DialectError {}

impl From<serde_json::Error> for DialectError {
    fn from(e: serde_json::Error) -> Self {
        Self::shape(format!("JSON 解析失败：{e}"))
    }
}

impl From<serde_yaml::Error> for DialectError {
    fn from(e: serde_yaml::Error) -> Self {
        Self::shape(format!("YAML 解析失败：{e}"))
    }
}

impl From<toml_edit::TomlError> for DialectError {
    fn from(e: toml_edit::TomlError) -> Self {
        Self::shape(format!("TOML 解析失败：{e}"))
    }
}
