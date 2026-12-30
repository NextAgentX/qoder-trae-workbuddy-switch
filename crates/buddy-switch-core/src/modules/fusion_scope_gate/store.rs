//! 作用域状态持久化：CAS 修订号、原子写入、损坏 fail-closed（备份原文件，不静默清空）。
//!
//! # 上游口径
//!
//! - cc-switch `src-tauri/src/settings.rs:660-676`：`managed_apps` / `disabled_features`
//!   为 `Option<Vec<String>>`，`None` 表示缺省口径；`:1008-1013` 未知功能 ID 原样保留。
//! - Magpie `internal/settings/settings.go`：`fileMu` 串行化并发写；读不出/损坏不把用户
//!   配置静默清空。
//!
//! 本模块在并发写上加进程内互斥锁；CAS 修订号用于跨进程/跨线程乐观并发：
//! 保存时比对 `expected_revision`，不一致返回类型化错误，调用方重读后重试。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// 持久化的作用域状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedScopeState {
    pub schema_version: u32,
    /// 启用应用名单；`None`＝全部启用（上游 `managed_apps`）。
    pub managed_apps: Option<Vec<String>>,
    /// 关掉的功能黑名单；`None`＝全部开启（上游 `disabled_features`）。
    pub disabled_features: Option<Vec<String>>,
    /// 首启引导是否待完成（上游 `initial_setup_pending`）。
    pub initial_setup_pending: bool,
    /// CAS 修订号：每次有效写入 +1。
    pub revision: u64,
    pub updated_at_unix_ms: i64,
}

impl Default for PersistedScopeState {
    fn default() -> Self {
        PersistedScopeState {
            schema_version: 1,
            managed_apps: None,
            disabled_features: None,
            initial_setup_pending: true,
            revision: 0,
            updated_at_unix_ms: 0,
        }
    }
}

