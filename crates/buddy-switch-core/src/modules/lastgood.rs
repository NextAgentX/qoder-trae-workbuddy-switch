//! 上次好副本（last-good）—— 移植自 magpie `internal/lastgood`。
//!
//! ## 解决什么问题
//!
//! 机器在写入中途断电时，状态文件可能变成「长度还在、内容全是 0」或截断的半截 JSON。
//! 旧行为把损坏文件当成空库 / 默认值，下一次写回就把用户数据永久覆盖成空。
//!
//! 本模块提供三条纪律：
//!
//! 1. **写前保留**：每次覆盖前，把磁盘上当前仍有效的一份复制到 `<file>.bak`；
//!    当前这份本身已损坏（全 0 / 空 / 解析失败）时复制到 `<file>.bad-<时间>` 而不动 `.bak`，
//!    保证「读不出来的文件永远不会在留下副本前被覆盖」。
//! 2. **读坏回退**：读取发现损坏时优先读 `.bak`；`.bak` 有效则返回并记一条恢复提示，
//!    否则保持原来的错误（未知，绝不静默当成空）。
//!    **文件不存在时绝不看 `.bak`**：文件被删是用户行为，崩溃只会留下改名后的结果。
//! 3. **恢复可观测**：已发生的回退记在进程内列表，供体检 / 诊断展示。
//!
//! 本模块不绑定 JSON：调用方传入 `valid` 谓词（JSON 解析 / 本机信封解密）。

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// 一条「从 `.bak` 读回」的恢复记录。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryNote {
    /// 文件名（如 `accounts.json`）。
    pub file: String,
    /// 原文件完整路径。
    pub path: String,
    /// 原文件为什么被判为损坏。
    pub why: String,
    /// 发现并回退的时刻（epoch 毫秒）。
    pub recovered_at_ms: i64,
}

/// 上次好副本路径：`<path>.bak`。
pub fn bak_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".bak");
    PathBuf::from(os)
}

/// 当前字节是否是「有效的上一版」—— 非空、不全是 NUL，并且通过调用方校验。
pub fn is_valid_nonempty(bytes: &[u8], accept: impl Fn(&[u8]) -> bool) -> bool {
    !bytes.is_empty() && bytes.iter().any(|byte| *byte != 0) && accept(bytes)
}

/// 说明一份坏数据坏在哪里（供日志 / 界面展示）。
pub fn describe_bad(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "文件为空".to_string();
    }
    if bytes.iter().all(|byte| *byte == 0) {
        return format!("{} 字节全为 0", bytes.len());
    }
    format!("{} 字节内容无法解析", bytes.len())
}

/// 写入前保留上一份好副本。
///
/// - 目标不存在：无事可做；
/// - 目标有效：与既有 `.bak` 字节相同则跳过，否则原子写成 `.bak`；
/// - 目标已损坏：复制成 `<file>.bad-<时间>`（已存在相同坏字节时不重复保留），
///   既有 `.bak` 保持不动 —— 然后才允许覆盖。
/// - 目标存在但读不出来（权限 / IO）：返回错误，调用方必须停止写入。
pub fn keep_before_write(path: &Path, accept: impl Fn(&[u8]) -> bool) -> std::io::Result<()> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if is_valid_nonempty(&bytes, &accept) {
        let bak = bak_path(path);
        if let Ok(existing) = std::fs::read(&bak) {
            if existing == bytes {
                return Ok(());
            }
        }
        return crate::modules::config::atomic_write_bytes(&bak, &bytes);
    }
    // 坏文件：留一份旁证，不动既有 `.bak`。
    let _ = keep_bad(path, &bytes)?;
    Ok(())
}

/// 把损坏的旧文件另存为 `<file>.bad-<yyyyMMdd-HHmmss>`（同一份坏字节只保留一次）。
fn keep_bad(path: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    if let Some(existing) = find_same_bad_copy(path, bytes) {
        return Ok(existing);
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let base = format!("{}.bad-{stamp}", path.display());
    for index in 1..1000 {
        let name = if index == 1 {
            base.clone()
        } else {
            format!("{base}-{index}")
        };
        let candidate = PathBuf::from(name);
        if candidate.exists() {
            continue;
        }
        std::fs::write(&candidate, bytes)?;
        return Ok(candidate);
    }
    Err(std::io::Error::other("没有可用的 .bad-* 文件名"))
}

fn find_same_bad_copy(path: &Path, bytes: &[u8]) -> Option<PathBuf> {
    let dir = path.parent()?;
    let prefix = format!(
        "{}.bad-",
        path.file_name()?.to_string_lossy()
    );
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(&prefix) {
            continue;
        }
        let candidate = entry.path();
        if std::fs::read(&candidate).ok().as_deref() == Some(bytes) {
            return Some(candidate);
        }
    }
    None
}

