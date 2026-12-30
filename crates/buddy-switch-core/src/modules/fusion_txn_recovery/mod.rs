//! Wave 6 轨道 F：跨进程多文件事务日志崩溃恢复 + COMP-06 跨盘 data move 搬迁事务内核。
//!
//! 本模块自包含：只依赖标准库与白名单 crate（`serde` / `serde_json` / `sha2`），
//! 不引用任何其它 `fusion_*` 模块。
//!
//! - [`txn`]：§9.1 多文件批事务 begin/commit/崩溃恢复状态机。
//! - [`data_move`]：COMP-06 跨盘搬迁事务、`.portable` 便携模式解析。
//! - [`crash`]：真实子进程硬杀崩溃测试共享 harness（仅测试期使用）。
//! - [`util`]：SHA-256、hex、RAII TempDir、原子写、路径归一化与重试。

pub mod crash;
pub mod data_move;
pub mod txn;
pub mod util;

pub use data_move::{
    data_move_precheck_preview, resolve_data_root, DataMoveConfig, DataMoveReport,
    DataRootResolution, MoveFault,
};
pub use txn::{
    begin_txn, commit_txn, recover_txn_root, ActiveTxn, BeforeState, FaultInjection,
    RecoveryReport, TxnError, TxnErrorKind, TxOp, TxOpRecord,
};

use std::fs;
use util::TempDir;

/// 跨层自检入口：在临时目录跑一轮小型事务提交 + 一次进程内回滚演练，返回摘要。
/// 不触碰任何业务目录。
pub fn txn_journal_selftest_report() -> serde_json::Value {
    let tmp = match TempDir::new("selftest") {
        Ok(t) => t,
        Err(e) => return serde_json::json!({ "ok": false, "error": e.to_string() }),
    };
    let root = tmp.path().join("txn");
    let target = tmp.path().join("selftest.bin");

    if let Err(e) = fs::write(&target, b"orig") {
        return serde_json::json!({ "ok": false, "error": e.to_string() });
    }

    // 第一轮：正常提交。
    let ops1 = vec![TxOp {
        target: target.clone(),
        content: b"committed-payload".to_vec(),
        expected_before_sha256: None,
    }];
    let txn1 = match begin_txn(&root, ops1, "selftest-commit") {
        Ok(t) => t,
        Err(e) => return serde_json::json!({ "ok": false, "error": e.to_string() }),
    };
    if let Err(e) = commit_txn(txn1, None) {
        return serde_json::json!({ "ok": false, "error": e.to_string() });
    }
    let committed_bytes = fs::read(&target).map(|b| b.len()).unwrap_or(0);
    let snapshot = util::sha256_file(&target).ok();

    // 第二轮：进程内故障注入，应自动回滚到快照。
    let ops2 = vec![TxOp {
        target: target.clone(),
        content: b"rollback-payload".to_vec(),
        expected_before_sha256: None,
    }];
    let txn2 = match begin_txn(&root, ops2, "selftest-rollback") {
        Ok(t) => t,
        Err(e) => return serde_json::json!({ "ok": false, "error": e.to_string() }),
    };
    let fault = FaultInjection { fail_before_op_index: Some(0), simulate_hard_crash: false };
    let _ = commit_txn(txn2, Some(fault));

    let restored = util::sha256_file(&target).ok();
    let rollback_restored = restored.as_deref() == snapshot.as_deref();
    let leftover = txn::leftover_tmp_files(&root).len();
    serde_json::json!({
        "ok": rollback_restored,
        "committedBytes": committed_bytes,
        "rollbackRestored": rollback_restored,
        "leftoverTempFiles": leftover,
    })
}

#[cfg(test)]
mod crash_tests {
    use super::*;
    use super::crash;
    use super::data_move::recover_data_move;
    use super::util::TempDir;

