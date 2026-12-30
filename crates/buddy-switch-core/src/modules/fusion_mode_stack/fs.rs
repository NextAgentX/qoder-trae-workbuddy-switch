//! 可注入的文件 IO 抽象与两种实现：内存文件系统 [`InMemoryFs`] 与真实沙箱目录
//! [`TempDirFs`]（RAII Drop 自动清理，不使用 `tempfile` crate）。
//!
//! 对应上游 `mode::operation.rs` 对 `read_current` / `stage` / `commit_staged` /
//! `delete_file` 的依赖；本内核把这些副作用收敛到一个 trait，核心纯逻辑保持同步、跨平台。

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::state::{LiveState, StateError};

/// `live-state.json` 在存储根目录下的文件名。
pub const STATE_FILE_NAME: &str = "live-state.json";

/// 文件 IO 错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    Io(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Io(msg) => write!(f, "文件操作失败: {msg}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// 文件存储抽象：读、原子写、删。状态文件与客户端文件都走这一层。
pub trait FileStore: Send + Sync {
    /// 读文件；不存在返回 `Ok(None)`。
    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, StoreError>;
    /// 原子写：先写临时文件再 rename，避免写一半崩溃留下半截目标文件。
    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), StoreError>;
    /// 删除文件；不存在视为成功。
    fn remove(&self, path: &Path) -> Result<(), StoreError>;
    /// 调试/重建用：导出全部现存文件（默认空实现，内存存储覆盖）。
    fn debug_dump(&self) -> Vec<(PathBuf, Vec<u8>)> {
        Vec::new()
    }
}

/// 内存文件系统：测试用，全部内容在一张表里。
#[derive(Debug, Default)]
pub struct InMemoryFs {
    files: Mutex<BTreeMap<PathBuf, Vec<u8>>>,
}

impl InMemoryFs {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<PathBuf, Vec<u8>>> {
        self.files.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl FileStore for InMemoryFs {
    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self.lock().get(path).cloned())
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
        self.lock().insert(path.to_path_buf(), bytes.to_vec());
        Ok(())
    }

    fn remove(&self, path: &Path) -> Result<(), StoreError> {
        self.lock().remove(path);
        Ok(())
    }

    fn debug_dump(&self) -> Vec<(PathBuf, Vec<u8>)> {
        self.lock()
            .iter()
            .map(|(path, bytes)| (path.clone(), bytes.clone()))
            .collect()
    }
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// 真实沙箱目录守卫：Drop 时递归删除整个目录。测试临时目录自写 RAII 清理。
#[derive(Debug)]
pub struct TempDirGuard {
    dir: PathBuf,
}

impl TempDirGuard {
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// 真实沙箱目录文件系统：根目录在系统临时目录下，路径唯一；`Drop` 守卫清理。
pub struct TempDirFs {
    guard: TempDirGuard,
}

impl TempDirFs {
    /// 在系统临时目录下创建唯一沙箱目录。
    pub fn new(tag: &str) -> Result<Self, StoreError> {
        let pid = std::process::id();
        let mut counter = 0u64;
        let dir = loop {
            let stamp = now_ms();
            let candidate = std::env::temp_dir().join(format!(
                "w5_{tag}_{pid}_{stamp}_{counter}"
            ));
            if !candidate.exists() {
                break candidate;
            }
            counter += 1;
        };
        std::fs::create_dir_all(&dir)
            .map_err(|err| StoreError::Io(err.to_string()))?;
        Ok(Self {
            guard: TempDirGuard { dir },
        })
    }

    /// 沙箱根目录。
    pub fn root(&self) -> &Path {
        self.guard.dir()
    }

