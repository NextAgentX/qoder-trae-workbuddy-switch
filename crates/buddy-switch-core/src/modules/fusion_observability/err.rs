//! FP-28 共享类型化错误（OTLP 可观测性 / 通知治理 / 外链隐私 / 离线手册）。
//!
//! 所有错误均为类型化变体，边界层（Tauri / HTTP / CLI）再转成各自对外形状。
//! 与上游 `internal/settings/otel.go` 的 `fmt.Errorf` 字符串错误不同，本仓核心层
//! 不 panic、不 `todo!`，非法输入一律返回 [`ObsError`]。

use std::path::PathBuf;

/// FP-28 融合可观测性模块统一错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObsError {
    /// 输入非法（空 key / 越界长度 / 非法 slug / 非法 ID 等）。
    InvalidInput(String),
    /// OTLP 端点非法（缺 scheme、带凭据 / 查询 / 片段、非 http/https）。
    Endpoint(String),
    /// OTLP header 名 / 值非法（禁止覆写 Content-Type / Host / Content-Length）。
    Header(String),
    /// Span / Metric / 链接 / 手册条目校验失败。
    Validation(String),
    /// 出站传输失败（mock 或真实 transport 回传）。
    Transport(String),
    /// 文件读写 / 序列化失败。
    Persistence(String),
    /// 持久化文件存在但内容损坏（已隔离到 `.corrupt-<ts>` 旁证）。
    Corrupt { path: PathBuf, source: String },
    /// 目标条目不存在。
    NotFound(String),
    /// 外链被安全策略拒绝（危险 scheme / 畸形地址 / 不安全中转包装）。
    LinkRejected(String),
}

impl std::fmt::Display for ObsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ObsError::InvalidInput(m) => write!(f, "输入非法：{m}"),
            ObsError::Endpoint(m) => write!(f, "OTLP 端点非法：{m}"),
            ObsError::Header(m) => write!(f, "OTLP header 非法：{m}"),
            ObsError::Validation(m) => write!(f, "校验失败：{m}"),
            ObsError::Transport(m) => write!(f, "出站传输失败：{m}"),
            ObsError::Persistence(m) => write!(f, "持久化失败：{m}"),
            ObsError::Corrupt { path, source } => {
                write!(f, "文件损坏（{}）：{source}", path.display())
            }
            ObsError::NotFound(m) => write!(f, "未找到：{m}"),
            ObsError::LinkRejected(m) => write!(f, "外链被拒绝：{m}"),
        }
    }
}

impl std::error::Error for ObsError {}

impl From<std::io::Error> for ObsError {
    fn from(e: std::io::Error) -> Self {
        ObsError::Persistence(e.to_string())
    }
}

impl From<serde_json::Error> for ObsError {
    fn from(e: serde_json::Error) -> Self {
        ObsError::Persistence(e.to_string())
    }
}
