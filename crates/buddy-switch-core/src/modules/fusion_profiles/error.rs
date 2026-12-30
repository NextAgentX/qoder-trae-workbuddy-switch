//! FP-14 统一错误类型（工作区 Profile 三合一）。
//!
//! 所有错误均为类型化变体，供覆写合并 / 快照 / 切换状态机三个子层共用；
//! 边界层（Tauri / HTTP）再把 [`ProfileError`] 转成各自的对外错误形状。

use std::path::PathBuf;

/// FP-14 模块错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileError {
    /// 输入非法（空 id / 名称、非法字符、越界路径等）。
    InvalidInput(String),
    /// `extends` 继承链成环（`chain` 为检测到的环上节点序列）。
    CycleDetected { chain: Vec<String> },
    /// 受保护 / 锁定键被低优先级覆写拒绝。
    ProtectedKey { path: String, source: String },
    /// CAS revision 冲突：期望 revision 与当前不一致，绝不覆盖。
    RevisionConflict { expected: u64, current: u64 },
    /// 目标 profile / 情景 / 快照不存在。
    NotFound(String),
    /// 绑定引用（provider / model / mcp / skill / prompt id）在注册表中缺失。
    ReferenceMissing { path: String, id: String },
    /// 互斥标签冲突：同一次切换激活的 profile 携带了同一标签。
    TagConflict { tags: Vec<String> },
    /// 文件读写 / 序列化失败。
    Persistence(String),
    /// 持久化文件存在但内容损坏（已隔离到 `.corrupt-<ts>` 旁证）。
    Corrupt { path: PathBuf, source: String },
    /// 三方合并恢复存在第三方修改与恢复目标冲突。
    RestoreConflict { conflicts: Vec<String> },
    /// 上一次切换尚未结束即发起新切换。
    AlreadyApplying(String),
    /// 反打补丁 / 快照校验时当前值哈希与记录不一致（TOCTOU 防护）。
    HashMismatch { expected: String, actual: String },
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProfileError::InvalidInput(m) => write!(f, "Profile 输入非法：{m}"),
            ProfileError::CycleDetected { chain } => {
                write!(f, "Profile 继承链成环：{}", chain.join(" → "))
            }
            ProfileError::ProtectedKey { path, source } => {
                write!(f, "受保护键 {path} 被来源 {source} 的覆写拒绝")
            }
            ProfileError::RevisionConflict { expected, current } => {
                write!(f, "revision 冲突：期望 {expected}，当前 {current}")
            }
            ProfileError::NotFound(m) => write!(f, "未找到：{m}"),
            ProfileError::ReferenceMissing { path, id } => {
                write!(f, "引用缺失：{path} 上的 {id} 不在注册表中")
            }
            ProfileError::TagConflict { tags } => {
                write!(f, "互斥标签冲突：{}", tags.join(", "))
            }
            ProfileError::Persistence(m) => write!(f, "Profile 持久化失败：{m}"),
            ProfileError::Corrupt { path, source } => {
                write!(f, "文件损坏（{}）：{source}", path.display())
            }
            ProfileError::RestoreConflict { conflicts } => {
                write!(f, "恢复存在冲突键：{}", conflicts.join(", "))
            }
            ProfileError::AlreadyApplying(m) => write!(f, "切换进行中：{m}"),
            ProfileError::HashMismatch { expected, actual } => {
                write!(f, "哈希不一致：期望 {expected}，实际 {actual}")
            }
        }
    }
}

impl std::error::Error for ProfileError {}

impl From<std::io::Error> for ProfileError {
    fn from(e: std::io::Error) -> Self {
        ProfileError::Persistence(e.to_string())
    }
}

impl From<serde_json::Error> for ProfileError {
    fn from(e: serde_json::Error) -> Self {
        ProfileError::Persistence(e.to_string())
    }
}
