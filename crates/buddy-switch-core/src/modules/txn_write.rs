//! 跨文件事务写（P4 A3）：多文件「全有或全无」提交 + 崩溃前滚。
//!
//! ## 为什么需要
//!
//! 多文件客户端（如 gemini 的 `.env` + `settings.json`、dsh 的多 profile + refs + `.env`）
//! 目前逐文件写：第 2 个文件失败时第 1 个已落盘，进程崩溃时更可能停在「一半新一半旧」。
//! 本模块把「暂存 → 意图 → 逐文件 rename → 回读校验」做成一个事务：
//!
//! 1. **预检**：读取每个目标的当前字节与 SHA-256（缺失记 `null`）；
//! 2. **意图**：把 `{version, opId, files:[{path,tmp,beforeHash,afterHash}]}` 以 fsync 写进
//!    `state_root/pending/<opId>/intent.json`，并把原字节备份为 `before-<n>`；
//! 3. **暂存**：期望内容写到目标同目录外的 `tmp-<n>`（fsync）；
//! 4. **提交**：rename 前再比一次当前 hash（外部改动 ⇒ 最多重试 3 次，仍不符则放弃）；
//! 5. **失败回滚**：任一文件失败，已提交文件按 `before-<n>` 写回（原本不存在则删除）；
//! 6. **恢复**：`recover` 扫 pending 目录 —— 目标 hash 已等于 `afterHash` 视为完成；
//!    否则用 `tmp-<n>` 前滚；前滚不可行则整体回滚到 `before-<n>`。
//!
//! ## 边界
//!
//! - 只保证**单进程**顺序一致；跨进程并发写由 hash 复核兜底（冲突即放弃，不覆盖别人的改动）。
//! - 临时文件放在状态目录（不是目标同目录），因此 rename 可能跨卷；跨卷失败会回滚并报错，
//!   不会留下半提交。需要同卷原子性的场景由调用方把 `state_root` 放到目标同卷。
//! - 墓碑键（删除键先写空值、TTL 后真删）属于 provider 切换的语义层，不在本模块。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::modules::config::{atomic_write_bytes_with_fsync, atomic_write_with_fsync};

/// 一个待提交文件：目标路径 + 期望的完整字节。
pub struct TxnFile {
    pub path: PathBuf,
    pub content: Vec<u8>,
}

/// 提交回执。
#[derive(Debug, Clone)]
pub struct TxnReceipt {
    pub op_id: String,
    pub files: usize,
}

/// 恢复结果（`recover` 每个 pending 目录一条）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryOutcome {
    /// 崩溃前已全部提交，仅清理意图目录。
    AlreadyComplete { op_id: String },
    /// 用暂存文件前滚成功。
    RolledForward { op_id: String, files: usize },
    /// 前滚不可行，已回滚到提交前字节。
    RolledBack { op_id: String, files: usize },
}

impl RecoveryOutcome {
    pub fn as_json(&self) -> Value {
        match self {
            RecoveryOutcome::AlreadyComplete { op_id } => {
                json!({ "opId": op_id, "outcome": "already-complete" })
            }
            RecoveryOutcome::RolledForward { op_id, files } => {
                json!({ "opId": op_id, "outcome": "rolled-forward", "files": files })
            }
            RecoveryOutcome::RolledBack { op_id, files } => {
                json!({ "opId": op_id, "outcome": "rolled-back", "files": files })
            }
        }
    }
}

const MAX_HASH_RETRIES: usize = 3;

/// 提交一组文件（全有或全无）。`state_root` 是本事务的私有状态目录。
pub fn commit(files: &[TxnFile], state_root: &Path) -> Result<TxnReceipt, String> {
    commit_with_hook(files, state_root, &mut |_| {})
}

