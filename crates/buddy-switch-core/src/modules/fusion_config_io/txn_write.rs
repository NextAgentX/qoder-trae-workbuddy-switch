//! 事务写盘入口与启动恢复入口、非事务兼容包装。

use crate::modules::fusion_cfg_env::atomic_symlink::atomic_write_preserving_symlink;
use crate::modules::fusion_config_io::error::{codes, ConfigIoError};
use crate::modules::fusion_config_io::locking::{RootFileLock, DEFAULT_LOCK_TIMEOUT};
use crate::modules::fusion_config_io::options::{ConfigIoOptions, WriteItem};
use crate::modules::fusion_config_io::plan::{plan_config_write, ConfigWriteOutcome};
use crate::modules::fusion_txn_recovery::txn::{
    begin_txn, commit_txn, recover_txn_root, TxOp, TxnError, TxnErrorKind,
};
use crate::modules::fusion_txn_recovery::util::{now_unix_ms, sha256_file};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TXN_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 生成事务 ID：时间戳 + 进程号 + 原子计数器；不含路径分隔符与 `..`。
fn new_txn_id(tag: &str) -> String {
    let n = TXN_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{}-{}-{}", tag, now_unix_ms(), std::process::id(), n)
}

fn map_txn_error(e: TxnError) -> ConfigIoError {
    let code = match e.kind {
        TxnErrorKind::CasMismatch => codes::CAS_MISMATCH,
        TxnErrorKind::InvalidArg => codes::INVALID_ARG,
        TxnErrorKind::Io => codes::IO,
        TxnErrorKind::BadManifest | TxnErrorKind::StorageFull => codes::TXN_FAILED,
    };
    ConfigIoError::new(code, format!("事务失败: {}", e.message))
}

fn map_recovery_error(e: TxnError) -> ConfigIoError {
    ConfigIoError::new(codes::RECOVERY_FAILED, format!("写前恢复失败: {}", e.message))
}

/// 事务提交：先计划 → 跨进程排他锁 → 恢复上次残留 → 映射 `TxOp` → begin/commit 原子事务
/// → 提交后校验哈希。
///
/// - 持锁期间调用 `recover_txn_root` 清理崩溃残留；恢复本身失败则 fail-closed 返回
///   [`codes::RECOVERY_FAILED`]。
/// - `options.dry_run` 为 true，或计划全部为 `noop` 时，不加锁、不恢复、直接返回计划，不动磁盘目标。
/// - `TxOp.target` 使用软链解析后的真实落点，事务 rename 替换真实目标文件，软链本身不破链。
/// - 排他锁只活在本函数栈上，不塞进返回对象跨线程传递。
///
/// 注意：本函数为同步入口；底层 `ActiveTxn` 含 `Rc`，不是 `Send`，不得跨 `.await` 或线程持有。
pub fn write_config_transactional(
    txn_root: &Path,
    files: &[WriteItem],
    options: &ConfigIoOptions,
) -> Result<ConfigWriteOutcome, ConfigIoError> {
    run_committed_write(txn_root, files, options)
}