    fn batch_parent(name: &str, at: usize) {
        let tmp = TempDir::new("crash-batch").unwrap();
        let work = tmp.path().to_path_buf();
        let (targets, before, _ops) = crash::build_batch_layout(&work);
        let out = crash::spawn_child(name, "batch", at, &work);
        assert!(!out.status.success(), "子进程应被硬杀");
        assert_eq!(
            out.status.code(),
            Some(137),
            "批事务子进程应以 exit(137) 硬杀，stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let report = recover_txn_root(&work.join("txn")).unwrap();
        for (i, t) in targets.iter().enumerate() {
            assert_eq!(util::sha256_file(t).unwrap(), before[i], "op {} 未恢复", i);
        }
        let r2 = recover_txn_root(&work.join("txn")).unwrap();
        assert_eq!(r2.rolled_back, 0, "第二次恢复必须幂等");
        assert_eq!(report.rolled_back, 1);
    }

    #[test]
    fn batch_hard_kill_at_0() {
        if std::env::var_os("WBSTXN_CRASH_CHILD").is_some() {
            crash::run_crash_child();
            return;
        }
        batch_parent("batch_hard_kill_at_0", 0);
    }

    #[test]
    fn batch_hard_kill_at_1() {
        if std::env::var_os("WBSTXN_CRASH_CHILD").is_some() {
            crash::run_crash_child();
            return;
        }
        batch_parent("batch_hard_kill_at_1", 1);
    }

    #[test]
    fn batch_hard_kill_at_2() {
        if std::env::var_os("WBSTXN_CRASH_CHILD").is_some() {
            crash::run_crash_child();
            return;
        }
        batch_parent("batch_hard_kill_at_2", 2);
    }

    #[test]
    fn batch_hard_kill_at_3() {
        if std::env::var_os("WBSTXN_CRASH_CHILD").is_some() {
            crash::run_crash_child();
            return;
        }
        batch_parent("batch_hard_kill_at_3", 3);
    }

    #[test]
    fn batch_hard_kill_at_4() {
        if std::env::var_os("WBSTXN_CRASH_CHILD").is_some() {
            crash::run_crash_child();
            return;
        }
        batch_parent("batch_hard_kill_at_4", 4);
    }

    #[test]
    fn batch_hard_kill_after_all_renames() {
        if std::env::var_os("WBSTXN_CRASH_CHILD").is_some() {
            crash::run_crash_child();
            return;
        }
        batch_parent("batch_hard_kill_after_all_renames", 5);
    }

    fn move_parent(name: &str, at: usize) {
        let tmp = TempDir::new("crash-move").unwrap();
        let work = tmp.path().to_path_buf();
        let (source, _dest, pointer, expected) = crash::build_move_layout(&work);
        let out = crash::spawn_child(name, "move", at, &work);
        assert!(!out.status.success(), "搬迁子进程应被硬杀");
        assert_eq!(
            out.status.code(),
            Some(137),
            "搬迁子进程应以 exit(137) 硬杀，stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        // 指针仍指向源目录。
        let current = data_move::read_pointer_for_test(&pointer).unwrap();
        assert_eq!(current, Some(source.clone()));
        // 源目录字节未变。
        for (p, h) in &expected {
            assert_eq!(util::sha256_file(p).unwrap(), *h);
        }
        let report = crash::recover_move(&work, "child-move");
        assert_eq!(report.rolled_back, 1);
        let staging = work.join("dest").join(".staging-child-move");
        assert!(!staging.exists(), "staging 半成品应被清理");
        let r2 = recover_data_move(&staging, &pointer).unwrap();
        assert_eq!(r2.rolled_back, 0);
        assert_eq!(util::sha256_file(&source.join("config.json")).unwrap(), expected[0].1);
    }

    #[test]
    fn move_hard_kill_at_0() {
        if std::env::var_os("WBSTXN_CRASH_CHILD").is_some() {
            crash::run_crash_child();
            return;
        }
        move_parent("move_hard_kill_at_0", 0);
    }

    #[test]
    fn move_hard_kill_at_1() {
        if std::env::var_os("WBSTXN_CRASH_CHILD").is_some() {
            crash::run_crash_child();
            return;
        }
        move_parent("move_hard_kill_at_1", 1);
    }

    #[test]
    fn move_hard_kill_at_2() {
        if std::env::var_os("WBSTXN_CRASH_CHILD").is_some() {
            crash::run_crash_child();
            return;
        }
        move_parent("move_hard_kill_at_2", 2);
    }

    #[test]
    fn move_hard_kill_at_3() {
        if std::env::var_os("WBSTXN_CRASH_CHILD").is_some() {
            crash::run_crash_child();
            return;
        }
        move_parent("move_hard_kill_at_3", 3);
    }

    #[test]
    fn selftest_report_drills_commit_and_rollback() {
        let v = txn_journal_selftest_report();
        assert!(v["ok"].as_bool().unwrap());
        assert!(v["rollbackRestored"].as_bool().unwrap());
        assert_eq!(v["leftoverTempFiles"].as_u64().unwrap(), 0);
    }

    #[test]
    fn move_precheck_preview_is_pure() {
        let tmp = TempDir::new("preview").unwrap();
        let v = data_move_precheck_preview(
            tmp.path().join("src").to_string_lossy().into_owned(),
            tmp.path().join("dest").to_string_lossy().into_owned(),
        );
        assert!(!v["ok"].as_bool().unwrap());
    }
}
