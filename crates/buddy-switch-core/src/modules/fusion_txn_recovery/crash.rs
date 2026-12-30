//! 真实子进程硬杀崩溃测试共享 harness。
//!
//! 干净模式（spec-w6-f §4）：父进程测试函数自身是真实断言测试；开头检测
//! `WBSTXN_CRASH_CHILD` 环境变量，存在则扮演 worker 执行事务并 `exit(137)`，
//! 正常父进程运行时执行全部断言。不包含任何空凑数测试。

use super::data_move::{DataMoveConfig, MoveFault, recover_data_move};
use super::txn::{begin_txn, commit_txn, FaultInjection, TxOp};
use super::util::sha256_file;
use std::fs;
use std::path::PathBuf;

/// 固定批事务布局：5 个文件（含中文目录），返回目标路径、事务前哈希、ops。
pub fn build_batch_layout(work: &std::path::Path) -> (Vec<PathBuf>, Vec<String>, Vec<TxOp>) {
    let root = work.join("root");
    let layout = vec![
        (root.join("a.txt"), "alpha v1".as_bytes().to_vec()),
        (root.join("sub/b.txt"), "beta v1".as_bytes().to_vec()),
        (root.join("sub/中文目录/c.txt"), "伽马 v1".as_bytes().to_vec()),
        (root.join("d.txt"), "delta v1".as_bytes().to_vec()),
        (root.join("e.txt"), "epsilon v1".as_bytes().to_vec()),
    ];
    let mut targets = Vec::new();
    let mut before = Vec::new();
    for (p, c) in &layout {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, c).unwrap();
        before.push(sha256_file(p).unwrap());
        targets.push(p.clone());
    }
    let ops: Vec<TxOp> = targets
        .iter()
        .enumerate()
        .map(|(i, p)| TxOp {
            target: p.clone(),
            content: format!("crash-new v{}", i).into_bytes(),
            expected_before_sha256: None,
        })
        .collect();
    (targets, before, ops)
}

/// 固定搬迁布局：源目录 4 个文件，指针指向源目录。
pub fn build_move_layout(work: &std::path::Path) -> (PathBuf, PathBuf, PathBuf, Vec<(PathBuf, String)>) {
    let source = work.join("src");
    let dest = work.join("dest");
    let pointer = work.join("data-root.json");
    let files = vec![
        (source.join("config.json"), b"{\"k\": 1}".to_vec()),
        (source.join("sub/a.txt"), b"alpha".to_vec()),
        (source.join("sub/deep/b.bin"), vec![0u8, 1, 2, 3, 255]),
        (source.join("notes.md"), "# notes".as_bytes().to_vec()),
    ];
    let mut expected = Vec::new();
    for (p, c) in &files {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, c).unwrap();
        expected.push((p.clone(), sha256_file(p).unwrap()));
    }
    super::data_move::write_pointer(&pointer, &source).unwrap();
    (source, dest, pointer, expected)
}

fn crash_at() -> usize {
    std::env::var("CRASH_AT").ok().and_then(|s| s.parse().ok()).unwrap_or(0)
}

/// 子进程入口：批事务硬杀。
pub fn run_batch_child() {
    let work = PathBuf::from(std::env::var("WBSTXN_TMP").expect("WBSTXN_TMP"));
    let (_targets, _before, ops) = build_batch_layout(&work);
    let txn = begin_txn(&work.join("txn"), ops, "child-batch").unwrap();
    let at = crash_at();
    let _ = commit_txn(
        txn,
        Some(FaultInjection { fail_before_op_index: Some(at), simulate_hard_crash: true }),
    );
}

/// 子进程入口：搬迁硬杀（复制第 k 个文件中途退出）。
pub fn run_move_child() {
    let work = PathBuf::from(std::env::var("WBSTXN_TMP").expect("WBSTXN_TMP"));
    let (source, dest, pointer, _expected) = build_move_layout(&work);
    let cfg = DataMoveConfig {
        source_dir: source,
        dest_dir: dest,
        pointer_file: pointer,
        archive_source: false,
        max_retries: 3,
        txn_id: "child-move".to_string(),
    };
    let _ = super::data_move::run_data_move(&cfg, MoveFault::CrashAtFile(crash_at()));
}

/// 子进程总入口：按 `CRASH_MODE` 分发。
pub fn run_crash_child() {
    match std::env::var("CRASH_MODE").unwrap_or_default().as_str() {
        "move" => run_move_child(),
        _ => run_batch_child(),
    }
}

/// 父进程：启动真实子进程执行事务并在指定点硬杀，返回输出。
/// `filter` 为唯一叶子测试名（子进程据此只匹配到被调用的那个测试）。
pub fn spawn_child(filter: &str, mode: &str, at: usize, work: &std::path::Path) -> std::process::Output {
    let exe = std::env::current_exe().expect("current_exe");
    std::process::Command::new(exe)
        .arg(filter)
        .arg("--nocapture")
        .env("WBSTXN_CRASH_CHILD", "1")
        .env("CRASH_MODE", mode)
        .env("CRASH_AT", at.to_string())
        .env("WBSTXN_TMP", work)
        .output()
        .expect("启动崩溃子进程")
}

/// 搬迁恢复辅助（父进程断言用）。
pub fn recover_move(work: &std::path::Path, txn_id: &str) -> super::data_move::DataMoveReport {
    let dest = work.join("dest");
    let journal_dir = dest.join(format!(".staging-{}", txn_id));
    let pointer = work.join("data-root.json");
    recover_data_move(&journal_dir, &pointer).expect("搬迁恢复")
}