/// 存储错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    Io { message: String },
    /// 数据损坏：原文件已备份到 `backup`，调用方 fail-closed，不得静默重置。
    Corrupt { backup: PathBuf, message: String },
    RevisionMismatch { expected: u64, actual: u64 },
    InvalidData { message: String },
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Io { message } => write!(f, "持久化 IO 错误：{message}"),
            StoreError::Corrupt { backup, message } => {
                write!(f, "配置损坏（已备份到 {}）：{message}", backup.display())
            }
            StoreError::RevisionMismatch { expected, actual } => {
                write!(f, "修订号冲突：期望 {expected}，实际 {actual}")
            }
            StoreError::InvalidData { message } => write!(f, "配置数据非法：{message}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// 作用域状态存储（进程内互斥 + CAS）。
#[derive(Debug)]
pub struct ScopeStore {
    path: PathBuf,
    mutex: Mutex<()>,
    state: Mutex<PersistedScopeState>,
}

impl ScopeStore {
    /// 打开存储；文件缺失→默认状态；解析失败→备份原文件并返回 [`StoreError::Corrupt`]。
    pub fn open(path: impl AsRef<Path>, now_ms: i64) -> Result<Self, StoreError> {
        let path = path.as_ref().to_path_buf();
        let state = Self::read_state(&path, now_ms)?;
        Ok(ScopeStore {
            path,
            mutex: Mutex::new(()),
            state: Mutex::new(state),
        })
    }

    fn read_state(path: &Path, now_ms: i64) -> Result<PersistedScopeState, StoreError> {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(PersistedScopeState {
                    updated_at_unix_ms: now_ms,
                    ..Default::default()
                });
            }
            Err(e) => {
                return Err(StoreError::Io {
                    message: format!("读取 {} 失败：{e}", path.display()),
                })
            }
        };

        match serde_json::from_slice::<PersistedScopeState>(&bytes) {
            Ok(state) => Ok(state),
            Err(e) => {
                let backup = Self::backup_corrupt(path, &bytes, now_ms)?;
                Err(StoreError::Corrupt {
                    backup,
                    message: format!("JSON 解析失败：{e}"),
                })
            }
        }
    }

    fn backup_corrupt(path: &Path, bytes: &[u8], now_ms: i64) -> Result<PathBuf, StoreError> {
        let backup = path.with_file_name(format!(
            "{}.corrupt-{}.json",
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("scope"),
            now_ms
        ));
        fs::write(&backup, bytes).map_err(|e| StoreError::Io {
            message: format!("备份损坏文件到 {} 失败：{e}", backup.display()),
        })?;
        Ok(backup)
    }

    /// 读取当前状态快照（克隆）。
    pub fn snapshot(&self) -> PersistedScopeState {
        self.state.lock().expect("state mutex poisoned").clone()
    }

    /// 当前路径。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// CAS 保存：`expected` 必须等于当前修订号；`apply` 在内存副本上变更，
    /// 有效变更后修订号 +1 并原子落盘。返回新修订号。
    pub fn save_cas(
        &self,
        expected: u64,
        now_ms: i64,
        apply: impl FnOnce(&mut PersistedScopeState),
    ) -> Result<u64, StoreError> {
        let _guard = self.mutex.lock().expect("store mutex poisoned");
        let mut current = self.state.lock().expect("state mutex poisoned");

        if current.revision != expected {
            return Err(StoreError::RevisionMismatch {
                expected,
                actual: current.revision,
            });
        }

        let before = current.clone();
        apply(&mut current);

        if *current == before {
            // 幂等：无有效变更，不增修订号、不落盘。
            return Ok(current.revision);
        }

        current.revision += 1;
        current.updated_at_unix_ms = now_ms;
        current.schema_version = current.schema_version.max(1);

        Self::atomic_write(&self.path, &current)?;

        // 落盘成功后才替换内存态（current 已是新态，这里保持）。
        Ok(current.revision)
    }

    /// 直接替换内存态并落盘（用于引导初始化等整批写入）；返回新修订号。
    pub fn replace(
        &self,
        next: PersistedScopeState,
        now_ms: i64,
    ) -> Result<u64, StoreError> {
        let _guard = self.mutex.lock().expect("store mutex poisoned");
        let mut current = self.state.lock().expect("state mutex poisoned");
        let mut next = next;
        next.revision = current.revision + 1;
        next.updated_at_unix_ms = now_ms;
        Self::atomic_write(&self.path, &next)?;
        *current = next;
        Ok(current.revision)
    }

    fn atomic_write(path: &Path, state: &PersistedScopeState) -> Result<(), StoreError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| StoreError::Io {
                    message: format!("创建目录 {} 失败：{e}", parent.display()),
                })?;
            }
        }
        let bytes = serde_json::to_vec_pretty(state).map_err(|e| StoreError::Io {
            message: format!("序列化状态失败：{e}"),
        })?;
        let tmp = path.with_file_name(format!(
            ".{}.tmp",
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("scope")
        ));
        fs::write(&tmp, &bytes).map_err(|e| StoreError::Io {
            message: format!("写临时文件 {} 失败：{e}", tmp.display()),
        })?;
        fs::rename(&tmp, path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            StoreError::Io {
                message: format!("原子替换 {} 失败：{e}", path.display()),
            }
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> tempfile::TempDir {
        tempfile::tempdir().expect("temp dir")
    }

    #[test]
    fn missing_file_loads_default() {
        let dir = temp_dir();
        let path = dir.path().join("scope.json");
        let store = ScopeStore::open(&path, 1_000).unwrap();
        let snap = store.snapshot();
        assert!(snap.initial_setup_pending);
        assert_eq!(snap.revision, 0);
        assert!(snap.managed_apps.is_none());
    }

    #[test]
    fn cas_roundtrip_bumps_revision() {
        let dir = temp_dir();
        let path = dir.path().join("scope.json");
        let store = ScopeStore::open(&path, 1_000).unwrap();
        let rev = store
            .save_cas(0, 1_000, |s| s.managed_apps = Some(vec!["codex".into()]))
            .unwrap();
        assert_eq!(rev, 1);
        // 重新打开读到持久化结果。
        let reopened = ScopeStore::open(&path, 2_000).unwrap();
        assert_eq!(reopened.snapshot().revision, 1);
        assert_eq!(
            reopened.snapshot().managed_apps,
            Some(vec!["codex".to_string()])
        );
    }

    #[test]
    fn cas_conflict_rejected() {
        let dir = temp_dir();
        let path = dir.path().join("scope.json");
        let store = ScopeStore::open(&path, 1_000).unwrap();
        store
            .save_cas(0, 1_000, |s| s.managed_apps = Some(vec!["codex".into()]))
            .unwrap();
        let err = store
            .save_cas(0, 1_001, |s| s.managed_apps = Some(vec!["claude".into()]))
            .unwrap_err();
        assert!(matches!(
            err,
            StoreError::RevisionMismatch { expected: 0, actual: 1 }
        ));
    }

    #[test]
    fn idempotent_save_keeps_revision() {
        let dir = temp_dir();
        let path = dir.path().join("scope.json");
        let store = ScopeStore::open(&path, 1_000).unwrap();
        let rev = store.save_cas(0, 1_000, |_| {}).unwrap();
        assert_eq!(rev, 0);
    }

    #[test]
    fn corrupt_file_backed_up_and_fail_closed() {
        let dir = temp_dir();
        let path = dir.path().join("scope.json");
        fs::write(&path, "{ not valid json").unwrap();
        let err = ScopeStore::open(&path, 2_000).unwrap_err();
        match err {
            StoreError::Corrupt { backup, .. } => {
                assert!(backup.exists());
                let backup_bytes = fs::read(&backup).unwrap();
                assert_eq!(backup_bytes, b"{ not valid json");
            }
            other => panic!("expected corrupt, got {other:?}"),
        }
        // 原损坏文件仍在，未被清空。
        assert!(path.exists());
    }

    #[test]
    fn atomic_write_preserves_content() {
        let dir = temp_dir();
        let path = dir.path().join("nested").join("scope.json");
        let store = ScopeStore::open(&path, 1_000).unwrap();
        store
            .save_cas(0, 1_000, |s| {
                s.disabled_features = Some(vec!["stack".into()]);
                s.initial_setup_pending = false;
            })
            .unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("stack"));
        assert!(!raw.contains("not valid"));
    }

    #[test]
    fn unknown_feature_ids_preserved_on_store() {
        let dir = temp_dir();
        let path = dir.path().join("scope.json");
        let store = ScopeStore::open(&path, 1_000).unwrap();
        store
            .save_cas(0, 1_000, |s| {
                s.disabled_features = Some(vec!["future_feature".into()]);
            })
            .unwrap();
        let reopened = ScopeStore::open(&path, 2_000).unwrap();
        assert_eq!(
            reopened.snapshot().disabled_features,
            Some(vec!["future_feature".to_string()])
        );
    }
}