/// 写路径内部共享实现（供根包含加固入口复用）。先做纯计划 / 预检，非干跑时获取事务根级
/// 排他锁；锁内重新基于最新文件状态计算计划，再恢复残留并 begin/commit。
pub(super) fn run_committed_write(
    txn_root: &Path,
    files: &[WriteItem],
    options: &ConfigIoOptions,
) -> Result<ConfigWriteOutcome, ConfigIoError> {
    // 1) 纯计划 / 预检（不写盘、不建 journal、不加锁）。
    let mut outcome = plan_config_write(files, options)?;

    // 2) 干跑或全部 noop：不落盘，也不创建事务根。
    let all_noop = outcome.targets.iter().all(|t| t.action == "noop");
    if options.dry_run || all_noop {
        return Ok(outcome);
    }

    // 3) 跨进程 / 跨线程排他锁（advisory），串行写与恢复；守卫留在栈上。
    let _lock = RootFileLock::acquire(
        &txn_root.join(".config-io.lock"),
        DEFAULT_LOCK_TIMEOUT,
    )?;

    // 4) 持锁状态下写前恢复上次未完成的残留事务。
    let report = recover_txn_root(txn_root).map_err(map_recovery_error)?;

    // 5) 锁内重算计划：临界区内每个写者都基于前一个写者提交后的最新文件状态
    //    得到 before/after 哈希与动作；重算后保留上一步恢复报告字段，避免被新计划覆盖。
    let mut fresh = plan_config_write(files, options)?;
    fresh.recovered_before_write = report.rolled_back > 0 || report.committed_cleaned > 0;
    fresh.recovered_rolled_back = report.rolled_back;
    fresh.recovered_committed_cleaned = report.committed_cleaned;
    fresh.recovered_corrupt_quarantined = report.corrupt_quarantined;
    outcome = fresh;
    if outcome.targets.iter().all(|t| t.action == "noop") {
        return Ok(outcome);
    }

    // 6) 映射 TxOp：目标用解析后的真实落点；CAS 前置哈希沿用调用方显式期望（None 不校验）。
    let ops: Vec<TxOp> = files
        .iter()
        .zip(outcome.targets.iter())
        .filter(|(_, t)| t.action != "noop")
        .map(|(item, target)| TxOp {
            target: target.resolved_target.clone(),
            content: item.content.clone(),
            expected_before_sha256: item.expected_before_sha256.clone(),
        })
        .collect();

    // 7) begin → commit（事务内部自带失败逆序回滚）。
    let txn_id = new_txn_id("p1");
    let active = begin_txn(txn_root, ops, &txn_id).map_err(map_txn_error)?;
    commit_txn(active, None).map_err(map_txn_error)?;

    // 8) 提交后校验每个目标当前字节哈希 == 计划 after_sha256。
    for target in outcome.targets.iter().filter(|t| t.action != "noop") {
        let current = sha256_file(&target.resolved_target)
            .map_err(|e| ConfigIoError::new(codes::IO, format!("提交后校验读取失败: {e}"))
                .with_path(&target.resolved_target))?;
        if !current.eq_ignore_ascii_case(&target.after_sha256) {
            return Err(ConfigIoError::new(
                codes::TXN_FAILED,
                "提交后哈希校验与计划不符",
            )
            .with_path(&target.resolved_target));
        }
    }

    outcome.committed = true;
    Ok(outcome)
}

/// 启动恢复入口：扫描事务根目录，逆序回滚未完成事务、清理已完成事务、隔离坏 manifest。
///
/// 返回序列化报告（`rolledBack` / `committedCleaned` / `corruptQuarantined` / `details`）。
/// `txn_root` 不存在时返回空报告（幂等）。
pub fn recover_on_startup(txn_root: &Path) -> Result<serde_json::Value, ConfigIoError> {
    // 恢复路径同样持事务根级排他锁，避免与并发写交错；根目录不存在时无需加锁（幂等空报告）。
    let _lock = if txn_root.exists() {
        Some(RootFileLock::acquire(
            &txn_root.join(".config-io.lock"),
            DEFAULT_LOCK_TIMEOUT,
        )?)
    } else {
        None
    };
    let report = recover_txn_root(txn_root).map_err(map_recovery_error)?;
    Ok(json!({
        "scanned": true,
        "rolledBack": report.rolled_back,
        "committedCleaned": report.committed_cleaned,
        "corruptQuarantined": report.corrupt_quarantined,
        "details": report.details,
    }))
}

/// 非事务便捷包装：单文件快速原子写，保留软链指向，返回实际写入的真实落点。
///
/// 适用场景：单文件、无需跨文件一致性的快速落盘；底层对接
/// `fusion_cfg_env::atomic_symlink::atomic_write_preserving_symlink`。
/// 多文件需要原子一致性时请用 [`write_config_transactional`]。
pub fn write_text_preserving_symlink(
    path: &Path,
    content: &str,
) -> Result<PathBuf, ConfigIoError> {
    atomic_write_preserving_symlink(path, content.as_bytes())
        .map_err(|e| ConfigIoError::new(codes::IO, format!("原子写失败: {e}")).with_path(path))
}

/// 非事务 / 事务双路径便捷包装。
///
/// - `use_txn = false`：对接主仓 `config::atomic_write_bytes`（临时文件 + rename，单文件原子写）；
/// - `use_txn = true`：走 [`write_config_transactional`] 单文件事务（带 journal 与崩溃恢复），
///   `txn_root` 为事务记录目录根。
pub fn write_bytes_with_config_atomic(
    path: &Path,
    content: &[u8],
    use_txn: bool,
    txn_root: &Path,
) -> Result<(), ConfigIoError> {
    if use_txn {
        let item = WriteItem::bytes(path.to_path_buf(), content.to_vec());
        write_config_transactional(txn_root, &[item], &ConfigIoOptions::default())?;
        Ok(())
    } else {
        crate::modules::config::atomic_write_bytes(path, content)
            .map_err(|e| ConfigIoError::new(codes::IO, format!("原子写失败: {e}")).with_path(path))
    }
}
