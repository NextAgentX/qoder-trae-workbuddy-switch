//! COMP-31 差分更新模块统一错误类型。
//!
//! 所有跨子模块返回的错误一律以 [`DeltaError`] 暴露；上层（Tauri / server）再映射为
//! 自己的错误信封。错误消息面向排障，不把内部路径原样泄露给最终用户。

use std::fmt;

/// 差分补丁链路中出现的错误。
#[derive(Clone, Debug)]
pub enum DeltaError {
    /// 清单 / 补丁 / Tree 等输入结构非法（JSON 解析失败、路径穿越、未知 kind 等）。
    Malformed(String),
    /// 文件系统 / 读盘 / 写盘 / fsync 失败。
    Io(String),
    /// 签名 / 哈希 / 平台 codesign 校验未通过（fail-closed）。
    Verify(String),
    /// zstd 差分帧编解码失败（损坏帧、字典不匹配、解压炸弹超预算等）。
    Codec(String),
    /// 请求 URL 的 host 不在官方白名单内（镜像拒绝）。
    NotAllowed(String),
    /// 产物字节数 / 块预算 / 窗口上限超出本模块策略阈值。
    Budget(String),
}

impl fmt::Display for DeltaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(reason) => write!(f, "malformed delta payload: {reason}"),
            Self::Io(reason) => write!(f, "delta IO error: {reason}"),
            Self::Verify(reason) => write!(f, "delta verification failed: {reason}"),
            Self::Codec(reason) => write!(f, "delta codec error: {reason}"),
            Self::NotAllowed(reason) => write!(f, "delta source refused: {reason}"),
            Self::Budget(reason) => write!(f, "delta budget exceeded: {reason}"),
        }
    }
}

impl std::error::Error for DeltaError {}

impl From<std::io::Error> for DeltaError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

impl From<serde_json::Error> for DeltaError {
    fn from(e: serde_json::Error) -> Self {
        Self::Malformed(e.to_string())
    }
}

impl From<String> for DeltaError {
    fn from(s: String) -> Self {
        Self::Codec(s)
    }
}

impl DeltaError {
    /// 便捷构造：Codec 错误。
    pub fn codec(reason: impl Into<String>) -> Self {
        Self::Codec(reason.into())
    }

    /// 便捷构造：Verify 错误。
    pub fn verify(reason: impl Into<String>) -> Self {
        Self::Verify(reason.into())
    }

    /// 便捷构造：Malformed 错误。
    pub fn malformed(reason: impl Into<String>) -> Self {
        Self::Malformed(reason.into())
    }
}
