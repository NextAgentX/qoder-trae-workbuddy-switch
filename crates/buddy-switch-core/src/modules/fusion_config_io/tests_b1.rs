//! Wave 8 B1 新增自测：根包含策略 + 跨进程排他文件锁。
//!
//! 临时目录自写 RAII，不依赖 `tempfile`；全部为真实行为断言。

use super::locking::RootFileLock;
use super::options::{ConfigIoOptions, WriteItem};
use super::roots::{
    validate_write_roots, write_config_transactional_in_roots, WriteRootPolicy,
};
use super::ConfigIoError;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> io::Result<Self> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "w8-b1-cfg-{}-{}-{}-{}",
            std::process::id(),
            tag,
            nanos,
            n
        ));
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn err_code(e: &ConfigIoError) -> &str {
    e.code.as_str()
}

// ---------------------------------------------------------------------------
// 根包含预检
// ---------------------------------------------------------------------------

#[test]
fn validate_relative_inside_root_passes() {
    let tmp = TempDir::new("rel-ok").unwrap();
    let root = tmp.path().join("home");
    fs::create_dir_all(&root).unwrap();
    let item = WriteItem::text(root.join("sub/a.json"), "{}");
    validate_write_roots(&[item], &[root]).unwrap();
}

#[test]
fn validate_absolute_inside_root_passes() {
    let tmp = TempDir::new("abs-ok").unwrap();
    let root = tmp.path().join("home");
    fs::create_dir_all(&root).unwrap();
    let p = root.canonicalize().unwrap().join("a.json");
    let item = WriteItem::text(p, "{}");
    validate_write_roots(&[item], &[root]).unwrap();
}

#[test]
fn validate_parent_dotdot_escape_rejected() {
    let tmp = TempDir::new("dotdot").unwrap();
    let root = tmp.path().join("home");
    fs::create_dir_all(root.join("sub")).unwrap();
    let p = root.join("sub").join("..").join("..").join("outside.json");
    let item = WriteItem::text(p, "{}");
    let err = validate_write_roots(&[item], &[root]).unwrap_err();
    assert_eq!(err_code(&err), "root_escape");
}

#[test]
fn validate_empty_roots_fail_closed() {
    let tmp = TempDir::new("empty-roots").unwrap();
    let item = WriteItem::text(tmp.path().join("a.json"), "{}");
    let err = validate_write_roots(&[item], &[]).unwrap_err();
    assert_eq!(err_code(&err), "root_escape");
}

#[test]
fn validate_missing_root_dir_rejected() {
    let tmp = TempDir::new("missing-root").unwrap();
    let root = tmp.path().join("does-not-exist");
    let item = WriteItem::text(tmp.path().join("a.json"), "{}");
    let err = validate_write_roots(&[item], &[root]).unwrap_err();
    assert_eq!(err_code(&err), "root_escape");
}

#[test]
fn validate_multi_root_file_in_second_root_passes() {
    let tmp = TempDir::new("multi-root").unwrap();
    let r1 = tmp.path().join("r1");
    let r2 = tmp.path().join("r2");
    fs::create_dir_all(&r1).unwrap();
    fs::create_dir_all(&r2).unwrap();
    let item = WriteItem::text(r2.join("b.json"), "{}");
    validate_write_roots(&[item], &[r1, r2]).unwrap();
}

#[test]
fn validate_error_carries_target_path() {
    let tmp = TempDir::new("err-path").unwrap();
    let root = tmp.path().join("home");
    fs::create_dir_all(&root).unwrap();
    let bad = tmp.path().join("outside.json");
    let item = WriteItem::text(&bad, "{}");
    let err = validate_write_roots(&[item], &[root]).unwrap_err();
    assert_eq!(err.path.as_ref().unwrap(), &bad);
}

