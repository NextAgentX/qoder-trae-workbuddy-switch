//! COMP-09 模块统一错误类型（按 AppType 分治的 FieldSpec 表单 Schema 后端 + CC-PRV-11 分页拉取）。
//!
//! 所有变体均为类型化错误；边界层（Tauri / HTTP / 前端表单）再把本错误转成各自的对外形状。
//! 错误文本一律不携带真实密钥、token 或 URL 中的凭据参数。

/// COMP-09 模块错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaError {
    /// 无法识别的 AppType 标识（别名表未命中）。
    UnknownAppType(String),
    /// Schema 注册表内缺少指定 AppType 的表单定义。
    SchemaNotFound(String),
    /// 字段定义自相矛盾（必填但默认值非法、枚举缺少选项等）。
    InvalidFieldSpec { key: String, reason: String },
    /// 输入值未通过字段校验（`field` 为字段键，`message` 为人类可读原因，不含敏感值）。
    ValidationFailed { field: String, message: String },
    /// 分页拉取上游返回可重试错误（429/5xx），重试预算耗尽。
    TransientFailure { status: u16, message: String },
    /// 分页拉取上游返回不可重试错误（4xx 除 429 外）。
    PermanentFailure(String),
    /// 游标 / 翻页令牌重复，判定死循环并中止。
    CursorLoop { cursor: String },
    /// 超过最大页数 / 最大条数护栏。
    GuardLimit(String),
    /// 序列化 / 反序列化失败。
    Persistence(String),
    /// 内置数据源（SQLite 等）访问失败。
    DataSource(String),
}

impl std::fmt::Display for SchemaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SchemaError::UnknownAppType(s) => write!(f, "不支持的应用标识: {s}"),
            SchemaError::SchemaNotFound(s) => write!(f, "未找到应用表单 Schema: {s}"),
            SchemaError::InvalidFieldSpec { key, reason } => {
                write!(f, "字段 {key} 定义非法: {reason}")
            }
            SchemaError::ValidationFailed { field, message } => {
                write!(f, "字段 {field} 校验失败: {message}")
            }
            SchemaError::TransientFailure { status, message } => {
                write!(f, "上游暂时不可用（HTTP {status}）: {message}")
            }
            SchemaError::PermanentFailure(m) => write!(f, "上游请求失败: {m}"),
            SchemaError::CursorLoop { cursor } => {
                write!(f, "分页游标重复，疑似死循环中止: 游标长度 {}", cursor.len())
            }
            SchemaError::GuardLimit(m) => write!(f, "分页护栏触发: {m}"),
            SchemaError::Persistence(m) => write!(f, "序列化失败: {m}"),
            SchemaError::DataSource(m) => write!(f, "数据源访问失败: {m}"),
        }
    }
}

impl std::error::Error for SchemaError {}

impl From<rusqlite::Error> for SchemaError {
    fn from(e: rusqlite::Error) -> Self {
        SchemaError::DataSource(e.to_string())
    }
}