/// 带测试钩子的提交：`before_commit(index)` 在暂存完成后、逐文件提交前调用一次。
fn commit_with_hook(
    files: &[TxnFile],
    state_root: &Path,
    before_commit: &mut dyn FnMut(usize),
) -> Result<TxnReceipt, String> {
    if files.is_empty() {
        return Ok(TxnReceipt {
            op_id: String::new(),
            files: 0,
        });
    }

    let op_id = uuid::Uuid::new_v4().simple().to_string();
    let dir = state_root.join("pending").join(&op_id);
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("创建事务目录失败（{}）：{error}", dir.display()))?;
    // 与 `config::atomic_write_bytes_with_fsync` 同口径：目标是符号链接时写穿到最终文件，
    // 不要把链接本身替换成普通文件（dotfiles 管理的配置很常见）。
    let targets: Vec<PathBuf> = files
        .iter()
        .map(|file| super::config::resolve_symlink_target(&file.path))
        .collect();

    // 1. 预检：当前 hash + 原字节备份。
    // 任何早退错误都必须清理事务目录：没有 intent.json 的残留目录 recover 不会处理，
    // 不清理就会在 pending/ 下永久堆积孤儿目录。
    let mut before_hashes: Vec<Option<String>> = Vec::with_capacity(files.len());
    for (index, file) in files.iter().enumerate() {
        let current = match std::fs::read(&targets[index]) {
            Ok(bytes) => {
                let path = dir.join(format!("before-{index}"));
                if let Err(error) = atomic_write_bytes_with_fsync(&path, &bytes, true) {
                    cleanup(&dir);
                    return Err(format!("写事务备份失败（{}）：{error}", path.display()));
                }
                Some(hash_bytes(&bytes))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                cleanup(&dir);
                return Err(format!("读取目标失败（{}）：{error}", file.path.display()));
            }
        };
        before_hashes.push(current);
    }

    // 2. 意图 + 暂存（都 fsync 后再进入提交阶段）。
    let mut entries = Vec::with_capacity(files.len());
    for (index, file) in files.iter().enumerate() {
        let tmp = dir.join(format!("tmp-{index}"));
        if let Err(error) = atomic_write_bytes_with_fsync(&tmp, &file.content, true) {
            cleanup(&dir);
            return Err(format!("写事务暂存失败（{}）：{error}", tmp.display()));
        }
        entries.push(json!({
            "path": targets[index].to_string_lossy(),
            "tmp": tmp.to_string_lossy(),
            "beforeHash": before_hashes[index],
            "afterHash": hash_bytes(&file.content),
        }));
    }
    let intent = json!({
        "version": 1,
        "opId": op_id,
        "files": entries,
    });
    let intent_path = dir.join("intent.json");
    if let Err(error) = atomic_write_with_fsync(&intent_path, &intent.to_string(), true) {
        cleanup(&dir);
        return Err(format!("写事务意图失败（{}）：{error}", intent_path.display()));
    }

    // 3. 逐文件提交；失败则回滚已提交文件。
    let mut committed: Vec<usize> = Vec::new();
    for (index, _file) in files.iter().enumerate() {
        before_commit(index);
        let tmp = dir.join(format!("tmp-{index}"));
        let before = before_hashes[index].as_deref();
        match commit_one(&targets[index], &tmp, before) {
            Ok(()) => committed.push(index),
            Err(reason) => {
                rollback_committed(&dir, &targets, &committed);
                cleanup(&dir);
                return Err(reason);
            }
        }
    }

    // 4. 成功：清理意图目录（before / tmp 一并删除，备份由调用方的备份目录保留）。
    cleanup(&dir);
    Ok(TxnReceipt {
        op_id,
        files: files.len(),
    })
}

