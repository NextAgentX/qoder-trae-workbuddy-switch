//! 符号链接落点解析与不破坏软链的原子写（COMP-01 子项 3）。
//!
//! 对齐 cc-switch `src-tauri/src/config.rs` 的 `resolve_symlink_target` / 原子写语义：
//! 写入前逐级解析软链到最终目标，在目标所在父目录建唯一临时文件，flush + `sync_all`
//! 后 rename 覆盖**目标文件**；rename 到软链本身会把链接换成普通文件（Unix）或报
//! os error 1464（Windows），因此绝不先删软链。

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 默认软链最大跳数（与 Linux `MAXSYMLINKS` 一致）。
pub const MAX_SYMLINK_HOPS: usize = 40;

/// 逐级解析软链，返回最终目标路径。
///
/// 相对目标按链接所在父目录拼接；`.`/`..` 作词法规范化（不依赖最终文件已存在）。
/// 超过 `max_hops` 或检测成环时返回 `ELOOP` 语义错误。
pub fn resolve_symlink_target(path: &Path, max_hops: usize) -> io::Result<PathBuf> {
    let mut current = path.to_path_buf();
    let mut seen = BTreeSet::new();

    for _ in 0..max_hops {
        let is_link = fs::symlink_metadata(&current)
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false);
        if !is_link {
            return Ok(lexical_normalize(&current));
        }
        let target = match fs::read_link(&current) {
            Ok(t) => t,
            Err(_) => return Ok(lexical_normalize(&current)),
        };
        current = if target.is_absolute() {
            target
        } else {
            match current.parent() {
                Some(parent) => join_link_target(parent, &target),
                None => target,
            }
        };
        if !seen.insert(current.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                "符号链接成环（ELOOP）",
            ));
        }
    }

    Err(io::Error::new(
        io::ErrorKind::Other,
        "符号链接层数超过上限（ELOOP）",
    ))
}

/// 把相对链接目标接到链接所在目录上；目标含 `..` 时先规范化父目录词法段再回退。
fn join_link_target(parent: &Path, target: &Path) -> PathBuf {
    let joined = parent.join(target);
    lexical_normalize(&joined)
}

/// 词法规范化路径：折叠 `.` 与 `..`，不访问文件系统；保留绝对/相对性质。
pub fn lexical_normalize(path: &Path) -> PathBuf {
    let mut stack: Vec<Component> = Vec::new();
    let mut absolute = false;
    for comp in path.components() {
        match comp {
            Component::RootDir | Component::Prefix(_) => {
                absolute = true;
                stack.push(comp);
            }
            Component::CurDir => {}
            Component::ParentDir => {
                // 栈顶是普通段就弹出；否则（绝对路径根、或相对路径起始）再决定是否保留 `..`。
                match stack.last() {
                    Some(Component::Normal(_)) => {
                        stack.pop();
                    }
                    Some(Component::ParentDir) if !absolute => {
                        stack.push(Component::ParentDir);
                    }
                    Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                    _ => {
                        if !absolute {
                            stack.push(Component::ParentDir);
                        }
                    }
                }
            }
            Component::Normal(seg) => stack.push(Component::Normal(seg)),
        }
    }
    let mut out = PathBuf::new();
    for c in stack {
        out.push(c.as_os_str());
    }
    out
}

/// 原子写入 `path`，保留软链本身，更新其指向的目标文件。返回实际写入的目标路径。
pub fn atomic_write_preserving_symlink(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let resolved = resolve_symlink_target(path, MAX_SYMLINK_HOPS)?;
    let target = resolved.as_path();

    let parent = target
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "目标路径缺少父目录"))?;
    fs::create_dir_all(parent)?;

    let file_name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "目标路径缺少文件名"))?
        .to_string_lossy()
        .into_owned();

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();

    let mut tmp = None;
    let mut file = None;
    for _ in 0..16 {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(
            "{file_name}.tmp.{}.{ts}.{counter}",
            std::process::id()
        ));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        match options.open(&candidate) {
            Ok(f) => {
                tmp = Some(candidate);
                file = Some(f);
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }

    let tmp_path = tmp.ok_or_else(|| {
        io::Error::new(io::ErrorKind::AlreadyExists, "临时文件名多次碰撞")
    })?;
    let mut file = file.ok_or_else(|| {
        io::Error::new(io::ErrorKind::Other, "临时文件未打开")
    })?;

    let write_result = (|| -> io::Result<()> {
        use std::io::Write;
        file.write_all(bytes)?;
        file.flush()?;
        file.sync_all()
    })();

    if let Err(e) = write_result {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    drop(file);

    // Unix：沿用目标文件既有权限位。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(target) {
            let perm = meta.permissions().mode();
            let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(perm));
        }
    }

    // 覆盖目标；失败时清理临时文件，绝不删除/替换软链。
    if let Err(e) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    Ok(target.to_path_buf())
}

