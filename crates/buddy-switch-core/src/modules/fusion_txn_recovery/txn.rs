//! §9.1 跨进程多文件批事务：`TxnBatch` begin/commit/崩溃恢复状态机。
//!
//! 不变量：
//! - `prepared` 阶段：所有目标文件一个字节都还没改，before-image 已备份并 fsync；
//! - `applying` 阶段：按序同卷原子 rename，已改名的逆序可回滚；
//! - `committed`：manifest 落盘后由启动恢复扫描幂等确认并清理。
//!
//! 只使用标准库 + `serde`/`serde_json`/`sha2`。

use super::util::{
    atomic_write_bytes, is_ancestor_or_equal, now_unix_ms, rename_atomic, sha256_file,
    sha256_hex, tmp_sibling, retry_with_backoff,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

/// 事务错误分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxnErrorKind {
    /// 文件系统 IO 错误。
    Io,
    /// CAS 前置哈希不符（并发覆盖保护）。
    CasMismatch,
    /// manifest 损坏 / 不可解析。
    BadManifest,
    /// 参数非法。
    InvalidArg,
    /// 模拟磁盘满。
    StorageFull,
}

impl std::fmt::Display for TxnErrorKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            TxnErrorKind::Io => "io",
            TxnErrorKind::CasMismatch => "cas_mismatch",
            TxnErrorKind::BadManifest => "bad_manifest",
            TxnErrorKind::InvalidArg => "invalid_arg",
            TxnErrorKind::StorageFull => "storage_full",
        };
        f.write_str(s)
    }
}

/// 事务操作与恢复统一错误。
#[derive(Debug)]
pub struct TxnError {
    pub kind: TxnErrorKind,
    pub message: String,
}

impl TxnError {
    pub fn new(kind: TxnErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
    pub fn io(err: io::Error, context: &str) -> Self {
        Self { kind: TxnErrorKind::Io, message: format!("{context}: {err}") }
    }
}

impl std::fmt::Display for TxnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "txn[{}]: {}", self.kind, self.message)
    }
}

impl std::error::Error for TxnError {}

impl From<io::Error> for TxnError {
    fn from(e: io::Error) -> Self {
        Self::new(TxnErrorKind::Io, e.to_string())
    }
}

impl From<serde_json::Error> for TxnError {
    fn from(e: serde_json::Error) -> Self {
        Self::new(TxnErrorKind::BadManifest, e.to_string())
    }
}

/// 事务执行前目标文件的状态（显式区分缺失 / 存在且带前置哈希）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeforeState {
    Missing,
    PresentWithSha(String),
}

/// 单个事务操作：目标路径 + 新内容 + 可选前置哈希 CAS。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TxOp {
    pub target: PathBuf,
    pub content: Vec<u8>,
    /// `Some(hex)` 时执行前校验目标当前哈希等于该值；`None` 不校验前置哈希。
    pub expected_before_sha256: Option<String>,
}

/// manifest 中持久化的操作记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TxOpRecord {
    pub target: String,
    pub backup_file: Option<String>,
    pub before_sha256: Option<String>,
    pub before_existed: bool,
    pub was_readonly: bool,
    pub new_tmp_path: String,
    pub after_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Manifest {
    version: u32,
    txn_id: String,
    state: String,
    created_unix_ms: i64,
    ops: Vec<TxOpRecord>,
}

/// 故障注入：进程内失败回滚 / 子进程硬杀（`kill -9` 语义）。
#[derive(Debug, Clone, Default)]
pub struct FaultInjection {
    /// 在该 op 索引前触发故障；`None` 不注入。
    pub fail_before_op_index: Option<usize>,
    /// `true` 时直接 `std::process::exit(137)`，不跑 Drop、不回滚。
    pub simulate_hard_crash: bool,
}

/// 已 begin 的活动事务。
pub struct ActiveTxn {
    pub txn_root: PathBuf,
    pub txn_dir: PathBuf,
    pub txn_id: String,
    pub ops: Vec<TxOpRecord>,
    sleeper: Rc<dyn Fn(Duration)>,
    max_retries: u32,
    backoff: Duration,
}

impl std::fmt::Debug for ActiveTxn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveTxn")
            .field("txn_root", &self.txn_root)
            .field("txn_id", &self.txn_id)
            .field("ops", &self.ops)
            .finish()
    }
}

