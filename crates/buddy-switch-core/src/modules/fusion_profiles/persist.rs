//! FP-14 持久化基座：原子写 + 损坏 fail-closed 读取。
//!
//! 与 `fusion_cfg_env::atomic_symlink` / `state_store` 同语义（临时文件 +
//! `flush` + `sync_all` + rename；Unix 0600），本模块保持自包含以便独立
//! `#[path]` harness 编译。损坏文件**绝不静默清空**：改名为
//! `<file>.corrupt-<unix-ms>` 旁证后返回 [`ProfileError::Corrupt`]。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::de::DeserializeOwned;
use serde::Serialize;

use super::error::ProfileError;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 以原子方式把 JSON 写到 `path`（临时文件 + fsync + rename）。
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), ProfileError> {
    let bytes = serde_json::to_vec_pretty(value)?;
    write_bytes_atomic(path, &bytes)
}

/// 以原子方式把字节写到 `path`。
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), ProfileError> {
    let parent = path
        .parent()
        .ok_or_else(|| ProfileError::InvalidInput("目标路径缺少父目录".to_string()))?;
    fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .ok_or_else(|| ProfileError::InvalidInput("目标路径缺少文件名".to_string()))?
        .to_string_lossy()
        .into_owned();

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();

    let mut tmp_path: Option<PathBuf> = None;
    let mut file: Option<File> = None;
    for _ in 0..16 {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(
            "{file_name}.tmp.{}.{ts}.{counter}",
            std::process::id()
        ));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        match options.open(&candidate) {
            Ok(f) => {
                tmp_path = Some(candidate);
                file = Some(f);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }

    let tmp = tmp_path.ok_or_else(|| {
        ProfileError::Persistence("临时文件名多次碰撞".to_string())
    })?;
    let mut file = file.ok_or_else(|| ProfileError::Persistence("临时文件未打开".to_string()))?;

    let write_result = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.flush()?;
        file.sync_all()
    })();

    if let Err(e) = write_result {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    drop(file);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(path) {
            let perm = meta.permissions().mode();
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(perm));
        }
    }

    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// fail-closed 读取 JSON：
/// - 不存在 → [`ProfileError::NotFound`]；
/// - 存在但解析失败 → 改名隔离后返回 [`ProfileError::Corrupt`]；
/// - 读取 IO 失败 → [`ProfileError::Persistence`]。
pub fn read_json_failclosed<T: DeserializeOwned>(path: &Path) -> Result<T, ProfileError> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(ProfileError::NotFound(path.display().to_string()));
        }
        Err(e) => return Err(ProfileError::Persistence(e.to_string())),
    };
    match serde_json::from_slice::<T>(&bytes) {
        Ok(value) => Ok(value),
        Err(source) => {
            let aside = isolate_corrupt(path, &bytes);
            Err(ProfileError::Corrupt {
                path: aside,
                source: source.to_string(),
            })
        }
    }
}

/// 把损坏文件改名隔离到同目录 `.corrupt-<ts>` 旁证；返回旁证路径。
pub fn isolate_corrupt(path: &Path, bytes: &[u8]) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let aside = path.with_file_name(format!(
        "{}.corrupt-{stamp}",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    // 先把损坏原文落旁证（便于事后取证），再改名；任一失败都不阻断主错误返回。
    let _ = fs::write(&aside, bytes);
    let _ = fs::rename(path, &aside);
    aside
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn atomic_write_then_read_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snap.json");
        let value = json!({"a": 1, "b": ["x", "y"]});
        write_json_atomic(&path, &value).unwrap();
        let back: serde_json::Value = read_json_failclosed(&path).unwrap();
        assert_eq!(back, value);
    }

    #[test]
    fn missing_file_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nope.json");
        match read_json_failclosed::<serde_json::Value>(&path) {
            Err(ProfileError::NotFound(_)) => {}
            other => panic!("expected NotFound, got {other:?}"),
        }
    }

    #[test]
    fn corrupt_file_is_isolated_and_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.json");
        fs::write(&path, "{ not json").unwrap();
        match read_json_failclosed::<serde_json::Value>(&path) {
            Err(ProfileError::Corrupt { path: aside, .. }) => {
                assert!(aside.exists());
                assert!(!path.exists());
            }
            other => panic!("expected Corrupt, got {other:?}"),
        }
    }

    #[test]
    fn atomic_write_leaves_no_tmp_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        write_bytes_atomic(&path, b"{}").unwrap();
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());
    }
}
