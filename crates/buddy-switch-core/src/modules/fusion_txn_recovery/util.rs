//! 通用辅助：SHA-256、hex、RAII 临时目录、原子写、路径归一化与重试注入。
//!
//! 只用标准库 + `sha2`；不使用 `tempfile` / `fs2` / `hex` 等 crate。

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 计算字节序列的 SHA-256，返回小写 hex 字符串。
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex_encode(&hasher.finalize())
}

/// 读取整个文件并计算 SHA-256 hex。
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_encode(&hasher.finalize()))
}

/// 自写 hex 编码（小写），避免引入 `hex` crate。
pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// 当前 Unix 毫秒时间戳。
pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 原子写文件：先写 `<path>.tmp-<nanos>`，`sync_all()`，再 rename 为目标。
/// 目标父目录必须已存在。
pub fn atomic_write_bytes(path: &Path, content: &[u8]) -> io::Result<()> {
    let tmp = tmp_sibling(path, "tmp");
    {
        let mut file = File::create(&tmp)?;
        file.write_all(content)?;
        file.sync_all()?;
    }
    rename_atomic(&tmp, path)?;
    // 尽力 fsync 父目录（Unix 有效；Windows 上为 best-effort）。
    if let Some(parent) = path.parent() {
        let _ = File::open(parent).and_then(|f| f.sync_all());
    }
    Ok(())
}

/// 在目标同目录生成唯一临时文件名（同文件系统，保证 rename 原子）。
pub fn tmp_sibling(target: &Path, suffix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let parent = target.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    parent.join(format!(".{}.wbstxn-{}-{}", name, suffix, nanos))
}

/// 跨平台原子 rename：Unix 覆盖目标；Windows `MoveFileExW` 替换语义由 Rust `fs::rename` 提供。
pub fn rename_atomic(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

/// 句柄占用 / 短暂冲突的有界退避重试包装。
///
/// `op` 返回 `Ok(())` 视为成功；可重试错误（占用 / 拒绝 / 临时不可用）重试到上限，
/// 其它错误立即返回。`sleeper` 可注入便于测试不拖慢单测。
pub fn retry_with_backoff<F>(
    max_retries: u32,
    backoff: Duration,
    sleeper: &dyn Fn(Duration),
    mut op: F,
) -> io::Result<()>
where
    F: FnMut() -> io::Result<()>,
{
    let mut attempt = 0u32;
    loop {
        match op() {
            Ok(()) => return Ok(()),
            Err(e) if attempt < max_retries && is_retryable(&e) => {
                attempt += 1;
                sleeper(backoff);
            }
            Err(e) => return Err(e),
        }
    }
}

/// 判断一个 io 错误是否属于「短暂占用 / 共享冲突」，值得重试。
pub fn is_retryable(e: &io::Error) -> bool {
    match e.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::WouldBlock => return true,
        _ => {}
    }
    #[cfg(windows)]
    {
        // Windows ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33) /
        // ERROR_ACCESS_DENIED (5) 在句柄短暂占用时属于可重试。
        if let Some(code) = e.raw_os_error() {
            if matches!(code, 5 | 32 | 33) {
                return true;
            }
        }
    }
    false
}

/// 归一化词法路径：折叠 `.` 与 `..`，不解析符号链接。
pub fn normalize_lexical(path: &Path) -> PathBuf {
    let mut parts: Vec<PathBuf> = Vec::new();
    for comp in path.components() {
        use std::path::Component::*;
        match comp {
            CurDir => {}
            ParentDir => {
                parts.pop();
            }
            Prefix(p) => parts.push(PathBuf::from(p.as_os_str())),
            RootDir => parts.push(PathBuf::from("/")),
            Normal(n) => parts.push(PathBuf::from(n)),
        }
    }
    let mut out = PathBuf::new();
    for p in parts {
        out.push(p);
    }
    out
}

/// 去掉 Windows `canonicalize` 产生的 `\\?\` 扩展长度前缀（`\\?\UNC\` 还原为 `\\`），
/// 使已存在路径的 canonicalize 结果与不存在路径的词法拼接可在同一形式下比较。
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.as_os_str().to_string_lossy();
        if let Some(rest) = s.strip_prefix("\\\\?\\UNC\\") {
            return PathBuf::from(format!("\\\\{rest}"));
        }
        if let Some(rest) = s.strip_prefix("\\\\?\\") {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

/// 尽量 canonicalize；路径不存在时向上找最近已存在的祖先做 canonicalize，再拼接剩余路径段；
/// 最后回退到绝对化词法归一化（统一去 `\\?\` 前缀），保证 Windows 下前后缀一致性。
pub fn resolve_existing_or_lexical(path: &Path) -> PathBuf {
    if let Ok(c) = fs::canonicalize(path) {
        return strip_verbatim_prefix(&c);
    }
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = path;
    loop {
        if let Ok(c) = fs::canonicalize(cur) {
            let mut base = strip_verbatim_prefix(&c);
            for comp in suffix.iter().rev() {
                base.push(comp);
            }
            return base;
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) if parent != cur => {
                suffix.push(name.to_os_string());
                cur = parent;
            }
            _ => break,
        }
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map(|d| d.join(path)).unwrap_or_else(|_| path.to_path_buf())
    };
    strip_verbatim_prefix(&normalize_lexical(&abs))
}

