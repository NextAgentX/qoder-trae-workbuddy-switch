//! COMP-06 跨盘 data move 搬迁事务内核 + `.portable` 便携模式纯函数解析。
//!
//! 核心不变量（从机制上根除半搬迁）：
//! - 阶段 1 只向 staging 临时目录复制，源目录任何字节、指针文件都不碰；
//! - 阶段 2 双向清单 + SHA-256 全量校验通过后，才推进 journal 阶段；
//! - 阶段 3 目标目录完整可见后，最后一步才原子切换指针文件；
//! - 指针切换前源目录绝不移动 / 删除；归档失败只给警告，不破坏指针与目标数据。

use super::txn::{reject_nesting, TxnError, TxnErrorKind};
use super::util::{
    atomic_write_bytes, copy_file_streaming, is_ancestor_or_equal, list_files, now_unix_ms,
    normalize_lexical, rename_atomic, resolve_existing_or_lexical, retry_with_backoff,
    sha256_file,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 搬迁配置。
#[derive(Debug, Clone)]
pub struct DataMoveConfig {
    pub source_dir: PathBuf,
    pub dest_dir: PathBuf,
    pub pointer_file: PathBuf,
    pub archive_source: bool,
    pub max_retries: u32,
    pub txn_id: String,
}

/// 搬迁故障注入。
#[derive(Debug, Clone)]
pub enum MoveFault {
    None,
    /// 累计拷贝达到 `max_bytes` 后返回磁盘满错误。
    SimulatedDiskFull { max_bytes: u64 },
    /// 复制第 k 个文件中途硬杀（exit 137）。
    CrashAtFile(usize),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MoveEntry {
    rel: String,
    source_sha: String,
    staging_sha: String,
    size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MoveJournal {
    version: u32,
    txn_id: String,
    state: String,
    source_dir: String,
    dest_dir: String,
    pointer_file: String,
    archive_source: bool,
    entries: Vec<MoveEntry>,
    created_unix_ms: i64,
}

/// 搬迁恢复 / 执行报告。
#[derive(Debug, Default, Serialize)]
pub struct DataMoveReport {
    pub rolled_back: usize,
    pub completed_after_crash: usize,
    pub pointer_repaired: bool,
    pub cleaned_staging: bool,
    pub source_archived: bool,
    pub archive_warning: Option<String>,
    pub details: Vec<String>,
}

const STAGING_PREFIX: &str = ".staging-";

fn staging_dir(dest_dir: &Path, txn_id: &str) -> PathBuf {
    dest_dir.join(format!("{}{}", STAGING_PREFIX, txn_id))
}

fn payload_dir(dest_dir: &Path, txn_id: &str) -> PathBuf {
    staging_dir(dest_dir, txn_id).join("payload")
}

/// 执行一次跨盘搬迁事务。
pub fn run_data_move(cfg: &DataMoveConfig, fault: MoveFault) -> Result<DataMoveReport, TxnError> {
    // 阶段 0：预检（自指 / 嵌套 / 指针 CAS）。
    precheck(cfg)?;

    let staging = staging_dir(&cfg.dest_dir, &cfg.txn_id);
    let payload = payload_dir(&cfg.dest_dir, &cfg.txn_id);
    fs::create_dir_all(&payload)?;

    let mut journal = MoveJournal {
        version: 1,
        txn_id: cfg.txn_id.clone(),
        state: "precheck".to_string(),
        source_dir: cfg.source_dir.to_string_lossy().into_owned(),
        dest_dir: cfg.dest_dir.to_string_lossy().into_owned(),
        pointer_file: cfg.pointer_file.to_string_lossy().into_owned(),
        archive_source: cfg.archive_source,
        entries: Vec::new(),
        created_unix_ms: now_unix_ms(),
    };
    persist_journal(&journal)?;

    // 阶段 1：staging 只读复制 + 逐文件双端哈希。
    journal.state = "staging_copy".to_string();
    persist_journal(&journal)?;

    let files = list_files(&cfg.source_dir)?;
    let disk_full_at = match &fault {
        MoveFault::SimulatedDiskFull { max_bytes } => Some(*max_bytes),
        _ => None,
    };
    let mut cumulative: u64 = 0;

    for (idx, (rel, src)) in files.iter().enumerate() {
        // 硬杀注入：第 k 个文件中途退出。
        if let MoveFault::CrashAtFile(k) = &fault {
            if *k == idx {
                std::process::exit(137);
            }
        }
        let staged = payload.join(rel);
        let size = copy_file_streaming(src, &staged)?;
        cumulative += size;
        if let Some(limit) = disk_full_at {
            if cumulative > limit {
                return Err(TxnError::new(
                    TxnErrorKind::StorageFull,
                    format!("模拟磁盘满：累计 {} 字节超过配额 {}", cumulative, limit),
                ));
            }
        }
        let source_sha = sha256_file(src)?;
        let staging_sha = sha256_file(&staged)?;
        journal.entries.push(MoveEntry {
            rel: rel.to_string_lossy().into_owned(),
            source_sha,
            staging_sha,
            size,
        });
        persist_journal(&journal)?;
    }

    // 阶段 2：双向清单 + 哈希全量校验。
    verify_staging(&journal, &payload)?;
    journal.state = "verified".to_string();
    persist_journal(&journal)?;

    // 阶段 3：目标目录完整就位，最后一步才切指针。
    promote_payload(&journal, &payload, cfg.max_retries)?;
    write_pointer(&cfg.pointer_file, &cfg.dest_dir)?;
    journal.state = "pointer_switched".to_string();
    persist_journal(&journal)?;

    // 阶段 4：归档或保留源目录。
    let mut report = DataMoveReport::default();
    if cfg.archive_source {
        match archive_source(&cfg.source_dir, cfg.max_retries) {
            Ok(archived) => report.source_archived = archived,
            Err(e) => {
                report.source_archived = false;
                report.archive_warning = Some(format!("源目录归档失败（指针与目标已安全）: {e}"));
            }
        }
    }

    // 清理 staging 目录。
    let _ = fs::remove_dir_all(&staging);
    Ok(report)
}

fn precheck(cfg: &DataMoveConfig) -> Result<(), TxnError> {
    if !cfg.source_dir.is_dir() {
        return Err(TxnError::new(
            TxnErrorKind::InvalidArg,
            format!("源目录不存在: {}", cfg.source_dir.display()),
        ));
    }
    reject_nesting(&cfg.source_dir, &cfg.dest_dir)?;
    // 指针 CAS：当前指针必须指向源目录。
    let current = read_pointer(&cfg.pointer_file)?;
    match current {
        Some(root) => {
            if !path_eq(&root, &cfg.source_dir) {
                return Err(TxnError::new(
                    TxnErrorKind::CasMismatch,
                    format!("指针当前指向 {}，与源目录不符，拒绝并发搬迁", root.display()),
                ));
            }
        }
        None => {
            return Err(TxnError::new(
                TxnErrorKind::InvalidArg,
                format!("指针文件缺失: {}", cfg.pointer_file.display()),
            ));
        }
    }
    Ok(())
}

fn verify_staging(journal: &MoveJournal, payload: &Path) -> Result<(), TxnError> {
    let staged = list_files(payload)?;
    let staged_set: std::collections::BTreeSet<String> =
        staged.iter().map(|(r, _)| r.to_string_lossy().into_owned()).collect();
    let source_set: std::collections::BTreeSet<String> =
        journal.entries.iter().map(|e| e.rel.clone()).collect();
    if staged_set != source_set {
        return Err(TxnError::new(
            TxnErrorKind::BadManifest,
            "staging 与源目录相对路径集合不一致",
        ));
    }
    for entry in &journal.entries {
        let staged = payload.join(&entry.rel);
        let sha = sha256_file(&staged)?;
        if sha != entry.staging_sha || sha != entry.source_sha {
            return Err(TxnError::new(
                TxnErrorKind::BadManifest,
                format!("staging 哈希不符: {}", entry.rel),
            ));
        }
    }
    Ok(())
}

/// 把已校验 staging 内容搬到正式目标位置；跨文件系统 EXDEV 时回退为复制 + 校验。
///
/// 注意：`dest_dir` 作为 staging 的父目录此时已经存在，因此逐文件迁入而不是
/// 把 payload 整体 rename 成 dest（否则目标目录已存在会 ENOTEMPTY）。
fn promote_payload(journal: &MoveJournal, payload: &Path, max_retries: u32) -> Result<(), TxnError> {
    let dest = PathBuf::from(&journal.dest_dir);
    if dest.exists() {
        let existing: Vec<_> = list_files(&dest)?
            .into_iter()
            .filter(|(rel, _)| {
                !rel.components()
                    .any(|c| c.as_os_str().to_string_lossy().starts_with(".staging-"))
            })
            .collect();
        if !existing.is_empty() {
            return Err(TxnError::new(
                TxnErrorKind::InvalidArg,
                format!("目标目录非空，拒绝覆盖: {}", dest.display()),
           ));
        }
    }
    fs::create_dir_all(&dest)?;
    let sleeper = |_d: Duration| {};
    let mut exdev = false;
    for entry in &journal.entries {
        let src = payload.join(&entry.rel);
        let dst = dest.join(&entry.rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        let result = retry_with_backoff(max_retries, Duration::from_millis(30), &sleeper, || {
            rename_atomic(&src, &dst)
        });
        if let Err(e) = result {
            if is_exdev(&e) {
                exdev = true;
                break;
            }
            return Err(TxnError::io(e, "promote staging 到目标目录"));
        }
    }
    if exdev {
        // 跨文件系统：复制 + 逐文件校验（覆盖可能已部分迁入的文件）。
        copy_dir_verified(payload, &dest, &journal.entries)?;
    }
    fs::remove_dir_all(payload).ok();
    Ok(())
}

#[cfg(unix)]
fn is_exdev(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(18)
}

#[cfg(windows)]
fn is_exdev(e: &std::io::Error) -> bool {
    // Windows 跨卷 rename 通常为 access denied / 路径跨卷；统一走复制回退。
    e.raw_os_error().is_some()
}

fn copy_dir_verified(
    from: &Path,
    to: &Path,
    entries: &[MoveEntry],
) -> Result<(), TxnError> {
    for entry in entries {
        let src = from.join(&entry.rel);
        let dst = to.join(&entry.rel);
        copy_file_streaming(&src, &dst)?;
        let sha = sha256_file(&dst)?;
        if sha != entry.source_sha {
            return Err(TxnError::new(
                TxnErrorKind::BadManifest,
                format!("跨卷复制校验失败: {}", entry.rel),
            ));
        }
    }
    Ok(())
}

fn archive_source(source: &Path, max_retries: u32) -> Result<bool, TxnError> {
    if !source.exists() {
        return Ok(false);
    }
    let archive = source.with_file_name(format!(
        "{}.moved-{}",
        source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        now_unix_ms()
    ));
    let sleeper = |_d: Duration| {};
    let result = retry_with_backoff(max_retries, Duration::from_millis(30), &sleeper, || {
        rename_atomic(source, &archive)
    });
    match result {
        Ok(()) => Ok(true),
        Err(e) => Err(TxnError::io(e, "归档源目录")),
    }
}

/// 启动恢复：根据 journal 与指针现场决定回滚 / 完成收尾。
pub fn recover_data_move(
    journal_dir: &Path,
    pointer_file: &Path,
) -> Result<DataMoveReport, TxnError> {
    let mut report = DataMoveReport::default();
    let journal_path = journal_dir.join("journal.json");
    if !journal_path.exists() {
        return Ok(report);
    }
    let text = fs::read_to_string(&journal_path)?;
    let journal: MoveJournal = serde_json::from_str(&text)
        .map_err(|e| TxnError::new(TxnErrorKind::BadManifest, e.to_string()))?;

    // 读取指针；损坏则从 journal 恢复到最近确认完好的指向。
    let current = match read_pointer(pointer_file)? {
        Some(root) => Some(root),
        None => {
            write_pointer(pointer_file, Path::new(&journal.source_dir))?;
            report.pointer_repaired = true;
            Some(PathBuf::from(&journal.source_dir))
        }
    };

    match journal.state.as_str() {
        "precheck" | "staging_copy" | "verified" => {
            // 指针尚未切换：源目录一个字节没动，清理 staging 半成品。
            if let Some(root) = &current {
                if !path_eq(root, Path::new(&journal.source_dir)) {
                    report.details.push(format!(
                        "指针指向 {} 而非源目录 {}，按未切换保守处理",
                        root.display(),
                        journal.source_dir
                    ));
                }
            }
            let _ = fs::remove_dir_all(journal_dir);
            report.cleaned_staging = true;
            report.rolled_back = 1;
        }
        "pointer_switched" => {
            // 指针已切换：校验目标目录完整，再完成归档收尾（幂等）。
            let dest = PathBuf::from(&journal.dest_dir);
            let staged: Vec<_> = list_files(&dest)?
                .into_iter()
                .filter(|(rel, _)| {
                    !rel.components()
                        .any(|c| c.as_os_str().to_string_lossy().starts_with(".staging-"))
                })
                .collect();
            let staged_set: std::collections::BTreeSet<String> =
                staged.iter().map(|(r, _)| r.to_string_lossy().into_owned()).collect();
            let source_set: std::collections::BTreeSet<String> =
                journal.entries.iter().map(|e| e.rel.clone()).collect();
            if staged_set != source_set {
                return Err(TxnError::new(
                    TxnErrorKind::BadManifest,
                    "指针已切换但目标目录清单不完整",
                ));
            }
            for entry in &journal.entries {
                let sha = sha256_file(&dest.join(&entry.rel))?;
                if sha != entry.source_sha {
                    return Err(TxnError::new(
                        TxnErrorKind::BadManifest,
                        format!("目标文件哈希不符: {}", entry.rel),
                    ));
                }
            }
            if journal.archive_source && Path::new(&journal.source_dir).exists() {
                match archive_source(Path::new(&journal.source_dir), 5) {
                    Ok(archived) => report.source_archived = archived,
                    Err(e) => {
                        report.archive_warning = Some(format!("归档收尾失败: {e}"));
                    }
                }
            }
            let _ = fs::remove_dir_all(journal_dir);
            report.completed_after_crash = 1;
        }
        other => {
            return Err(TxnError::new(
                TxnErrorKind::BadManifest,
                format!("未知搬迁 journal 状态: {other}"),
            ))
        }
    }
    Ok(report)
}

// ---- 指针文件（JSON `{"root": "<path>"}`，原子写）----

#[allow(dead_code)]
pub(crate) fn read_pointer_for_test(path: &Path) -> Result<Option<PathBuf>, TxnError> {
    read_pointer(path)
}

fn read_pointer(path: &Path) -> Result<Option<PathBuf>, TxnError> {
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(v) => Ok(v.get("root").and_then(|r| r.as_str()).map(PathBuf::from)),
            // 损坏 JSON：返回 None，由恢复流程判定为需要修复。
            Err(_) => Ok(None),
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(TxnError::io(e, "读取指针文件")),
    }
}

pub(crate) fn write_pointer(path: &Path, root: &Path) -> Result<(), TxnError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let v = serde_json::json!({ "root": root.to_string_lossy() });
    let bytes = serde_json::to_vec_pretty(&v)?;
    atomic_write_bytes(path, &bytes)?;
    Ok(())
}

fn persist_journal(journal: &MoveJournal) -> Result<(), TxnError> {
    let dir = PathBuf::from(&journal.dest_dir).join(format!("{}{}", STAGING_PREFIX, journal.txn_id));
    fs::create_dir_all(&dir)?;
    let bytes = serde_json::to_vec_pretty(journal)?;
    atomic_write_bytes(&dir.join("journal.json"), &bytes)?;
    Ok(())
}

fn path_eq(a: &Path, b: &Path) -> bool {
    let a = resolve_existing_or_lexical(a);
    let b = resolve_existing_or_lexical(b);
    a == b || normalize_lexical(&a) == normalize_lexical(&b)
}

/// `.portable` 便携模式解析结果。
#[derive(Debug, Clone, Serialize)]
pub struct DataRootResolution {
    pub path: PathBuf,
    pub mode: String,
    pub marker_found: bool,
}

/// 纯函数解析数据根目录（不读系统 HOME、不访问真实 exe 旁目录，路径全部由参数传入）。
///
/// 优先级：显式 env 数据目录 > `.portable` 标记（exe 旁 `data/`）> 默认 exe 旁 `data/`。
///
/// 上游对照：CC Switch 固定 SHA `c4c6674d` 中便携标记为 exe 旁 `portable.ini`
/// （`src-tauri/src/app_update.rs:59` `is_portable()`），**只判断文件存在、内容被忽略**；
/// 上游并未用标记内容改写数据目录路径。本实现沿用「内容忽略、固定 `data/` 目录」语义。
pub fn resolve_data_root(
    exe_dir: &Path,
    env_data_dir: Option<&str>,
    marker: &str,
) -> DataRootResolution {
    if let Some(dir) = env_data_dir.map(str::trim).filter(|s| !s.is_empty()) {
        return DataRootResolution {
            path: PathBuf::from(dir),
            mode: "env".to_string(),
            marker_found: exe_dir.join(marker).is_file(),
        };
    }
    let marker_path = exe_dir.join(marker);
    if marker_path.is_file() {
        return DataRootResolution {
            path: exe_dir.join("data"),
            mode: "portable_marker".to_string(),
            marker_found: true,
        };
    }
    let data_dir = exe_dir.join("data");
    if data_dir.is_dir() {
        DataRootResolution {
            path: data_dir,
            mode: "portable_data_dir".to_string(),
            marker_found: false,
        }
    } else {
        DataRootResolution { path: data_dir, mode: "default".to_string(), marker_found: false }
    }
}

/// 跨层预览：只做路径解析与嵌套 / 自指 / 可写性预检，不执行任何复制和改名。
pub fn data_move_precheck_preview(source: String, dest: String) -> serde_json::Value {
    let source_p = PathBuf::from(&source);
    let dest_p = PathBuf::from(&dest);
    let mut problems: Vec<String> = Vec::new();
    if !source_p.is_dir() {
        problems.push(format!("源目录不存在: {}", source));
    }
    if is_ancestor_or_equal(&source_p, &dest_p) || is_ancestor_or_equal(&dest_p, &source_p) {
        problems.push("source 与 dest 相同或相互嵌套".to_string());
    }
    let writable = source_p.is_dir() && dest_p.parent().map(|p| p.is_dir()).unwrap_or(false);
    serde_json::json!({
        "ok": problems.is_empty(),
        "source": source,
        "dest": dest,
        "sourceCanonical": resolve_existing_or_lexical(&source_p).to_string_lossy(),
        "destCanonical": resolve_existing_or_lexical(&dest_p).to_string_lossy(),
        "writable": writable,
        "problems": problems,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::util::{TempDir, sha256_hex};

    fn write_source_tree(root: &Path) -> Vec<(PathBuf, String)> {
        let files = vec![
            (root.join("config.json"), b"{\"k\": 1}".to_vec()),
            (root.join("sub/a.txt"), b"alpha".to_vec()),
            (root.join("sub/deep/b.bin"), vec![0u8, 1, 2, 3, 255]),
        ];
        for (p, c) in &files {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, c).unwrap();
        }
        files.iter().map(|(p, c)| (p.clone(), sha256_hex(c))).collect()
    }

    fn pointer_root(p: &Path) -> PathBuf {
        read_pointer(p).unwrap().unwrap()
    }

    #[test]
    fn successful_move_pointer_and_hashes_match() {
        let tmp = TempDir::new("move-ok").unwrap();
        let source = tmp.path().join("src");
        let dest = tmp.path().join("dest");
        let pointer = tmp.path().join("data-root.json");
        let expected = write_source_tree(&source);
        write_pointer(&pointer, &source).unwrap();
        let cfg = DataMoveConfig {
            source_dir: source.clone(),
            dest_dir: dest.clone(),
            pointer_file: pointer.clone(),
            archive_source: false,
            max_retries: 3,
            txn_id: "mv1".to_string(),
        };
        let report = run_data_move(&cfg, MoveFault::None).unwrap();
        assert_eq!(report.completed_after_crash, 0);
        assert!(report.source_archived == false);
        assert_eq!(pointer_root(&pointer), dest);
        for (rel, _) in &expected {
            let rel = rel.strip_prefix(&source).unwrap();
            let sha = sha256_file(&dest.join(rel)).unwrap();
            assert!(expected.iter().any(|(_, h)| h == &sha));
        }
        // 源目录保留
        assert!(source.exists());
    }

    #[test]
    fn archive_source_true_renames_source_intact() {
        let tmp = TempDir::new("move-archive").unwrap();
        let source = tmp.path().join("src");
        let dest = tmp.path().join("dest");
        let pointer = tmp.path().join("data-root.json");
        write_source_tree(&source);
        write_pointer(&pointer, &source).unwrap();
        let cfg = DataMoveConfig {
            source_dir: source.clone(),
            dest_dir: dest.clone(),
            pointer_file: pointer.clone(),
            archive_source: true,
            max_retries: 3,
            txn_id: "mv2".to_string(),
        };
        let report = run_data_move(&cfg, MoveFault::None).unwrap();
        assert!(report.source_archived);
        assert!(!source.exists());
    }

    #[test]
    fn disk_full_mid_copy_leaves_pointer_and_source_intact() {
        let tmp = TempDir::new("move-full").unwrap();
        let source = tmp.path().join("src");
        let dest = tmp.path().join("dest");
        let pointer = tmp.path().join("data-root.json");
        let before = write_source_tree(&source);
        write_pointer(&pointer, &source).unwrap();
        let cfg = DataMoveConfig {
            source_dir: source.clone(),
            dest_dir: dest.clone(),
            pointer_file: pointer.clone(),
            archive_source: false,
            max_retries: 3,
            txn_id: "mv3".to_string(),
        };
        let err = run_data_move(&cfg, MoveFault::SimulatedDiskFull { max_bytes: 10 }).unwrap_err();
        assert_eq!(err.kind, TxnErrorKind::StorageFull);
        // 指针未变，源目录字节未变。
        assert_eq!(pointer_root(&pointer), source);
        for (p, h) in &before {
            assert_eq!(sha256_file(p).unwrap(), *h);
        }
        // 恢复清理 staging 半成品。
        let journal_dir = staging_dir(&dest, "mv3");
        let report = recover_data_move(&journal_dir, &pointer).unwrap();
        assert_eq!(report.rolled_back, 1);
        assert!(!journal_dir.exists());
        assert_eq!(sha256_file(&source.join("config.json")).unwrap(), before[0].1);
    }

    #[test]
    fn self_move_rejected() {
        let tmp = TempDir::new("move-self").unwrap();
        let source = tmp.path().join("src");
        fs::create_dir_all(&source).unwrap();
        let pointer = tmp.path().join("p.json");
        write_pointer(&pointer, &source).unwrap();
        let cfg = DataMoveConfig {
            source_dir: source.clone(),
            dest_dir: source.clone(),
            pointer_file: pointer,
            archive_source: false,
            max_retries: 3,
            txn_id: "mv4".to_string(),
        };
    let err = run_data_move(&cfg, MoveFault::None).unwrap_err();
        assert_eq!(err.kind, TxnErrorKind::InvalidArg);
    }

    #[test]
    fn nested_dest_inside_source_rejected() {
        let tmp = TempDir::new("move-nest1").unwrap();
        let source = tmp.path().join("src");
        let dest = source.join("sub");
        fs::create_dir_all(&dest).unwrap();
        let pointer = tmp.path().join("p.json");
        write_pointer(&pointer, &source).unwrap();
        let cfg = DataMoveConfig {
            source_dir: source.clone(),
            dest_dir: dest,
            pointer_file: pointer,
            archive_source: false,
            max_retries: 3,
            txn_id: "mv5".to_string(),
        };
        let err = run_data_move(&cfg, MoveFault::None).unwrap_err();
        assert_eq!(err.kind, TxnErrorKind::InvalidArg);
    }

    #[test]
    fn nested_source_inside_dest_rejected() {
        let tmp = TempDir::new("move-nest2").unwrap();
        let dest = tmp.path().join("dest");
        let source = dest.join("inner");
        fs::create_dir_all(&source).unwrap();
        let pointer = tmp.path().join("p.json");
        write_pointer(&pointer, &source).unwrap();
        let cfg = DataMoveConfig {
            source_dir: source.clone(),
            dest_dir: dest.clone(),
            pointer_file: pointer,
            archive_source: false,
            max_retries: 3,
            txn_id: "mv6".to_string(),
        };
        let err = run_data_move(&cfg, MoveFault::None).unwrap_err();
        assert_eq!(err.kind, TxnErrorKind::InvalidArg);
    }

    #[test]
    fn pointer_cas_mismatch_rejected() {
        let tmp = TempDir::new("move-cas").unwrap();
        let source = tmp.path().join("src");
        let other = tmp.path().join("other");
        let dest = tmp.path().join("dest");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&other).unwrap();
        let pointer = tmp.path().join("p.json");
        write_pointer(&pointer, &other).unwrap();
        let cfg = DataMoveConfig {
            source_dir: source.clone(),
            dest_dir: dest,
            pointer_file: pointer,
            archive_source: false,
            max_retries: 3,
            txn_id: "mv7".to_string(),
        };
        let err = run_data_move(&cfg, MoveFault::None).unwrap_err();
        assert_eq!(err.kind, TxnErrorKind::CasMismatch);
    }

    #[test]
    fn recover_after_switched_crash_completes_idempotent() {
        let tmp = TempDir::new("move-recover").unwrap();
        let source = tmp.path().join("src");
        let dest = tmp.path().join("dest");
        let pointer = tmp.path().join("p.json");
        write_source_tree(&source);
        write_pointer(&pointer, &source).unwrap();
        let cfg = DataMoveConfig {
            source_dir: source.clone(),
            dest_dir: dest.clone(),
            pointer_file: pointer.clone(),
            archive_source: false,
            max_retries: 3,
            txn_id: "mv8".to_string(),
        };
        run_data_move(&cfg, MoveFault::None).unwrap();
        let journal_dir = staging_dir(&dest, "mv8");
        // 模拟崩溃后 journal 已被清理；重建一个 pointer_switched journal 走恢复路径。
        fs::create_dir_all(&journal_dir).unwrap();
        let entries = list_files(&dest)
            .unwrap()
            .iter()
            .map(|(rel, p)| MoveEntry {
                rel: rel.to_string_lossy().into_owned(),
                source_sha: sha256_file(p).unwrap(),
                staging_sha: sha256_file(p).unwrap(),
                size: p.metadata().unwrap().len(),
            })
            .collect();
        let journal = MoveJournal {
            version: 1,
            txn_id: "mv8".to_string(),
            state: "pointer_switched".to_string(),
            source_dir: source.to_string_lossy().into_owned(),
            dest_dir: dest.to_string_lossy().into_owned(),
            pointer_file: pointer.to_string_lossy().into_owned(),
            archive_source: false,
            entries,
            created_unix_ms: now_unix_ms(),
        };
        atomic_write_bytes(&journal_dir.join("journal.json"), &serde_json::to_vec_pretty(&journal).unwrap()).unwrap();
        let report = recover_data_move(&journal_dir, &pointer).unwrap();
        assert_eq!(report.completed_after_crash, 1);
        assert!(!journal_dir.exists());
        let r2 = recover_data_move(&journal_dir, &pointer).unwrap();
        assert_eq!(r2.completed_after_crash, 0);
    }

    #[test]
    fn corrupt_pointer_repaired_to_source() {
        let tmp = TempDir::new("move-ptrfix").unwrap();
        let source = tmp.path().join("src");
        let dest = tmp.path().join("dest");
        let pointer = tmp.path().join("p.json");
        write_source_tree(&source);
        fs::write(&pointer, "{ broken").unwrap();
        let journal_dir = dest.join(".staging-mv9");
        fs::create_dir_all(&journal_dir).unwrap();
        let journal = MoveJournal {
            version: 1,
            txn_id: "mv9".to_string(),
            state: "verified".to_string(),
            source_dir: source.to_string_lossy().into_owned(),
            dest_dir: dest.to_string_lossy().into_owned(),
            pointer_file: pointer.to_string_lossy().into_owned(),
            archive_source: false,
            entries: vec![],
            created_unix_ms: now_unix_ms(),
        };
        atomic_write_bytes(&journal_dir.join("journal.json"), &serde_json::to_vec_pretty(&journal).unwrap()).unwrap();
        let report = recover_data_move(&journal_dir, &pointer).unwrap();
        assert!(report.pointer_repaired);
        assert_eq!(pointer_root(&pointer), source);
    }

    #[test]
    fn precheck_preview_has_no_side_effects() {
        let tmp = TempDir::new("move-preview").unwrap();
        let source = tmp.path().join("src");
        fs::create_dir_all(&source).unwrap();
        let v = data_move_precheck_preview(source.to_string_lossy().into_owned(), tmp.path().join("dest").to_string_lossy().into_owned());
        assert!(v["ok"].as_bool().unwrap());
        assert!(!tmp.path().join("dest").exists());
        let bad = data_move_precheck_preview(source.to_string_lossy().into_owned(), source.join("inner").to_string_lossy().into_owned());
        assert!(!bad["ok"].as_bool().unwrap());
    }

    #[test]
    #[cfg(unix)]
    fn symlink_target_resolved_and_escape_rejected() {
        let tmp = TempDir::new("move-symlink").unwrap();
        let real = tmp.path().join("real");
        let link = tmp.path().join("link");
        fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        // link 与 real 解析后同点，视为嵌套/自指。
        let err = reject_nesting(&link, &real);
        assert!(err.is_err());
    }

    // ---- `.portable` 解析 ----

    #[test]
    fn portable_marker_resolves_to_data_dir() {
        let tmp = TempDir::new("port-marker").unwrap();
        fs::write(tmp.path().join(".portable"), "").unwrap();
        let r = resolve_data_root(tmp.path(), None, ".portable");
        assert_eq!(r.mode, "portable_marker");
        assert!(r.marker_found);
        assert_eq!(r.path, tmp.path().join("data"));
    }

    #[test]
    fn env_overrides_portable_marker() {
        let tmp = TempDir::new("port-env").unwrap();
        fs::write(tmp.path().join(".portable"), "").unwrap();
        let r = resolve_data_root(tmp.path(), Some("/custom/env/data"), ".portable");
        assert_eq!(r.mode, "env");
        assert_eq!(r.path, PathBuf::from("/custom/env/data"));
    }

    #[test]
    fn env_whitespace_falls_through_to_marker() {
        let tmp = TempDir::new("port-ws").unwrap();
        fs::write(tmp.path().join(".portable"), "  ").unwrap();
        let r = resolve_data_root(tmp.path(), Some("   "), ".portable");
        assert_eq!(r.mode, "portable_marker");
    }

    #[test]
    fn marker_content_is_ignored_like_upstream() {
        let tmp = TempDir::new("port-content").unwrap();
        // 上游 portable.ini 内容被忽略；这里写入自定义路径文本，仍固定解析 data/。
        fs::write(tmp.path().join(".portable"), "/should/be/ignored").unwrap();
        let r = resolve_data_root(tmp.path(), None, ".portable");
        assert_eq!(r.path, tmp.path().join("data"));
    }

    #[test]
    fn no_marker_defaults_to_data_dir() {
        let tmp = TempDir::new("port-default").unwrap();
        let r = resolve_data_root(tmp.path(), None, ".portable");
        assert_eq!(r.mode, "default");
        assert_eq!(r.path, tmp.path().join("data"));
    }

    #[test]
    fn existing_data_dir_without_marker_is_portable_data_dir() {
        let tmp = TempDir::new("port-datadir").unwrap();
        fs::create_dir_all(tmp.path().join("data")).unwrap();
        let r = resolve_data_root(tmp.path(), None, ".portable");
        assert_eq!(r.mode, "portable_data_dir");
    }

    #[test]
    fn pointer_missing_is_rejected() {
        let tmp = TempDir::new("move-noptr").unwrap();
        let source = tmp.path().join("src");
 fs::create_dir_all(&source).unwrap();
        let cfg = DataMoveConfig {
            source_dir: source,
            dest_dir: tmp.path().join("dest"),
            pointer_file: tmp.path().join("missing.json"),
            archive_source: false,
            max_retries: 3,
            txn_id: "mv10".to_string(),
        };
        let err = run_data_move(&cfg, MoveFault::None).unwrap_err();
        assert_eq!(err.kind, TxnErrorKind::InvalidArg);
    }

    #[test]
    fn precheck_stage_crash_cleans_staging_and_keeps_source() {
        let tmp = TempDir::new("move-precheck").unwrap();
        let source = tmp.path().join("src");
        let dest = tmp.path().join("dest");
        let pointer = tmp.path().join("p.json");
        let expected = write_source_tree(&source);
        write_pointer(&pointer, &source).unwrap();
        let journal_dir = staging_dir(&dest, "mv11");
        fs::create_dir_all(journal_dir.join("payload")).unwrap();
        fs::write(journal_dir.join("payload/a.txt"), b"partial").unwrap();
        let journal = MoveJournal {
            version: 1,
            txn_id: "mv11".to_string(),
            state: "precheck".to_string(),
            source_dir: source.to_string_lossy().into_owned(),
            dest_dir: dest.to_string_lossy().into_owned(),
            pointer_file: pointer.to_string_lossy().into_owned(),
            archive_source: false,
            entries: vec![],
            created_unix_ms: now_unix_ms(),
        };
        atomic_write_bytes(&journal_dir.join("journal.json"), &serde_json::to_vec_pretty(&journal).unwrap()).unwrap();
        let report = recover_data_move(&journal_dir, &pointer).unwrap();
        assert_eq!(report.rolled_back, 1);
        assert!(!journal_dir.exists());
        for (p, h) in &expected {
            assert_eq!(sha256_file(p).unwrap(), *h);
        }
    }

    #[test]
    fn env_mode_reports_marker_found_when_present() {
        let tmp = TempDir::new("port-envflag").unwrap();
        fs::write(tmp.path().join(".portable"), "").unwrap();
        let r = resolve_data_root(tmp.path(), Some("/env/data"), ".portable");
        assert_eq!(r.mode, "env");
        assert!(r.marker_found);
    }

    #[test]
    fn recover_after_disk_full_is_idempotent() {
        let tmp = TempDir::new("move-full-idem").unwrap();
        let source = tmp.path().join("src");
        let dest = tmp.path().join("dest");
        let pointer = tmp.path().join("p.json");
        let expected = write_source_tree(&source);
        write_pointer(&pointer, &source).unwrap();
        let cfg = DataMoveConfig {
            source_dir: source.clone(),
            dest_dir: dest.clone(),
            pointer_file: pointer.clone(),
            archive_source: false,
            max_retries: 3,
            txn_id: "mv12".to_string(),
        };
        let _ = run_data_move(&cfg, MoveFault::SimulatedDiskFull { max_bytes: 10 });
        let journal_dir = staging_dir(&dest, "mv12");
        let r1 = recover_data_move(&journal_dir, &pointer).unwrap();
        assert_eq!(r1.rolled_back, 1);
        let r2 = recover_data_move(&journal_dir, &pointer).unwrap();
        assert_eq!(r2.rolled_back, 0);
        for (p, h) in &expected {
            assert_eq!(sha256_file(p).unwrap(), *h);
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_junction_is_detected_as_reparse_point() {
        use std::os::windows::fs::MetadataExt;
        let tmp = TempDir::new("junction").unwrap();
        let target = tmp.path().join("target");
        fs::create_dir_all(&target).unwrap();
        let link = tmp.path().join("link");
        let out = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .output()
            .unwrap();
        assert!(out.status.success(), "mklink /J failed: {}", String::from_utf8_lossy(&out.stderr));
        let meta = fs::symlink_metadata(&link).unwrap();
        assert!(meta.file_attributes() & 0x400 != 0, "未识别为 reparse point");
    }
}