/// 防软链逃逸：校验 `target` 词法上位于 `root` 之内，返回规范化后的目标路径。
///
/// 先对已存在的祖先目录做 `canonicalize`，再拼接剩余词法段做 `starts_with` 校验。
pub fn ensure_within_root(root: &Path, target: &Path) -> io::Result<PathBuf> {
    let root_canon = fs::canonicalize(root)?;
    let normalized = lexical_normalize(target);

    // 逐段回退：找到最长的已存在祖先，canonicalize 后再拼接剩余段。
    let mut candidate = normalized.as_path();
    let mut existing = if candidate.exists() {
        Some(fs::canonicalize(candidate)?)
    } else {
        None
    };
    while existing.is_none() {
        match candidate.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => candidate = parent,
            _ => break,
        }
        if candidate.exists() {
            existing = Some(fs::canonicalize(candidate)?);
            break;
        }
    }

    let base = existing.unwrap_or_else(|| root_canon.clone());
    let remainder = normalized.strip_prefix(candidate).unwrap_or(Path::new(""));
    let joined = if remainder.as_os_str().is_empty() {
        base
    } else {
        base.join(remainder)
    };
    let joined_norm = lexical_normalize(&joined);

    if !joined_norm.starts_with(&root_canon) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "目标路径逃逸出允许的根目录",
        ));
    }
    Ok(joined_norm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexical_normalize_folds_dotdot() {
        let p = Path::new("/a/b/../c/./d");
        assert_eq!(lexical_normalize(p), PathBuf::from("/a/c/d"));
        let rel = Path::new("x/../../y");
        assert_eq!(lexical_normalize(rel), PathBuf::from("../y"));
    }

    #[test]
    fn atomic_write_non_symlink_content_correct_and_no_tmp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        atomic_write_preserving_symlink(&path, b"{\"a\":1}").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"{\"a\":1}");
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn atomic_write_overwrites_existing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        atomic_write_preserving_symlink(&path, b"old").unwrap();
        atomic_write_preserving_symlink(&path, b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
    }

    #[test]
    #[cfg(unix)]
    fn write_through_symlink_keeps_link_and_updates_target() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real.json");
        let link = dir.path().join("link.json");
        fs::write(&target, b"first").unwrap();
        symlink(&target, &link).unwrap();

        atomic_write_preserving_symlink(&link, b"second").unwrap();
        // 链接仍是软链。
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        // 目标内容更新。
        assert_eq!(fs::read(&target).unwrap(), b"second");
        assert_eq!(fs::read(&link).unwrap(), b"second");
    }

    #[test]
    #[cfg(unix)]
    fn dangling_symlink_target_created() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("missing.json");
        let link = dir.path().join("link.json");
        symlink(&target, &link).unwrap();
        atomic_write_preserving_symlink(&link, b"created").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&target).unwrap(), b"created");
    }

    #[test]
    fn loop_detection_pure_function() {
        // 成环需要真实软链；此处用一个不存在的相对 `..` 链验证规范化不 panic。
        let p = Path::new("/a/../b/../../c");
        let resolved = resolve_symlink_target(p, MAX_SYMLINK_HOPS).unwrap();
        assert_eq!(resolved, PathBuf::from("/c"));
    }

    #[test]
    fn ensure_within_root_rejects_escape() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        fs::create_dir_all(&root).unwrap();
        let inside = root.join("a.txt");
        let ok = ensure_within_root(&root, &inside).unwrap();
        assert!(ok.starts_with(fs::canonicalize(&root).unwrap()));
        let escape = root.join("../../etc/passwd");
        assert!(ensure_within_root(&root, &escape).is_err());
    }

    #[test]
    fn temp_file_unique_naming() {
        let a1 = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let a2 = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        assert_ne!(a1, a2);
    }
}