impl ActiveTxn {
    /// 注入可计数 sleeper（测试用，不拖慢单测）。
    pub fn with_sleeper(mut self, sleeper: Rc<dyn Fn(Duration)>) -> Self {
        self.sleeper = sleeper;
        self
    }

    /// 设置句柄占用重试次数与退避。
    pub fn with_retry(mut self, max_retries: u32, backoff: Duration) -> Self {
        self.max_retries = max_retries;
        self.backoff = backoff;
        self
    }
}

const MANIFEST_NAME: &str = "manifest.json";
const BACKUP_DIR: &str = "backup";

fn validate_txn_id(txn_id: &str) -> Result<(), TxnError> {
    if txn_id.is_empty() || txn_id == "." || txn_id == ".." {
        return Err(TxnError::new(TxnErrorKind::InvalidArg, "txn_id 为空或非法"));
    }
    if txn_id.contains('/') || txn_id.contains('\\') || txn_id.contains("..") {
        return Err(TxnError::new(TxnErrorKind::InvalidArg, "txn_id 含路径分隔符"));
    }
    Ok(())
}

/// begin 事务：预检 CAS → before-image 备份 → 写 prepared manifest → 写同卷临时文件。
/// 预检阶段任一不符则不写任何目标，清理临时事务目录后返回错误。
pub fn begin_txn(
    txn_root: &Path,
    ops: Vec<TxOp>,
    txn_id: &str,
) -> Result<ActiveTxn, TxnError> {
    validate_txn_id(txn_id)?;
    if ops.is_empty() {
        // 空 ops 是合法幂等事务；仍然落一个可提交的活动事务。
    }

    // 1) 预检：逐目标读当前状态并校验 CAS。此阶段不写任何目标。
    let mut preflight: Vec<(TxOp, BeforeState)> = Vec::with_capacity(ops.len());
    for op in &ops {
        let state = match fs::read(&op.target) {
            Ok(bytes) => {
                let sha = sha256_hex(&bytes);
                if let Some(expected) = &op.expected_before_sha256 {
                    if !sha_eq(expected, &sha) {
                        return Err(TxnError::new(
                            TxnErrorKind::CasMismatch,
                            format!("CAS 前置哈希不符: {}", op.target.display()),
                        ));
                    }
                }
                BeforeState::PresentWithSha(sha)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if op.expected_before_sha256.as_deref().is_some_and(|s| s != "missing") {
                    return Err(TxnError::new(
                        TxnErrorKind::CasMismatch,
                        format!("目标缺失但预期存在: {}", op.target.display()),
                    ));
                }
                BeforeState::Missing
            }
            Err(e) => return Err(TxnError::io(e, &format!("预检读取 {}", op.target.display()))),
        };
        preflight.push((op.clone(), state));
    }

    // 2) 创建事务目录与备份目录。
    let txn_dir = txn_root.join(txn_id);
    if txn_dir.exists() {
        return Err(TxnError::new(
            TxnErrorKind::InvalidArg,
            format!("事务目录已存在: {}", txn_dir.display()),
        ));
    }
    let backup_dir = txn_dir.join(BACKUP_DIR);
    fs::create_dir_all(&backup_dir).map_err(|e| TxnError::io(e, "创建备份目录"))?;

    // 3) before-image 原字节备份（fsync）。
    let mut records: Vec<TxOpRecord> = Vec::with_capacity(preflight.len());
    for (idx, (op, state)) in preflight.iter().enumerate() {
        let (backup_file, before_sha256, before_existed, was_readonly) = match state {
            BeforeState::PresentWithSha(sha) => {
                let backup_name = format!("{}.bin", idx);
                let backup_path = backup_dir.join(&backup_name);
                let bytes = fs::read(&op.target)?;
                if sha256_hex(&bytes) != *sha {
                    return Err(TxnError::new(TxnErrorKind::CasMismatch, "备份前文件已变化"));
                }
                atomic_write_bytes(&backup_path, &bytes)?;
                let readonly = is_readonly(&op.target);
                (Some(backup_name), Some(sha.clone()), true, readonly)
            }
            BeforeState::Missing => (None, None, false, false),
        };
        let new_tmp = tmp_sibling(&op.target, &format!("{}-{}", txn_id, idx));
        let after_sha = sha256_hex(&op.content);
        records.push(TxOpRecord {
            target: op.target.to_string_lossy().into_owned(),
            backup_file,
            before_sha256,
            before_existed,
            was_readonly,
            new_tmp_path: new_tmp.to_string_lossy().into_owned(),
            after_sha256: after_sha,
        });
    }

    // 4) 写 prepared manifest（原子 tmp → rename）。
    let manifest = Manifest {
        version: 1,
        txn_id: txn_id.to_string(),
        state: "prepared".to_string(),
        created_unix_ms: now_unix_ms(),
        ops: records.clone(),
    };
    write_manifest(&txn_dir, &manifest)?;

    // 5) 写各目标同卷临时文件并 fsync。此时目标仍未改动。
    for (idx, rec) in records.iter().enumerate() {
        let op = &preflight[idx].0;
        if let Some(parent) = Path::new(&rec.new_tmp_path).parent() {
            fs::create_dir_all(parent)?;
        }
        atomic_write_bytes(Path::new(&rec.new_tmp_path), &op.content)?;
    }

    Ok(ActiveTxn {
        txn_root: txn_root.to_path_buf(),
        txn_dir,
        txn_id: txn_id.to_string(),
        ops: records,
        sleeper: Rc::new(|d| std::thread::sleep(d)),
        max_retries: 5,
        backoff: Duration::from_millis(30),
    })
}