/// rename 前复核当前 hash；最多重试 [`MAX_HASH_RETRIES`] 次。
fn commit_one(path: &Path, tmp: &Path, before_hash: Option<&str>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建目标目录失败（{}）：{error}", parent.display()))?;
    }
    let mut last: Option<String> = None;
    for attempt in 1..=MAX_HASH_RETRIES {
        let current = hash_file(path)?;
        if current.as_deref() == before_hash {
            crate::modules::config::rename_with_retry(tmp, path).map_err(|error| {
                format!(
                    "事务提交 rename 失败（{} → {}）：{error}",
                    tmp.display(),
                    path.display()
                )
            })?;
            return Ok(());
        }
        last = current;
        if attempt < MAX_HASH_RETRIES {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    Err(format!(
        "事务放弃：{} 在提交前被外部修改（当前 hash={:?}，期望 before={:?}），未覆盖",
        path.display(),
        last,
        before_hash
    ))
}

/// 已提交文件按备份写回（原本不存在则删除）。
fn rollback_committed(dir: &Path, paths: &[PathBuf], committed: &[usize]) {
    for index in committed.iter().rev() {
        restore_before(dir, &paths[*index], *index);
    }
}

fn restore_before(dir: &Path, path: &Path, index: usize) {
    let before = dir.join(format!("before-{index}"));
    if before.exists() {
        if let Ok(bytes) = std::fs::read(&before) {
            let _ = atomic_write_bytes_with_fsync(path, &bytes, false);
        }
    } else {
        let _ = std::fs::remove_file(path);
    }
}

/// 扫描并恢复 `state_root/pending` 下的全部事务（启动时 / 每次操作前调用）。
pub fn recover(state_root: &Path) -> Vec<RecoveryOutcome> {
    let pending = state_root.join("pending");
    let Ok(read_dir) = std::fs::read_dir(&pending) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = read_dir.flatten().map(|entry| entry.path()).collect();
    dirs.sort();
    dirs.into_iter().filter_map(|dir| recover_one(&dir)).collect()
}

fn recover_one(dir: &Path) -> Option<RecoveryOutcome> {
    if !dir.is_dir() {
        return None;
    }
    let intent_text = std::fs::read_to_string(dir.join("intent.json")).ok()?;
    let intent: Value = serde_json::from_str(&intent_text).ok()?;
    let op_id = intent
        .get("opId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let files = intent.get("files").and_then(Value::as_array)?;
    if files.is_empty() {
        cleanup(dir);
        return Some(RecoveryOutcome::AlreadyComplete { op_id });
    }

    let mut all_after = true;
    for entry in files {
        let Some(path) = entry.get("path").and_then(Value::as_str) else {
            continue;
        };
        let after = entry.get("afterHash").and_then(Value::as_str);
        if hash_file(Path::new(path)).ok().flatten().as_deref() != after {
            all_after = false;
            break;
        }
    }
    if all_after {
        cleanup(dir);
        return Some(RecoveryOutcome::AlreadyComplete { op_id });
    }

    // 前滚：所有未达 after 的文件都要有可用的暂存文件。
    let mut forwardable = true;
    for entry in files {
        let Some(path) = entry.get("path").and_then(Value::as_str) else {
            forwardable = false;
            break;
        };
        let Some(tmp) = entry.get("tmp").and_then(Value::as_str) else {
            forwardable = false;
            break;
        };
        let after = entry.get("afterHash").and_then(Value::as_str);
        let up_to_date = hash_file(Path::new(path)).ok().flatten().as_deref() == after;
        if !up_to_date && !Path::new(tmp).exists() {
            forwardable = false;
            break;
        }
    }

    if forwardable {
        let mut forwarded = 0usize;
        for entry in files {
            let Some(path) = entry.get("path").and_then(Value::as_str) else {
                continue;
            };
            let Some(tmp) = entry.get("tmp").and_then(Value::as_str) else {
                continue;
            };
            let after = entry.get("afterHash").and_then(Value::as_str);
            if hash_file(Path::new(path)).ok().flatten().as_deref() == after {
                continue;
            }
            if crate::modules::config::rename_with_retry(Path::new(tmp), Path::new(path)).is_ok() {
                forwarded += 1;
            } else {
                forwardable = false;
                break;
            }
        }
        if forwardable {
            cleanup(dir);
            return Some(RecoveryOutcome::RolledForward {
                op_id,
                files: forwarded,
            });
        }
    }

    // 前滚不可行：整体回滚到提交前字节。
    let mut rolled = 0usize;
    for (index, entry) in files.iter().enumerate() {
        let Some(path) = entry.get("path").and_then(Value::as_str) else {
            continue;
        };
        let after = entry.get("afterHash").and_then(Value::as_str);
        if hash_file(Path::new(path)).ok().flatten().as_deref() == after {
            restore_before(dir, Path::new(path), index);
            rolled += 1;
        }
    }
    cleanup(dir);
    Some(RecoveryOutcome::RolledBack {
        op_id,
        files: rolled,
    })
}

fn hash_file(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(hash_bytes(&bytes))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("读取目标失败（{}）：{error}", path.display())),
    }
}