/// 读取 `path`；损坏时回退到 `.bak`（若它也有效），并记录恢复提示。
///
/// - 文件不存在 ⇒ `NotFound`（**不**回退 `.bak`）；
/// - 文件有效 ⇒ 返回原字节；
/// - 文件损坏 + `.bak` 有效 ⇒ 返回 `.bak` 字节并登记 [`recovered_notes`]；
/// - 两者都无效 ⇒ `InvalidData`，绝不返回空数据。
pub fn read_with_fallback(path: &Path, accept: impl Fn(&[u8]) -> bool) -> std::io::Result<Vec<u8>> {
    let bytes = std::fs::read(path)?;
    if is_valid_nonempty(&bytes, &accept) {
        return Ok(bytes);
    }
    let bak = bak_path(path);
    match std::fs::read(&bak) {
        Ok(backup) if is_valid_nonempty(&backup, &accept) => {
            note_recovery(path, &describe_bad(&bytes));
            Ok(backup)
        }
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "{} 无法读取（{}）且没有可用的 .bak 副本",
                path.display(),
                describe_bad(&bytes)
            ),
        )),
    }
}

/// 供非字节谓词路径（先解出结构再判断有效性）登记恢复。
pub fn note_recovery(path: &Path, why: &str) {
    let mut guard = notes().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.iter().any(|note| note.path == path.to_string_lossy()) {
        return;
    }
    guard.push(RecoveryNote {
        file: path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default(),
        path: path.to_string_lossy().to_string(),
        why: why.to_string(),
        recovered_at_ms: crate::modules::config::now_ms(),
    });
}

fn notes() -> &'static Mutex<Vec<RecoveryNote>> {
    static NOTES: OnceLock<Mutex<Vec<RecoveryNote>>> = OnceLock::new();
    NOTES.get_or_init(|| Mutex::new(Vec::new()))
}

/// 本进程启动以来发生过的恢复记录（供体检 / 诊断展示）。
pub fn recovered_notes() -> Vec<RecoveryNote> {
    notes()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// 清空恢复记录（单测用）。
#[cfg(test)]
pub fn reset_notes() {
    notes()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json_ok(bytes: &[u8]) -> bool {
        serde_json::from_slice::<serde_json::Value>(bytes).is_ok()
    }

    #[test]
    fn keep_before_write_preserves_last_valid_copy_and_skips_identical() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let bak = bak_path(&path);
        std::fs::write(&path, br#"{"v":1}"#).unwrap();

        keep_before_write(&path, json_ok).unwrap();
        assert_eq!(std::fs::read(&bak).unwrap(), br#"{"v":1}"#);

        // 内容不变时不再重复写 .bak（改写时间不变即可证明没有重写）。
        let before = std::fs::metadata(&bak).unwrap().modified().unwrap();
        keep_before_write(&path, json_ok).unwrap();
        let after = std::fs::metadata(&bak).unwrap().modified().unwrap();
        assert_eq!(before, after);

        // 有效的新内容会替换 .bak。
        std::fs::write(&path, br#"{"v":2}"#).unwrap();
        keep_before_write(&path, json_ok).unwrap();
        assert_eq!(std::fs::read(&bak).unwrap(), br#"{"v":2}"#);
    }

    #[test]
    fn keep_before_write_keeps_bad_aside_without_touching_bak() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let bak = bak_path(&path);
        std::fs::write(&bak, br#"{"good":true}"#).unwrap();

        // 断电后的损坏形态：全 0 字节。
        std::fs::write(&path, vec![0u8; 64]).unwrap();
        keep_before_write(&path, json_ok).unwrap();

        assert_eq!(std::fs::read(&bak).unwrap(), br#"{"good":true}"#, "有效 .bak 不得被坏文件覆盖");
        let bad_files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.contains(".bad-"))
            .collect();
        assert_eq!(bad_files.len(), 1, "坏文件应另存一份旁证：{bad_files:?}");

        // 同一份坏字节再次出现时不重复保留。
        keep_before_write(&path, json_ok).unwrap();
        let count = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".bad-"))
            .count();
        assert_eq!(count, 1);
    }

    #[test]
    fn read_with_fallback_recovers_from_bak_and_notes_it() {
        reset_notes();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(bak_path(&path), br#"{"v":1}"#).unwrap();
        std::fs::write(&path, vec![0u8; 32]).unwrap();

        let recovered = read_with_fallback(&path, json_ok).expect("应从 .bak 恢复");
        assert_eq!(recovered, br#"{"v":1}"#);

        let notes = recovered_notes();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].file, "state.json");
        assert!(notes[0].why.contains("全为 0"));

        // 同一路径重复恢复不重复记。
        let _ = read_with_fallback(&path, json_ok).unwrap();
        assert_eq!(recovered_notes().len(), 1);
    }

    #[test]
    fn read_with_fallback_does_not_use_bak_when_file_is_missing() {
        reset_notes();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(bak_path(&path), br#"{"v":1}"#).unwrap();

        let error = read_with_fallback(&path, json_ok).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "文件缺失不得回退 .bak");
        assert!(recovered_notes().is_empty());
    }

    #[test]
    fn read_with_fallback_reports_corrupt_when_bak_also_bad() {
        reset_notes();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(&path, b"{broken").unwrap();
        std::fs::write(bak_path(&path), b"{also broken").unwrap();

        let error = read_with_fallback(&path, json_ok).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(recovered_notes().is_empty());
    }

    #[test]
    fn valid_empty_json_object_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(&path, b"{}").unwrap();
        keep_before_write(&path, json_ok).unwrap();
        assert_eq!(std::fs::read(bak_path(&path)).unwrap(), b"{}");
        assert_eq!(read_with_fallback(&path, json_ok).unwrap(), b"{}");
    }
}