/// `ancestor` 是否等于 `descendant` 或位于其内部（归一化后前缀判定）。
pub fn is_ancestor_or_equal(ancestor: &Path, descendant: &Path) -> bool {
    let a = resolve_existing_or_lexical(ancestor);
    let d = resolve_existing_or_lexical(descendant);
    a == d || d.starts_with(&a)
}

/// 递归收集目录下所有普通文件（相对路径 + 绝对路径），按相对路径排序。
pub fn list_files(root: &Path) -> io::Result<Vec<(PathBuf, PathBuf)>> {
    let mut out: Vec<(PathBuf, PathBuf)> = Vec::new();
    walk(root, root, &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn walk(base: &Path, dir: &Path, out: &mut Vec<(PathBuf, PathBuf)>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            walk(base, &path, out)?;
        } else if file_type.is_file() {
            let rel = path.strip_prefix(base).unwrap_or(&path).to_path_buf();
            out.push((rel, path));
        }
    }
    Ok(())
}

/// 流式拷贝单文件，8 KiB buffer，返回拷贝字节数；不做哈希（调用方自行核对）。
pub fn copy_file_streaming(from: &Path, to: &Path) -> io::Result<u64> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut input = BufReader::new(File::open(from)?);
    let mut output = File::create(to)?;
    let mut buf = [0u8; 8192];
    let mut copied: u64 = 0;
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        output.write_all(&buf[..n])?;
        copied += n as u64;
    }
    output.sync_all()?;
    Ok(copied)
}

/// RAII 临时目录：Drop 时递归删除。自写，不使用 `tempfile` crate。
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(tag: &str) -> io::Result<Self> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("w6-f-{}-{}-{}", tag, std::process::id(), nanos));
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// 报告中携带的键值对。
#[derive(Debug, Serialize, Default)]
pub struct ReportJson {
    pub ok: bool,
    pub detail: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn hex_roundtrip_known_vector() {
        // sha256("") = e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    }

    #[test]
    fn normalize_collapses_dotdot() {
        let p = Path::new("/a/b/./c/../d");
        assert_eq!(normalize_lexical(p), PathBuf::from("/a/b/d"));
    }

    #[test]
    fn ancestor_checks_equal_and_nested() {
        assert!(is_ancestor_or_equal(Path::new("/a"), Path::new("/a/b")));
        assert!(is_ancestor_or_equal(Path::new("/a"), Path::new("/a")));
        assert!(!is_ancestor_or_equal(Path::new("/a/b"), Path::new("/a")));
    }

    #[test]
    fn temp_dir_is_created_and_cleaned() {
        let dir = TempDir::new("unit").unwrap();
        assert!(dir.path().is_dir());
        let marker = dir.path().join("x.bin");
        fs::write(&marker, b"hi").unwrap();
        drop(dir);
        assert!(!marker.exists());
    }

    #[test]
    fn retry_succeeds_after_transient_failures() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let calls = AtomicU32::new(0);
        let slept = AtomicU32::new(0);
        let result = retry_with_backoff(3, Duration::from_millis(0), &|_| {
            slept.fetch_add(1, Ordering::SeqCst);
        }, || {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            if n < 2 {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "busy"))
            } else {
                Ok(())
            }
        });
        assert!(result.is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(slept.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn retry_gives_up_after_limit() {
        let calls = AtomicU32::new(0);
        let result = retry_with_backoff(2, Duration::from_millis(0), &|_| {}, || {
            calls.fetch_add(1, Ordering::SeqCst);
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "locked"))
        });
        assert!(result.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn resolve_existing_or_lexical_handles_nonexistent_child_of_existing_parent() {
        let tmp = TempDir::new("resolve-nesting").unwrap();
        let src = tmp.path().join("src");
        fs::create_dir_all(&src).unwrap();
        let dst = src.join("inner").join("deeper");
        assert!(!dst.exists(), "descendant path must not exist yet");
        let r_src = resolve_existing_or_lexical(&src);
        let r_dst = resolve_existing_or_lexical(&dst);
        assert!(is_ancestor_or_equal(&src, &dst), "src must be ancestor of non-existent dst: {r_src:?} vs {r_dst:?}");
        assert!(is_ancestor_or_equal(&r_src, &r_dst));
        assert!(!is_ancestor_or_equal(&dst, &src), "dst is not ancestor of src");
        assert!(r_dst.starts_with(&r_src), "prefix mismatch: {r_dst:?} vs {r_src:?}");
    }
}