fn hash_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn cleanup(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("txn-write-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn commits_all_files() {
        let root = temp_root();
        let a = root.join("a.json");
        let b = root.join("b.json");
        std::fs::write(&a, b"old-a").unwrap();

        let receipt = commit(
            &[
                TxnFile { path: a.clone(), content: b"new-a".to_vec() },
                TxnFile { path: b.clone(), content: b"new-b".to_vec() },
            ],
            &root.join("state"),
        )
        .expect("commit");
        assert_eq!(receipt.files, 2);
        assert_eq!(std::fs::read(&a).unwrap(), b"new-a");
        assert_eq!(std::fs::read(&b).unwrap(), b"new-b");
        assert!(!root.join("state").join("pending").join(&receipt.op_id).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 第 2 个文件提交失败 ⇒ 第 1 个回滚到原字节。
    #[test]
    fn second_file_failure_rolls_back_first() {
        let root = temp_root();
        let a = root.join("a.json");
        let parent_is_file = root.join("file-as-dir");
        let bad = parent_is_file.join("b.json");
        std::fs::write(&a, b"old-a").unwrap();
        // 父路径是文件：commit_one 创建目录必失败（预检阶段该文件尚不存在，不会提前中止）。
        std::fs::write(&parent_is_file, b"not-a-dir").unwrap();

        let error = commit(
            &[
                TxnFile { path: a.clone(), content: b"new-a".to_vec() },
                TxnFile { path: bad.clone(), content: b"new-b".to_vec() },
            ],
            &root.join("state"),
        )
        .expect_err("必须失败");
        assert!(error.contains("创建目标目录失败"), "{error}");
        assert_eq!(std::fs::read(&a).unwrap(), b"old-a", "第 1 个文件必须回滚");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 外部改动导致 hash 冲突：重试 3 次后放弃，不覆盖别人的修改。
    #[test]
    fn hash_conflict_gives_up_after_three_attempts() {
        let root = temp_root();
        let a = root.join("a.json");
        std::fs::write(&a, b"old-a").unwrap();
        let state = root.join("state");

        let error = commit_with_hook(
            &[TxnFile { path: a.clone(), content: b"new-a".to_vec() }],
            &state,
            &mut |_index| {
                std::fs::write(&a, b"external-change").unwrap();
            },
        )
        .expect_err("必须放弃");
        assert!(error.contains("外部修改"), "{error}");
        assert_eq!(std::fs::read(&a).unwrap(), b"external-change", "不得覆盖外部改动");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 模拟崩溃：意图 + 暂存已落盘但未 rename；recover 必须前滚。
    #[test]
    fn recovery_rolls_forward_pending_transaction() {
        let root = temp_root();
        let state = root.join("state");
        let dir = state.join("pending").join("op1");
        std::fs::create_dir_all(&dir).unwrap();
        let a = root.join("a.json");
        let b = root.join("b.json");
        std::fs::write(&a, b"old-a").unwrap();
        std::fs::write(&b, b"old-b").unwrap();
        // a 已 rename（after），b 仍停在暂存。
        let after_a = hash_bytes(b"new-a");
        let after_b = hash_bytes(b"new-b");
        std::fs::write(&a, b"new-a").unwrap();
        std::fs::write(dir.join("tmp-1"), b"new-b").unwrap();
        std::fs::write(dir.join("before-0"), b"old-a").unwrap();
        std::fs::write(dir.join("before-1"), b"old-b").unwrap();
        let intent = json!({
            "version": 1,
            "opId": "op1",
            "files": [
                { "path": a.to_string_lossy(), "tmp": dir.join("tmp-0").to_string_lossy(), "beforeHash": hash_bytes(b"old-a"), "afterHash": after_a },
                { "path": b.to_string_lossy(), "tmp": dir.join("tmp-1").to_string_lossy(), "beforeHash": hash_bytes(b"old-b"), "afterHash": after_b },
            ],
        });
        std::fs::write(dir.join("intent.json"), intent.to_string()).unwrap();

        let outcomes = recover(&state);
        assert_eq!(
            outcomes,
            vec![RecoveryOutcome::RolledForward { op_id: "op1".into(), files: 1 }]
        );
        assert_eq!(std::fs::read(&a).unwrap(), b"new-a");
        assert_eq!(std::fs::read(&b).unwrap(), b"new-b");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 暂存文件缺失且目标未达 after：整体回滚到 before。
    #[test]
    fn recovery_rolls_back_when_staging_is_missing() {
        let root = temp_root();
        let state = root.join("state");
        let dir = state.join("pending").join("op2");
        std::fs::create_dir_all(&dir).unwrap();
        let a = root.join("a.json");
        std::fs::write(&a, b"new-a").unwrap(); // 已提交一半
        std::fs::write(dir.join("before-0"), b"old-a").unwrap();
        let intent = json!({
            "version": 1,
            "opId": "op2",
            "files": [
                { "path": a.to_string_lossy(), "tmp": dir.join("tmp-0").to_string_lossy(), "beforeHash": hash_bytes(b"old-a"), "afterHash": hash_bytes(b"new-a") },
                { "path": root.join("b.json").to_string_lossy(), "tmp": dir.join("tmp-1").to_string_lossy(), "beforeHash": hash_bytes(b"old-b"), "afterHash": hash_bytes(b"new-b") },
            ],
        });
        std::fs::write(dir.join("intent.json"), intent.to_string()).unwrap();

        let outcomes = recover(&state);
        assert_eq!(
            outcomes,
            vec![RecoveryOutcome::RolledBack { op_id: "op2".into(), files: 1 }]
        );
        assert_eq!(std::fs::read(&a).unwrap(), b"old-a", "已提交的一半必须回滚");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn commit_writes_through_symlink_instead_of_replacing_it() {
        let root = temp_root();
        let real = root.join("real.json");
        let link = root.join("link.json");
        std::fs::write(&real, b"old").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        commit(
            &[TxnFile { path: link.clone(), content: b"new".to_vec() }],
            &root.join("state"),
        )
        .expect("commit");
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "链接不得被替换");
        assert_eq!(std::fs::read(&real).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&root);
    }
}