#[test]
#[cfg(unix)]
fn validate_symlink_outside_root_rejected() {
    use std::os::unix::fs::symlink;
    let tmp = TempDir::new("unix-link").unwrap();
    let root = tmp.path().join("home");
    let outside = tmp.path().join("outside-dir");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let link = root.join("link.json");
    symlink(outside.join("target.json"), &link).unwrap();
    let item = WriteItem::text(&link, "{}");
    let err = validate_write_roots(&[item], &[root]).unwrap_err();
    assert_eq!(err_code(&err), "root_escape");
}

// ---------------------------------------------------------------------------
// 带策略的事务写盘
// ---------------------------------------------------------------------------

#[test]
fn write_in_roots_happy_path_commits() {
    let tmp = TempDir::new("roots-commit").unwrap();
    let root = tmp.path().join("home");
    fs::create_dir_all(&root).unwrap();
    let txn_root = tmp.path().join("txn");
    let p = root.join("config.json");
    let item = WriteItem::text(&p, r#"{"v":1}"#);
    let policy = WriteRootPolicy::new(vec![root.clone()]);
    let outcome = write_config_transactional_in_roots(
        &txn_root,
        &[item],
        &ConfigIoOptions::default(),
        &policy,
    )
    .unwrap();
    assert!(outcome.committed);
    assert_eq!(fs::read(&p).unwrap(), r#"{"v":1}"#.as_bytes());
}

#[test]
fn write_in_roots_rejects_escape_without_touching_valid_file() {
    let tmp = TempDir::new("roots-atomic").unwrap();
    let allowed = tmp.path().join("allowed");
    fs::create_dir_all(&allowed).unwrap();
    let inside = allowed.join("inside.json");
    fs::write(&inside, b"original").unwrap();
    let outside = tmp.path().join("outside.json");
    let txn_root = tmp.path().join("txn");

    let items = vec![
        WriteItem::text(&inside, "changed"),
        WriteItem::text(&outside, "evil"),
    ];
    let policy = WriteRootPolicy::new(vec![allowed]);
    let err = write_config_transactional_in_roots(
        &txn_root,
        &items,
        &ConfigIoOptions::default(),
        &policy,
    )
    .unwrap_err();
    assert_eq!(err_code(&err), "root_escape");
    // 原子性预检：合法文件原样未改，越界文件未落盘，事务根无半成品。
    assert_eq!(fs::read(&inside).unwrap(), b"original");
    assert!(!outside.exists());
    assert!(!txn_root.exists() || !txn_root.read_dir().unwrap().any(|e| e.is_ok()));
}

// ---------------------------------------------------------------------------
// 跨进程 / 跨线程排他锁
// ---------------------------------------------------------------------------

#[test]
fn lock_second_try_lock_blocked_while_held_then_released() {
    let tmp = TempDir::new("lock-single").unwrap();
    let path = tmp.path().join(".config-io.lock");
    let first = RootFileLock::acquire(&path, std::time::Duration::from_secs(5)).unwrap();
    let second = RootFileLock::try_acquire(&path).unwrap();
    assert!(second.is_none(), "持锁期间第二次获取应被阻塞");
    drop(first);
    let third = RootFileLock::try_acquire(&path).unwrap();
    assert!(third.is_some(), "释放后应能重新加锁");
}

#[test]
fn concurrent_writers_shared_root_final_content_is_one_snapshot() {
    let tmp = TempDir::new("lock-concurrent").unwrap();
    let txn_root = tmp.path().join("txn");
    let shared = tmp.path().join("shared.json");
    fs::write(&shared, b"v0").unwrap();
    let winners = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut handles = Vec::new();

    for i in 0..8 {
        let shared = shared.clone();
        let txn_root = txn_root.clone();
        let winners = winners.clone();
        handles.push(std::thread::spawn(move || -> Result<(), String> {
            let item = WriteItem::text(&shared, format!(r#"{{"v":{i}}}"#));
            let opts = ConfigIoOptions::default();
            match super::write_config_transactional(&txn_root, &[item], &opts) {
                Ok(outcome) if outcome.committed => {
                    winners.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                }
                Ok(_) => Err("not committed".to_string()),
                Err(e) => Err(format!("{}|{}", e.code, e.message)),
            }
        }));
    }
    let mut errs: Vec<Result<(), String>> = Vec::new();
    for h in handles {
        errs.push(h.join().unwrap());
    }
    let err_texts: Vec<String> = errs
        .iter()
        .filter_map(|r| r.as_ref().err().cloned())
        .collect();
    assert!(err_texts.is_empty(), "并发写报错: {err_texts:?}");
    assert_eq!(winners.load(Ordering::SeqCst), 8);

    let final_bytes = fs::read(&shared).unwrap();
    let mut valid = false;
    for i in 0..8 {
        if final_bytes == format!(r#"{{"v":{i}}}"#).as_bytes() {
            valid = true;
        }
    }
    assert!(valid, "最终内容必须是某一次的完整快照，实际: {:?}", final_bytes);
}

#[test]
fn lock_file_persists_after_release() {
    let tmp = TempDir::new("lock-persist").unwrap();
    let path = tmp.path().join(".config-io.lock");
    {
        let _lock = RootFileLock::acquire(&path, std::time::Duration::from_secs(5)).unwrap();
    }
    assert!(path.exists(), "锁文件常驻不删除");
}

#[test]
fn lock_acquire_auto_creates_nested_parent_dir() {
    let tmp = TempDir::new("lock-mkdir").unwrap();
    let nested = tmp.path().join("deep").join("txn");
    let path = nested.join(".config-io.lock");
    {
        let _lock = RootFileLock::acquire(&path, std::time::Duration::from_secs(5)).unwrap();
        assert!(path.exists());
    }
    assert!(nested.exists(), "锁文件父目录应被自动创建");
    assert!(path.exists());
}

#[test]
fn lock_path_getter_returns_requested_path() {
    let tmp = TempDir::new("lock-path").unwrap();
    let path = tmp.path().join(".config-io.lock");
    let lock = RootFileLock::acquire(&path, std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(lock.lock_path(), &path);
}

#[test]
fn recover_on_startup_missing_root_is_empty_and_idempotent() {
    let tmp = TempDir::new("recover-missing").unwrap();
    let missing = tmp.path().join("does-not-exist-txn");
    let report = super::recover_on_startup(&missing).unwrap();
    assert_eq!(report["rolledBack"].as_u64().unwrap(), 0);
    assert_eq!(report["committedCleaned"].as_u64().unwrap(), 0);
    assert_eq!(report["corruptQuarantined"].as_u64().unwrap(), 0);
    // 第二次调用同样幂等返回空报告。
    let again = super::recover_on_startup(&missing).unwrap();
    assert_eq!(again["rolledBack"].as_u64().unwrap(), 0);
}

#[test]
fn write_in_roots_two_files_both_committed() {
    let tmp = TempDir::new("roots-two").unwrap();
    let root = tmp.path().join("home");
    fs::create_dir_all(&root).unwrap();
    let txn_root = tmp.path().join("txn");
    let a = root.join("a.json");
    let b = root.join("nested").join("b.json");
    let items = vec![
        WriteItem::text(&a, r#"{"k":"a"}"#),
        WriteItem::text(&b, r#"{"k":"b"}"#),
    ];
    let policy = WriteRootPolicy::new(vec![root.clone()]);
    let outcome = write_config_transactional_in_roots(
        &txn_root,
        &items,
        &ConfigIoOptions::default(),
        &policy,
    )
    .unwrap();
    assert!(outcome.committed);
    assert_eq!(fs::read(&a).unwrap(), r#"{"k":"a"}"#.as_bytes());
    assert_eq!(fs::read(&b).unwrap(), r#"{"k":"b"}"#.as_bytes());
}