    /// 把逻辑路径映射到沙箱内的真实路径：去掉前导 `/`，逐级拼接。
    fn local_path(&self, path: &Path) -> PathBuf {
        let mut parts: Vec<OsString> = path
            .components()
            .filter_map(|comp| match comp {
                std::path::Component::Normal(part) => Some(part.to_os_string()),
                _ => None,
            })
            .collect();
        if parts.is_empty() {
            parts.push(OsString::from("root"));
        }
        self.guard.dir.join(PathBuf::from(parts[0].clone()))
    }
}

impl FileStore for TempDirFs {
    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, StoreError> {
        let local = self.local_path(path);
        match std::fs::read(&local) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(StoreError::Io(err.to_string())),
        }
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
        let local = self.local_path(path);
        if let Some(parent) = local.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| StoreError::Io(err.to_string()))?;
        }
        let tmp = local.with_extension(format!(
            "tmp.{}",
            now_ms()
        ));
        std::fs::write(&tmp, bytes).map_err(|err| StoreError::Io(err.to_string()))?;
        std::fs::rename(&tmp, &local).map_err(|err| StoreError::Io(err.to_string()))?;
        Ok(())
    }

    fn remove(&self, path: &Path) -> Result<(), StoreError> {
        let local = self.local_path(path);
        match std::fs::remove_file(&local) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(StoreError::Io(err.to_string())),
        }
    }
}

/// 读状态文件；不存在时返回空状态。损坏 JSON 按 [`StateError`] 返回（调用方决定是否挪到一旁）。
pub fn read_live_state(store: &dyn FileStore) -> Result<LiveState, StateError> {
    let path = Path::new(STATE_FILE_NAME);
    match store.read(path) {
        Ok(Some(bytes)) => {
            let text = String::from_utf8_lossy(&bytes);
            LiveState::from_json_str(&text)
        }
        Ok(None) => Ok(LiveState::default()),
        Err(err) => Err(StateError::InvalidJson(err.to_string())),
    }
}

/// 写状态文件（pretty JSON，0600 语义由宿主落盘层保证；本层只写内容）。
pub fn write_live_state(store: &dyn FileStore, state: &LiveState) -> Result<(), StoreError> {
    let text = state
        .to_json_pretty()
        .map_err(|err| StoreError::Io(err.to_string()))?;
    store.write_atomic(Path::new(STATE_FILE_NAME), text.as_bytes())
}

/// 把状态文件里的未知顶层字段读出为 `Value`（调试/导入校验用）。
pub fn read_live_state_value(store: &dyn FileStore) -> Result<Option<Value>, StateError> {
    match store.read(Path::new(STATE_FILE_NAME)) {
        Ok(Some(bytes)) => Ok(Some(
            serde_json::from_slice(&bytes).map_err(|err| StateError::InvalidJson(err.to_string()))?,
        )),
        Ok(None) => Ok(None),
        Err(err) => Err(StateError::InvalidJson(err.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn in_memory_fs_read_write_remove() {
        let fs = InMemoryFs::new();
        let path = Path::new("client/settings.json");
        assert_eq!(fs.read(path).unwrap(), None);
        fs.write_atomic(path, br#"{"a":1}"#).unwrap();
        assert_eq!(fs.read(path).unwrap(), Some(br#"{"a":1}"#.to_vec()));
        fs.remove(path).unwrap();
        assert_eq!(fs.read(path).unwrap(), None);
    }

    #[test]
    fn temp_dir_fs_roundtrips_and_cleans_up() {
        let fs = TempDirFs::new("selftest").unwrap();
        let path = Path::new("claude/settings.json");
        fs.write_atomic(path, br#"{"env": {}}"#).unwrap();
        let bytes = fs.read(path).unwrap().unwrap();
        assert_eq!(bytes, br#"{"env": {}}"#.to_vec());
        let root = fs.root().to_path_buf();
        assert!(root.exists());
        drop(fs);
        assert!(!root.exists());
    }

    #[test]
    fn live_state_persists_through_store() {
        let fs = InMemoryFs::new();
        let mut state = LiveState::default();
        state.apps.insert(
            "claude".to_string(),
            super::super::state::AppLiveState {
                mode: Some(super::super::state::Mode::Proxy),
                ..Default::default()
            },
        );
        write_live_state(&fs, &state).unwrap();
        let restored = read_live_state(&fs).unwrap();
        assert_eq!(restored, state);
        let value = read_live_state_value(&fs).unwrap().unwrap();
        assert_eq!(value["apps"]["claude"]["mode"], json!("proxy"));
    }

    #[test]
    fn corrupt_live_state_is_reported() {
        let fs = InMemoryFs::new();
        fs.write_atomic(Path::new(STATE_FILE_NAME), b"{ not json")
            .unwrap();
        assert!(matches!(
            read_live_state(&fs),
            Err(StateError::InvalidJson(_))
        ));
    }
}