fn sha_eq(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

fn write_manifest(txn_dir: &Path, manifest: &Manifest) -> Result<(), TxnError> {
    let json = serde_json::to_vec_pretty(manifest)
        .map_err(|e| TxnError::new(TxnErrorKind::BadManifest, e.to_string()))?;
    let path = txn_dir.join(MANIFEST_NAME);
    atomic_write_bytes(&path, &json)?;
    Ok(())
}

fn load_manifest(txn_dir: &Path) -> Result<Manifest, TxnError> {
    let path = txn_dir.join(MANIFEST_NAME);
    let text = fs::read_to_string(&path).map_err(|e| TxnError::io(e, "读取 manifest"))?;
    let manifest: Manifest = serde_json::from_str(&text)
        .map_err(|e| TxnError::new(TxnErrorKind::BadManifest, e.to_string()))?;
    Ok(manifest)
}

/// 提交事务：applying → 逐 op 同卷原子 rename → committed。
pub fn commit_txn(txn: ActiveTxn, fault: Option<FaultInjection>) -> Result<(), TxnError> {
    let fault = fault.unwrap_or_default();
    let total = txn.ops.len();

    // 标记 applying。
    let mut manifest = load_manifest(&txn.txn_dir)?;
    manifest.state = "applying".to_string();
    write_manifest(&txn.txn_dir, &manifest)?;

    let mut renamed: usize = 0;
    for i in 0..total {
        // 硬杀注入：在该 op 前直接退出，不跑 Drop、不回滚（模拟 kill -9）。
        if fault.simulate_hard_crash && fault.fail_before_op_index == Some(i) {
            std::process::exit(137);
        }
        // 进程内失败注入：回滚已 rename 的前缀后返回 Err。
        if !fault.simulate_hard_crash && fault.fail_before_op_index == Some(i) {
            rollback_prefix(&txn.ops[..renamed], &txn.txn_dir)?;
            cleanup_leftover_tmp(&txn.ops)?;
            fs::remove_dir_all(&txn.txn_dir).ok();
            return Err(TxnError::new(
                TxnErrorKind::Io,
                format!("注入故障：在 op {} 前失败，已回滚", i),
            ));
        }

        let rec = &txn.ops[i];
        let tmp = Path::new(&rec.new_tmp_path);
        let target = Path::new(&rec.target);
        let replace = current_hash(target).and_then(|current| {
            if current != rec.before_sha256 {
                return Err(TxnError::new(TxnErrorKind::CasMismatch, "提交前文件已变化"));
            }
            rename_target_with_retry(&txn, tmp, target, rec.before_existed)
        });
        if let Err(error) = replace {
            rollback_prefix(&txn.ops[..renamed], &txn.txn_dir)?;
            cleanup_leftover_tmp(&txn.ops)?;
            fs::remove_dir_all(&txn.txn_dir).ok();
            return Err(error);
        }
        renamed += 1;
    }

    // 硬杀注入：全部 rename 完成、committed 标记落盘前退出。
    if fault.simulate_hard_crash && fault.fail_before_op_index == Some(total) {
        std::process::exit(137);
    }

    // 标记 committed 并 fsync。
    let mut manifest = load_manifest(&txn.txn_dir)?;
    manifest.state = "committed".to_string();
    write_manifest(&txn.txn_dir, &manifest)?;
    Ok(())
}

fn rename_target_with_retry(
    txn: &ActiveTxn,
    tmp: &Path,
    target: &Path,
    existed: bool,
) -> Result<(), TxnError> {
    let sleeper = txn.sleeper.clone();
    let max = txn.max_retries;
    let backoff = txn.backoff;
    // 目标存在且只读：先清除只读位，rename 后恢复。
    let readonly = existed && is_readonly(target);
    if readonly {
        set_readonly(target, false)?;
    }
    let result = retry_with_backoff(max, backoff, sleeper.as_ref(), || {
        rename_atomic(tmp, target)
    });
    if readonly {
        let _ = set_readonly(target, true);
    }
    result.map_err(|e| TxnError::io(e, &format!("rename {} -> {}", tmp.display(), target.display())))?;
    Ok(())
}

fn current_hash(target: &Path) -> Result<Option<String>, TxnError> {
    match fs::symlink_metadata(target) {
        Ok(m) if m.is_file() => Ok(Some(sha256_file(target)?)),
        Ok(_) => Err(TxnError::new(TxnErrorKind::CasMismatch, "目标类型变化")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// 逆序回滚已 rename 的前缀（`renamed` 个 op）。
fn rollback_prefix(renamed: &[TxOpRecord], txn_dir: &Path) -> Result<(), TxnError> {
    for rec in renamed.iter().rev() {
        let target = Path::new(&rec.target);
        // 临时文件仍在表示尚未替换；外部写者的新版本也不可覆盖。
        if Path::new(&rec.new_tmp_path).exists() || current_hash(target)?.as_ref() != Some(&rec.after_sha256) {
            continue;
        }
        if rec.before_existed {
            let backup = match &rec.backup_file {
                Some(b) => txn_dir.join(BACKUP_DIR).join(b),
                None => {
                    return Err(TxnError::new(
                        TxnErrorKind::BadManifest,
                        format!("回滚缺少备份: {}", rec.target),
                    ))
                }
            };
            let bytes = fs::read(&backup)?;
            if Some(sha256_hex(&bytes)) != rec.before_sha256 {
                return Err(TxnError::new(TxnErrorKind::BadManifest, "回滚备份哈希不符"));
            }
            let restore_tmp = tmp_sibling(target, "restore");
            atomic_write_bytes(&restore_tmp, &bytes)?;
            rename_atomic(&restore_tmp, target)?;
            // 校验恢复后哈希 == before 哈希。
            let current = sha256_file(target)?;
            if let Some(before) = &rec.before_sha256 {
                if !sha_eq(before, &current) {
                    return Err(TxnError::new(
                        TxnErrorKind::BadManifest,
                        format!("回滚后哈希不符: {}", rec.target),
                    ));
                }
            }
        } else if target.exists() {
            fs::remove_file(target)?;
        }
    }
    Ok(())
}

/// 清理未被 rename 的残留临时文件。
fn cleanup_leftover_tmp(ops: &[TxOpRecord]) -> Result<(), TxnError> {
    for rec in ops {
        let tmp = Path::new(&rec.new_tmp_path);
        if tmp.exists() {
            fs::remove_file(tmp).ok();
        }
    }
    Ok(())
}

/// 启动恢复报告。
#[derive(Debug, Default, Serialize)]
pub struct RecoveryReport {
    /// 未 committed 并已逆序回滚的事务数。
    pub rolled_back: usize,
    /// committed 且幂等确认完成、已清理的事务数。
    pub committed_cleaned: usize,
    /// 损坏 manifest 被隔离的事务数（绝不删除目标文件）。
    pub corrupt_quarantined: usize,
    pub details: Vec<String>,
}

/// 扫描 `txn_root` 下所有事务目录，按 manifest 状态恢复。幂等。
pub fn recover_txn_root(txn_root: &Path) -> Result<RecoveryReport, TxnError> {
    let mut report = RecoveryReport::default();
    if !txn_root.exists() {
        return Ok(report);
    }
    let entries = match fs::read_dir(txn_root) {
        Ok(e) => e,
        Err(e) => return Err(TxnError::io(e, "扫描事务根目录")),
    };
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let dir = entry.path();
        match recover_one(&dir) {
            Ok(outcome) => match outcome {
                Outcome::RolledBack => report.rolled_back += 1,
                Outcome::CommittedCleaned => report.committed_cleaned += 1,
                Outcome::Skipped => {}
            },
            Err(e) => {
                // 恢复失败的事务隔离目录名，保留现场，不删除任何目标文件。
                report.corrupt_quarantined += 1;
                report.details.push(format!("{}: {}", dir.display(), e));
            }
        }
    }
    Ok(report)
}

enum Outcome {
    RolledBack,
    CommittedCleaned,
    Skipped,
}

fn recover_one(dir: &Path) -> Result<Outcome, TxnError> {
    let manifest_path = dir.join(MANIFEST_NAME);
    if !manifest_path.exists() {
        // 孤儿目录（无 manifest）：不动目标，仅记录。
        return Ok(Outcome::Skipped);
    }
    let text = match fs::read_to_string(&manifest_path) {
        Ok(t) => t,
        Err(e) => {
            quarantine_manifest(dir, &manifest_path)?;
            return Err(TxnError::io(e, "读取 manifest（已隔离）"));
        }
    };
    let manifest: Manifest = match serde_json::from_str(&text) {
        Ok(m) => m,
        Err(e) => {
            quarantine_manifest(dir, &manifest_path)?;
            return Err(TxnError::new(TxnErrorKind::BadManifest, e.to_string()));
        }
    };

    match manifest.state.as_str() {
        "prepared" | "applying" => {
            rollback_prefix(&manifest.ops, dir)?;
            cleanup_leftover_tmp(&manifest.ops)?;
            fs::remove_dir_all(dir).ok();
            Ok(Outcome::RolledBack)
        }
        "committed" => {
            // 幂等确认：所有目标当前哈希 == after_sha256。
            let mut all_ok = true;
            for rec in &manifest.ops {
                let target = Path::new(&rec.target);
                match sha256_file(target) {
                    Ok(current) => {
                        if !sha_eq(&rec.after_sha256, &current) {
                            all_ok = false;
                            // 极端边界：committed 标记落盘后仍有未落盘损坏，
                            // 若同卷临时文件还在，从临时文件重做提交。
                            let tmp = Path::new(&rec.new_tmp_path);
                            if tmp.exists() {
                                let _ = rename_atomic(tmp, target);
                                if let Ok(recheck) = sha256_file(target) {
                                    if sha_eq(&rec.after_sha256, &recheck) {
                                        all_ok = true;
                                    }
                                }
                            }
                        }
                    }
                    Err(_) => {
                        all_ok = false;
                        // 目标缺失：尝试从临时文件恢复。
                        let tmp = Path::new(&rec.new_tmp_path);
                        if tmp.exists() {
                            let _ = rename_atomic(tmp, target);
                        }
                    }
                }
            }
            if all_ok {
                fs::remove_dir_all(dir).ok();
                Ok(Outcome::CommittedCleaned)
            } else {
                Err(TxnError::new(
                    TxnErrorKind::BadManifest,
                    format!("committed 事务校验未通过: {}", dir.display()),
                ))
            }
        }
        other => Err(TxnError::new(
            TxnErrorKind::BadManifest,
            format!("未知 manifest 状态: {other}"),
        )),
    }
}

/// 损坏 manifest 隔离为 `manifest.corrupt`（保留现场，绝不删除目标）。
fn quarantine_manifest(dir: &Path, manifest_path: &Path) -> Result<(), TxnError> {
    let mut dest = dir.join("manifest.corrupt");
    if dest.exists() {
        let mut n = 1;
        loop {
            dest = dir.join(format!("manifest.corrupt.{n}"));
            if !dest.exists() {
                break;
            }
            n += 1;
        }
    }
    fs::rename(manifest_path, &dest).map_err(|e| TxnError::io(e, "隔离损坏 manifest"))?;
    Ok(())
}

// ---- 只读属性跨平台辅助 ----

fn is_readonly(path: &Path) -> bool {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(_) => return false,
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x1 != 0
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o200 == 0
    }
}

fn set_readonly(path: &Path, readonly: bool) -> Result<(), TxnError> {
    let meta = fs::metadata(path)?;
    #[cfg(windows)]
    {
        let mut perm = meta.permissions();
        perm.set_readonly(readonly);
        fs::set_permissions(path, perm)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perm = meta.permissions();
        let mode = perm.mode();
        perm.set_mode(if readonly { mode & !0o200 } else { mode | 0o200 });
        fs::set_permissions(path, perm)?;
    }
    Ok(())
}

/// 供 data move / 预检复用：判断两个路径是否构成自指或嵌套搬迁。
pub fn reject_nesting(source: &Path, dest: &Path) -> Result<(), TxnError> {
    if is_ancestor_or_equal(source, dest) || is_ancestor_or_equal(dest, source) {
        return Err(TxnError::new(
            TxnErrorKind::InvalidArg,
            "source 与 dest 相同或相互嵌套，拒绝搬迁",
        ));
    }
    Ok(())
}

/// 测试辅助：列出目录下残留的 `.wbstxn-*.tmp` 临时文件。
pub fn leftover_tmp_files(dir: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.contains(".wbstxn-") {
                    out.insert(p);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::util::TempDir;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn hash(path: &Path) -> Option<String> {
        sha256_file(path).ok()
    }

    #[test]
    fn normal_commit_multiple_files_chinese_names() {
        let tmp = TempDir::new("batch-normal").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(root.join("sub/中文目录")).unwrap();
        let targets = vec![
            (root.join("a.txt"), b"alpha v1".to_vec()),
            (root.join("sub/b.txt"), b"beta v1".to_vec()),
            (root.join("sub/中文目录/文件.txt"), "伽马 v1 中文".as_bytes().to_vec()),
        ];
        for (p, c) in &targets {
            fs::write(p, c).unwrap();
        }
        let ops: Vec<TxOp> = targets
            .iter()
            .enumerate()
            .map(|(i, (p, _))| TxOp {
                target: p.clone(),
                content: format!("new v{}", i).into_bytes(),
                expected_before_sha256: None,
            })
            .collect();
        let txn = begin_txn(&root, ops, "t1").unwrap();
        commit_txn(txn, None).unwrap();
        for (i, (p, _)) in targets.iter().enumerate() {
            assert_eq!(fs::read(p).unwrap(), format!("new v{}", i).as_bytes());
        }
        assert!(leftover_tmp_files(&root).is_empty());
    }

    #[test]
    fn late_creation_and_rename_failure_roll_back_only_our_changes() {
        let tmp = TempDir::new("late-change").unwrap();
        for conflict in [true, false] {
            let root = tmp.path().join(conflict.to_string());
            fs::create_dir_all(&root).unwrap();
            let a = root.join("a");
            let b = root.join("b");
            fs::write(&a, b"old").unwrap();
            let ops = vec![
                TxOp { target: a.clone(), content: b"new".to_vec(), expected_before_sha256: None },
                TxOp { target: b.clone(), content: b"new".to_vec(), expected_before_sha256: Some("missing".into()) },
            ];
            let txn = begin_txn(&root, ops, "late").unwrap();
            if conflict { fs::write(&b, b"external").unwrap(); }
            else { fs::remove_file(&txn.ops[1].new_tmp_path).unwrap(); }
            assert!(commit_txn(txn, None).is_err());
            assert_eq!(fs::read(a).unwrap(), b"old");
            if conflict { assert_eq!(fs::read(b).unwrap(), b"external"); }
            else { assert!(!b.exists()); }
        }
    }

    #[test]
    fn nonexistent_file_created_on_commit() {
        let tmp = TempDir::new("batch-create").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("fresh/new.bin");
        let ops = vec![TxOp { target: target.clone(), content: b"hello".to_vec(), expected_before_sha256: None }];
        let txn = begin_txn(&root, ops, "t2").unwrap();
        commit_txn(txn, None).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"hello");
    }

    #[test]
    fn readonly_target_commits_successfully() {
        let tmp = TempDir::new("batch-ro").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("ro.txt");
        fs::write(&target, b"old").unwrap();
        set_readonly(&target, true).unwrap();
        let ops = vec![TxOp { target: target.clone(), content: b"new".to_vec(), expected_before_sha256: None }];
        let txn = begin_txn(&root, ops, "t3").unwrap();
        commit_txn(txn, None).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
    }

    #[test]
    fn cas_mismatch_rejects_and_leaves_bytes_untouched() {
        let tmp = TempDir::new("batch-cas").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("x.txt");
        fs::write(&target, b"original").unwrap();
        let ops = vec![TxOp {
            target: target.clone(),
            content: b"changed".to_vec(),
            expected_before_sha256: Some("deadbeef".to_string()),
        }];
    let err = begin_txn(&root, ops, "t4").unwrap_err();
        assert_eq!(err.kind, TxnErrorKind::CasMismatch);
        assert_eq!(fs::read(&target).unwrap(), b"original");
        assert!(!root.join("t4").exists());
    }

    #[test]
    fn empty_ops_commit_idempotent() {
        let tmp = TempDir::new("batch-empty").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        let txn = begin_txn(&root, vec![], "t5").unwrap();
        commit_txn(txn, None).unwrap();
        let report = recover_txn_root(&root).unwrap();
        assert_eq!(report.rolled_back, 0);
    }

    #[test]
    fn two_megabyte_binary_roundtrip() {
        let tmp = TempDir::new("batch-bin").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("blob.bin");
        let mut original = Vec::with_capacity(2 * 1024 * 1024);
        for i in 0..2 * 1024 * 1024 {
            original.push((i % 251) as u8);
        }
        fs::write(&target, &original).unwrap();
        let before = hash(&target).unwrap();
        let ops = vec![TxOp { target: target.clone(), content: original.clone(), expected_before_sha256: None }];
        let txn = begin_txn(&root, ops, "t6").unwrap();
        commit_txn(txn, None).unwrap();
        assert_eq!(hash(&target).unwrap(), before);
        assert_eq!(fs::read(&target).unwrap().len(), 2 * 1024 * 1024);
    }

    #[test]
    fn committed_recovery_is_idempotent() {
        let tmp = TempDir::new("batch-idem").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("k.txt");
        fs::write(&target, b"v1").unwrap();
        let ops = vec![TxOp { target: target.clone(), content: b"v2".to_vec(), expected_before_sha256: None }];
        let txn = begin_txn(&root, ops, "t7").unwrap();
        commit_txn(txn, None).unwrap();
        let r1 = recover_txn_root(&root).unwrap();
        assert_eq!(r1.committed_cleaned, 1);
        let r2 = recover_txn_root(&root).unwrap();
        assert_eq!(r2.committed_cleaned, 0);
        assert_eq!(fs::read(&target).unwrap(), b"v2");
    }

    #[test]
    fn in_process_failure_rolls_back_all_prefixes() {
        for fail_at in [0usize, 1, 2, 4] {
            let tmp = TempDir::new("batch-rollback").unwrap();
            let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
            let mut targets = Vec::new();
            let mut before_hashes = Vec::new();
            for i in 0..5 {
                let p = root.join(format!("f{}.txt", i));
                fs::write(&p, format!("orig {}", i).into_bytes()).unwrap();
                before_hashes.push(hash(&p).unwrap());
                targets.push(p);
            }
            let ops: Vec<TxOp> = targets
                .iter()
                .map(|p| TxOp { target: p.clone(), content: b"rolled-new".to_vec(), expected_before_sha256: None })
                .collect();
            let txn = begin_txn(&root, ops, &format!("rb-{}", fail_at)).unwrap();
            let fault = FaultInjection { fail_before_op_index: Some(fail_at), simulate_hard_crash: false };
            let err = commit_txn(txn, Some(fault)).unwrap_err();
            assert!(err.message.contains("注入故障"));
            for (i, p) in targets.iter().enumerate() {
                assert_eq!(hash(p).unwrap(), before_hashes[i], "op {} 未回滚", i);
            }
            assert!(leftover_tmp_files(&root).is_empty());
        }
    }

    #[test]
    fn corrupt_manifest_is_quarantined_without_touching_target() {
        let tmp = TempDir::new("batch-corrupt").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("keep.txt");
        fs::write(&target, b"safe").unwrap();
        let txn_dir = root.join("broken");
        fs::create_dir_all(&txn_dir).unwrap();
        fs::write(txn_dir.join(MANIFEST_NAME), "{ not json").unwrap();
        let report = recover_txn_root(&root).unwrap();
        assert_eq!(report.corrupt_quarantined, 1);
        assert!(txn_dir.join("manifest.corrupt").exists());
        assert_eq!(fs::read(&target).unwrap(), b"safe");
    }

    #[test]
    fn rollback_after_prepared_crash_restores_originals() {
        // 模拟 prepared 阶段崩溃：只有备份与 prepared manifest，目标未改。
        let tmp = TempDir::new("batch-prepared").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("p.txt");
        fs::write(&target, b"persisted").unwrap();
        let before = hash(&target).unwrap();
        let ops = vec![TxOp { target: target.clone(), content: b"new".to_vec(), expected_before_sha256: None }];
        let txn = begin_txn(&root, ops, "p1").unwrap();
        // 不 commit：丢弃 ActiveTxn 模拟进程崩溃（tmp 文件残留）。
        drop(txn);
        let report = recover_txn_root(&root).unwrap();
        assert_eq!(report.rolled_back, 1);
        assert_eq!(hash(&target).unwrap(), before);
        let r2 = recover_txn_root(&root).unwrap();
        assert_eq!(r2.rolled_back, 0);
    }

    #[test]
    fn injected_sleeper_counts_on_retry_path() {
        let tmp = TempDir::new("batch-sleeper").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("s.txt");
        fs::write(&target, b"old").unwrap();
        let slept = std::sync::Arc::new(AtomicUsize::new(0));
        let slept_clone = slept.clone();
        let ops = vec![TxOp { target: target.clone(), content: b"new".to_vec(), expected_before_sha256: None }];
        let txn = begin_txn(&root, ops, "s1").unwrap();
        let txn = txn.with_sleeper(Rc::new(move |_| {
            slept_clone.fetch_add(1, Ordering::SeqCst);
        }));
        commit_txn(txn, None).unwrap();
        // 正常路径无重试，sleeper 不应被调用。
        assert_eq!(slept.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn committed_transaction_retains_manifest_until_gc() {
        let tmp = TempDir::new("batch-keep").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("m.txt");
 fs::write(&target, b"v1").unwrap();
        let ops = vec![TxOp { target: target.clone(), content: b"v2".to_vec(), expected_before_sha256: None }];
        let txn = begin_txn(&root, ops, "gc1").unwrap();
        commit_txn(txn, None).unwrap();
        // committed 后 manifest 仍在（GC 前）。
        let manifest = root.join("gc1").join(MANIFEST_NAME);
        assert!(manifest.exists());
        let report = recover_txn_root(&root).unwrap();
        assert_eq!(report.committed_cleaned, 1);
        assert!(!root.join("gc1").exists());
    }

    #[test]
    fn recover_missing_root_returns_empty() {
        let tmp = TempDir::new("batch-noroot").unwrap();
        let report = recover_txn_root(&tmp.path().join("does-not-exist")).unwrap();
        assert_eq!(report.rolled_back, 0);
        assert_eq!(report.committed_cleaned, 0);
        assert_eq!(report.corrupt_quarantined, 0);
    }

    #[test]
    fn missing_target_with_expected_sha_is_rejected() {
        let tmp = TempDir::new("batch-misscas").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        let target = root.join("absent.txt");
        let ops = vec![TxOp {
            target,
            content: b"x".to_vec(),
            expected_before_sha256: Some("deadbeef".to_string()),
        }];
        let err = begin_txn(&root, ops, "mc1").unwrap_err();
        assert_eq!(err.kind, TxnErrorKind::CasMismatch);
        assert!(!root.join("mc1").exists());
    }

    #[test]
    fn mixed_new_and_existing_rolls_back_cleanly() {
        let tmp = TempDir::new("batch-mixed").unwrap();
        let root = tmp.path().join("txn");
        fs::create_dir_all(&root).unwrap();
        let existing = root.join("exist.txt");
        let fresh = root.join("fresh.txt");
        fs::write(&existing, b"orig").unwrap();
        let before = hash(&existing).unwrap();
        let ops = vec![
            TxOp { target: existing.clone(), content: b"new-existing".to_vec(), expected_before_sha256: None },
            TxOp { target: fresh.clone(), content: b"new-fresh".to_vec(), expected_before_sha256: None },
        ];
        let txn = begin_txn(&root, ops, "mx1").unwrap();
        let fault = FaultInjection { fail_before_op_index: Some(1), simulate_hard_crash: false };
        let _ = commit_txn(txn, Some(fault));
        assert_eq!(hash(&existing).unwrap(), before);
        assert!(!fresh.exists());
        assert!(leftover_tmp_files(&root).is_empty());
    }
}
