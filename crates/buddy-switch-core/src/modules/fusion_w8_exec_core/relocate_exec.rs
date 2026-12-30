//! Claude 会话目录搬迁：真实文件执行器 + 崩溃恢复 + Undo（COMP-22 核心缺口）。
//!
//! 与 `fusion_relocate` 的关系：本模块是独立的执行事务内核，只读复用其 slug 编码
//! 规则（`project_key::claude_project_name`）；校验、备份、暂存、发布、恢复、撤销
//! 全部在本模块内完成，不修改 `fusion_relocate.rs` 源码。
//!
//! 事务阶段（journal 状态机）：
//! `backup_done → staging_ready → target_placed → source_removed → committed`。
//! 崩溃恢复策略：源目录仍在且与备份一致 → 回滚到搬迁前一致状态（清半成品）；
//! 源目录已删 → 用 `backup-src` 原始字节 100% 还原回源目录。

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use std::fs;
use std::path::{Path, PathBuf};

use crate::modules::fusion_relocate::project_key::claude_project_name;

/// 确认令牌前缀（HMAC-SHA256，本地固定密钥派生，防预览后被篡改）。
const TOKEN_PREFIX: &str = "w8rl_";
/// 令牌 HMAC 本地密钥（仅用于本进程内 Plan 字段绑定，不写盘）。
const TOKEN_KEY: &[u8] = b"w8rl-exec-core-local-key";

/// 禁止作为项目目录名的保留名（备份目录、暂存目录、点目录等）。
const RESERVED_DIR_NAMES: &[&str] = &[
    ".relocate-backup",
    "magpie-relocations",
    "backup",
    "staging-target",
    ".bak",
    "target",
];

/// 搬迁计划（预览阶段零写副作用）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelocatePlan {
    pub id: String,
    /// 源项目目录绝对路径字符串（受控 `projects_root` 下）。
    pub source_dir: String,
    /// 目标 Claude 存储目录绝对路径。
    pub target_dir: String,
    /// 源 transcript 顶层 cwd 原值。
    pub old_cwd: String,
    /// 搬迁后的目标工作目录路径。
    pub new_cwd: String,
    /// 源目录全量文件相对路径 + 字节 SHA-256 树摘要（防 preview 后被改）。
    pub tree_sha256: String,
    pub file_count: usize,
    pub total_bytes: u64,
    /// 带过期时间与上述字段哈希绑定的确认令牌。
    pub confirm_token: String,
    pub expires_at_ms: i64,
}

/// 搬迁完成回执（落盘到 `backup_root`，供 Undo 定位）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelocateReceipt {
    pub id: String,
    pub source_dir: String,
    pub target_dir: String,
    pub old_cwd: String,
    pub new_cwd: String,
    pub file_count: usize,
    pub total_bytes: u64,
    /// `backup-src` 绝对路径（原始字节备份，Undo 据此 100% 还原）。
    pub backup_dir: String,
    pub completed_at_ms: i64,
    /// 相对路径清单（目标目录新增文件集合，Undo 冲突检测用）。
    pub files: Vec<String>,
    pub undone: bool,
}

/// 单次崩溃恢复处理结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelocateRecoveryItem {
    pub id: String,
    pub journal_status: String,
    /// 采取的恢复动作（`rollback_to_source` / `restore_source_from_backup`）。
    pub action: String,
    pub source_restored: bool,
    pub target_cleaned: bool,
}

/// Undo 执行报告。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelocateUndoReport {
    pub id: String,
    pub source_restored: bool,
    pub target_removed: bool,
    pub files_restored: usize,
}

// ---------------------------------------------------------------------------
// 内部工具
// ---------------------------------------------------------------------------

fn canonical(p: &Path) -> Result<PathBuf, String> {
    fs::canonicalize(p).map_err(|e| format!("canonicalize {}: {e}", p.display()))
}

/// 递归列出目录下全部普通文件（拒绝符号链接 / 特殊文件），相对路径排序。
fn list_files(root: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let mut out: Vec<(PathBuf, String)> = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))? {
            let entry = entry.map_err(|e| format!("read_dir entry: {e}"))?;
            let meta = entry
                .metadata()
                .map_err(|e| format!("metadata {}: {e}", entry.path().display()))?;
            if meta.file_type().is_symlink() {
                return Err(format!("符号链接不允许参与搬迁：{}", entry.path().display()));
            }
            let path = entry.path();
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|e| format!("strip_prefix: {e}"))?
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((path, rel));
            } else {
                return Err(format!("特殊文件不允许参与搬迁：{}", path.display()));
            }
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(out)
}

/// 计算目录树摘要：相对路径 + 字节数 + 文件字节依次喂入 SHA-256。
fn tree_digest(root: &Path) -> Result<(String, usize, u64, Vec<String>), String> {
    let files = list_files(root)?;
    let mut hasher = Sha256::new();
    let mut total_bytes: u64 = 0;
    let mut rels: Vec<String> = Vec::new();
    for (path, rel) in &files {
        let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        hasher.update(rel.as_bytes());
        hasher.update(b"\0");
        hasher.update(bytes.len().to_string().as_bytes());
        hasher.update(b"\0");
        hasher.update(&bytes);
        hasher.update(b"\n");
        total_bytes += bytes.len() as u64;
        rels.push(rel.clone());
    }
    Ok((
        hasher.finalize().iter().map(|b| format!("{b:02x}")).collect(),
        files.len(),
        total_bytes,
        rels,
    ))
}

fn hmac_token(payload: &str) -> String {
    use hmac::{Hmac, Mac};
    type HmacSha256 = Hmac<Sha256>;
    let mut mac = HmacSha256::new_from_slice(TOKEN_KEY).expect("HMAC 密钥长度合法");
    mac.update(payload.as_bytes());
    let code = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    format!("{TOKEN_PREFIX}{code}")
}

fn plan_payload(plan: &RelocatePlan) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}",
        plan.id,
        plan.source_dir,
        plan.target_dir,
        plan.old_cwd,
        plan.new_cwd,
        plan.tree_sha256,
        plan.file_count,
        plan.total_bytes,
        plan.expires_at_ms,
    )
}

fn expected_token(plan: &RelocatePlan) -> String {
    hmac_token(&plan_payload(plan))
}

/// 读取源 transcript 首条可解析、带顶层 `cwd` 的 JSONL 行（旧工作目录）。
/// 畸形行在预览阶段跳过（不中止）；真正的畸形行校验在执行期 `transform_jsonl` 中止。
fn read_old_cwd(source_dir: &Path) -> Result<String, String> {
    let files = list_files(source_dir)?;
    for (path, _rel) in files.iter().filter(|(_, r)| r.ends_with(".jsonl")) {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(_) => continue,
        };
        for line in text.split('\n') {
            if line.trim().is_empty() {
                continue;
            }
            let row: Map<String, Value> = match serde_json::from_str(line) {
                Ok(r) => r,
                Err(_) => continue,
            };
            if let Some(Value::String(cwd)) = row.get("cwd") {
                return Ok(cwd.clone());
            }
        }
    }
    Err("源目录 transcript 缺少顶层 cwd，无法安全搬迁".to_string())
}

// ---------------------------------------------------------------------------
// Plan（只读，零写副作用）
// ---------------------------------------------------------------------------

/// 生成搬迁计划：校验受控边界、计算树摘要、绑定确认令牌。**Plan 阶段不创建任何
/// 文件/目录**（测试断言 plan 前后目录树字节哈希不变）。
pub fn plan_claude_relocate(
    source_dir: &Path,
    projects_root: &Path,
    new_cwd: &str,
    now_ms: i64,
    ttl_ms: i64,
) -> Result<RelocatePlan, String> {
    if new_cwd.trim().is_empty() {
        return Err("new_cwd 不能为空".to_string());
    }
    let root = canonical(projects_root)?;
    let source = canonical(source_dir)?;
    if !source.starts_with(&root) {
        return Err("源目录不在受控 projects_root 之下".to_string());
    }
    let parent = source
        .parent()
        .ok_or_else(|| "源目录没有父目录".to_string())?;
    if parent != root {
        return Err("源目录必须是 projects_root 的直接子目录".to_string());
    }
    let name = source
        .file_name()
        .ok_or_else(|| "源目录没有文件名".to_string())?
        .to_string_lossy()
        .into_owned();
    if name.starts_with('.') || RESERVED_DIR_NAMES.contains(&name.as_str()) {
        return Err(format!("保留/隐藏项目目录名拒绝搬迁：{name}"));
    }

    let target_name = claude_project_name(new_cwd).map_err(|e| e.to_string())?;
    let target_dir = root.join(&target_name);
    if target_dir.exists()
        && fs::read_dir(&target_dir)
            .map_err(|e| format!("read_dir {}: {e}", target_dir.display()))?
            .next()
            .is_some()
    {
        return Err("目标目录已存在非空内容（已有新对话），拒绝合并搬迁".to_string());
    }

    let (tree_sha256, file_count, total_bytes, _) = tree_digest(&source)?;
    let old_cwd = read_old_cwd(&source)?;
    let id = Uuid::new_v4().simple().to_string();
    let expires_at_ms = now_ms + ttl_ms;

    let partial = RelocatePlan {
        id: id.clone(),
        source_dir: source.to_string_lossy().into_owned(),
        target_dir: target_dir.to_string_lossy().into_owned(),
        old_cwd: old_cwd.clone(),
        new_cwd: new_cwd.to_string(),
        tree_sha256: tree_sha256.clone(),
        file_count,
        total_bytes,
        confirm_token: String::new(),
        expires_at_ms,
    };
    let confirm_token = expected_token(&partial);
    Ok(RelocatePlan {
        confirm_token,
        ..partial
    })
}

// ---------------------------------------------------------------------------
// 文件复制 / 转换
// ---------------------------------------------------------------------------

fn copy_dir_bytes(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("create_dir_all {}: {e}", dst.display()))?;
    for (path, rel) in list_files(src)? {
        let target = dst.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create_dir_all {}: {e}", parent.display()))?;
        }
        let bytes = fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        fs::write(&target, bytes).map_err(|e| format!("write {}: {e}", target.display()))?;
    }
    Ok(())
}

/// 转换 transcript JSONL：只把顶层 `cwd` 字段改为 `new_cwd`；消息正文、工具结果、
/// 命令参数里的旧路径字符串一律不动。空行原样保留；畸形非空行报错中止。
fn transform_jsonl(bytes: &[u8], new_cwd: &str) -> Result<Vec<u8>, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut out_lines: Vec<String> = Vec::new();
    for line in text.split('\n') {
        if line.trim().is_empty() {
            out_lines.push(line.to_string());
            continue;
        }
        let mut row: Map<String, Value> =
            serde_json::from_str(line).map_err(|e| format!("非法 transcript JSON: {e}"))?;
        if let Some(cwd) = row.get_mut("cwd") {
            if cwd.is_string() {
                *cwd = Value::String(new_cwd.to_string());
            }
        }
        out_lines.push(
            serde_json::to_string(&Value::Object(row)).map_err(|e| e.to_string())?,
        );
    }
    Ok(out_lines.join("\n").into_bytes())
}

/// 更新 `sessions-index.json`：`originalPath` / `entries[].projectPath` 改为新 cwd，
/// `entries[].fullPath` 改为目标存储目录；其它字段原样保留。
fn transform_index(
    bytes: &[u8],
    old_cwd: &str,
    new_cwd: &str,
    target_dir: &str,
) -> Result<Vec<u8>, String> {
    let mut index: Map<String, Value> =
        serde_json::from_slice(bytes).map_err(|e| format!("非法 sessions-index JSON: {e}"))?;
    if let Some(orig) = index.get_mut("originalPath") {
        if let Some(s) = orig.as_str() {
            if s == old_cwd {
                *orig = json!(new_cwd);
            }
        }
    }
    if let Some(entries) = index.get_mut("entries").and_then(|v| v.as_array_mut()) {
        for entry in entries.iter_mut() {
            let Some(e) = entry.as_object_mut() else {
                return Err("sessions-index entries 项不是对象".to_string());
            };
            if let Some(p) = e.get_mut("projectPath") {
                if p.is_string() {
                    *p = json!(new_cwd);
                }
            }
            if let Some(f) = e.get_mut("fullPath") {
                if f.is_string() {
                    *f = json!(target_dir);
                }
            }
        }
    }
    serde_json::to_vec(&Value::Object(index)).map_err(|e| e.to_string())
}

fn transform_tree(staging: &Path, plan: &RelocatePlan) -> Result<(), String> {
    for (path, rel) in list_files(staging)? {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if rel.ends_with(".jsonl") {
            let bytes = fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
            let out = transform_jsonl(&bytes, &plan.new_cwd)?;
            fs::write(&path, out).map_err(|e| format!("write {}: {e}", path.display()))?;
        } else if name == "sessions-index.json" {
            let bytes = fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
            let out = transform_index(&bytes, &plan.old_cwd, &plan.new_cwd, &plan.target_dir)?;
            fs::write(&path, out).map_err(|e| format!("write {}: {e}", path.display()))?;
        }
    }
    Ok(())
}

fn write_journal(txn_dir: &Path, status: &str, plan: &RelocatePlan) -> Result<(), String> {
    let journal = json!({
        "status": status,
        "plan": plan,
        "updated_at_ms": chrono::Utc::now().timestamp_millis(),
    });
    let out = serde_json::to_vec_pretty(&journal).map_err(|e| e.to_string())?;
    fs::write(txn_dir.join("journal.json"), out)
        .map_err(|e| format!("write journal: {e}"))
}

// ---------------------------------------------------------------------------
// Execute（真实落盘搬迁，带崩溃钩子）
// ---------------------------------------------------------------------------

type CrashHook<'a> = Option<&'a dyn Fn(&str)>;

/// 带崩溃钩子的执行入口（仅测试 / 崩溃恢复演练使用）：钩子在指定阶段被调用，
/// 测试子进程据此 `exit(137)` 模拟 `kill -9`。
#[cfg(test)]
pub(crate) fn execute_with_crash_hook<'a>(
    plan: &RelocatePlan,
    confirm_token: &str,
    projects_root: &Path,
    backup_root: &Path,
    now_ms: i64,
    hook: CrashHook<'a>,
) -> Result<RelocateReceipt, String> {
    execute_inner(plan, confirm_token, projects_root, backup_root, now_ms, hook)
}

#[allow(clippy::too_many_arguments)]
fn execute_inner<'a>(
    plan: &RelocatePlan,
    confirm_token: &str,
    projects_root: &Path,
    backup_root: &Path,
    now_ms: i64,
    hook: CrashHook<'a>,
) -> Result<RelocateReceipt, String> {
    // 1. 令牌与过期校验。
    if confirm_token != expected_token(plan) {
        return Err("token_mismatch: 确认令牌不匹配（计划可能已被刷新）".to_string());
    }
    if now_ms > plan.expires_at_ms {
        return Err("token_expired: 确认令牌已过期，请重新预览".to_string());
    }

    let root = canonical(projects_root)?;
    let source = PathBuf::from(&plan.source_dir);
    if !source.starts_with(&root) {
        return Err("源目录不在受控 projects_root 之下".to_string());
    }
    if !source.exists() {
        return Err("源目录已不存在，无法执行搬迁".to_string());
    }

    // 2. TOCTOU 复验：当前树摘要必须与 Plan 一致。
    let (current_hash, current_count, current_bytes, rels) = tree_digest(&source)?;
    if current_hash != plan.tree_sha256 {
        return Err("plan_changed: 源目录在预览后被修改，请重新预览".to_string());
    }
    if current_count != plan.file_count || current_bytes != plan.total_bytes {
        return Err("plan_changed: 源目录文件数/字节数与计划不一致".to_string());
    }

    fs::create_dir_all(backup_root).map_err(|e| format!("create backup_root: {e}"))?;
    let txn_dir = backup_root.join(format!("txn-{}", plan.id));
    let backup_src = txn_dir.join("backup-src");
    let staging = txn_dir.join("staging-target");
    fs::create_dir_all(&txn_dir).map_err(|e| format!("create txn dir: {e}"))?;

    // 阶段 1：字节备份（保留原始字节用于 Undo / 恢复）。
    copy_dir_bytes(&source, &backup_src)?;
    write_journal(&txn_dir, "backup_done", plan)?;
    if let Some(h) = hook {
        h("after_backup");
    }

    // 阶段 2：暂存转换（JSONL cwd / sessions-index）。
    copy_dir_bytes(&backup_src, &staging)?;
    transform_tree(&staging, plan)?;
    write_journal(&txn_dir, "staging_ready", plan)?;
    if let Some(h) = hook {
        h("after_staging");
    }

    // 阶段 3：发布到目标目录。
    let target = PathBuf::from(&plan.target_dir);
    if target.exists() {
        return Err("target_exists: 目标目录在暂存期间出现，拒绝覆盖".to_string());
    }
    let (_, staged_count, _, _) = tree_digest(&staging)?;
    if staged_count != plan.file_count {
        return Err("staging_incomplete: 暂存文件数与计划不一致".to_string());
    }
    match fs::rename(&staging, &target) {
        Ok(_) => {}
        Err(_) => {
            // 跨设备 rename 失败：递归复制后复验文件数与 cwd。
            copy_dir_bytes(&staging, &target)?;
            fs::remove_dir_all(&staging).map_err(|e| format!("清理暂存: {e}"))?;
        }
    }
    // 目标 JSONL 顶层 cwd 必须全部为 new_cwd。
    for (path, rel) in list_files(&target)? {
        if rel.ends_with(".jsonl") {
            let text = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", rel))?;
            for line in text.split('\n') {
                if line.trim().is_empty() {
                    continue;
                }
                let row: Map<String, Value> =
                    serde_json::from_str(line).map_err(|e| format!("目标 transcript 非法 JSON: {e}"))?;
                if let Some(Value::String(cwd)) = row.get("cwd") {
                    if cwd != &plan.new_cwd {
                        return Err(format!("目标行 cwd 校验失败（{rel}）：{cwd}"));
                    }
                }
            }
        }
    }
    write_journal(&txn_dir, "target_placed", plan)?;
    if let Some(h) = hook {
        h("after_target_placed");
    }

    // 阶段 4：删除源目录（目标已落盘且校验通过）。
    fs::remove_dir_all(&source).map_err(|e| format!("删除源目录失败: {e}"))?;
    write_journal(&txn_dir, "source_removed", plan)?;
    if let Some(h) = hook {
        h("after_source_removed");
    }

    // 回执 + 提交。
    let receipt = RelocateReceipt {
        id: plan.id.clone(),
        source_dir: plan.source_dir.clone(),
        target_dir: plan.target_dir.clone(),
        old_cwd: plan.old_cwd.clone(),
        new_cwd: plan.new_cwd.clone(),
        file_count: plan.file_count,
        total_bytes: plan.total_bytes,
        backup_dir: backup_src.to_string_lossy().into_owned(),
        completed_at_ms: now_ms,
        files: rels,
        undone: false,
    };
    let receipt_path = backup_root.join(format!("receipt-{}.json", plan.id));
    fs::write(
        &receipt_path,
        serde_json::to_vec_pretty(&receipt).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("写回执失败: {e}"))?;
    write_journal(&txn_dir, "committed", plan)?;

    Ok(receipt)
}

/// 执行真实搬迁（公开入口）。校验令牌 / 过期 / TOCTOU 后按事务阶段落盘。
pub fn execute_claude_relocate(
    plan: &RelocatePlan,
    confirm_token: &str,
    projects_root: &Path,
    backup_root: &Path,
    now_ms: i64,
) -> Result<RelocateReceipt, String> {
    execute_inner(plan, confirm_token, projects_root, backup_root, now_ms, None)
}

// ---------------------------------------------------------------------------
// 崩溃恢复
// ---------------------------------------------------------------------------

fn restore_backup_to_source(backup_src: &Path, source: &Path) -> Result<(), String> {
    if source.exists() {
        fs::remove_dir_all(source).map_err(|e| format!("清理旧源目录: {e}"))?;
    }
    copy_dir_bytes(backup_src, source)
}

fn clean_half_target(target: &Path, staging: &Path) -> Result<(), String> {
    if staging.exists() {
        fs::remove_dir_all(staging).map_err(|e| format!("清理暂存: {e}"))?;
    }
    if target.exists() {
        fs::remove_dir_all(target).map_err(|e| format!("清理半成品目标: {e}"))?;
    }
    Ok(())
}

/// 扫描 `backup_root` 下所有未提交事务，按既定策略恢复到一致状态。
///
/// - 源目录仍在且与备份一致：保留源，清理 staging / 半成品 target；
/// - 源目录已删（`source_removed` 阶段崩溃）：用 `backup-src` 原始字节还原回源目录。
pub fn recover_claude_relocate(
    projects_root: &Path,
    backup_root: &Path,
) -> Result<Vec<RelocateRecoveryItem>, String> {
    let mut items = Vec::new();
    if !backup_root.exists() {
        return Ok(items);
    }
    let root = canonical(projects_root)?;
    for entry in fs::read_dir(backup_root).map_err(|e| format!("read backup_root: {e}"))? {
        let entry = entry.map_err(|e| format!("read_dir entry: {e}"))?;
        let dir = entry.path();
        let journal_path = dir.join("journal.json");
        if !journal_path.exists() {
            continue;
        }
        let journal: Value = serde_json::from_slice(
            &fs::read(&journal_path).map_err(|e| format!("read journal: {e}"))?,
        )
        .map_err(|e| format!("解析 journal: {e}"))?;
        let status = journal
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        if status == "committed" || status == "recovered" {
            // 已提交 / 已恢复过的事务：第二次恢复幂等跳过。
            continue;
        }
        let plan: RelocatePlan = serde_json::from_value(
            journal.get("plan").cloned().unwrap_or(Value::Null),
        )
        .map_err(|e| format!("journal 缺少 plan: {e}"))?;

        let source = PathBuf::from(&plan.source_dir);
        let target = PathBuf::from(&plan.target_dir);
        let backup_src = dir.join("backup-src");
        let staging = dir.join("staging-target");
        if !source.starts_with(&root) {
            return Err("journal 记录的源目录越出 projects_root".to_string());
        }

        let source_exists = source.exists();

        let (source_restored, target_cleaned, action) = match status.as_str() {
            "backup_done" | "staging_ready" => {
                let mut restored = false;
                if source_exists {
                    // 校验源目录与备份一致；一致则保留源，清半成品。
                    let (src_hash, _, _, _) = tree_digest(&source)?;
                    let (bak_hash, _, _, _) = tree_digest(&backup_src)?;
                    if src_hash != bak_hash {
                        restore_backup_to_source(&backup_src, &source)?;
                        restored = true;
                    }
                } else {
                    restore_backup_to_source(&backup_src, &source)?;
                    restored = true;
                }
                clean_half_target(&target, &staging)?;
                (restored, true, "rollback_to_source".to_string())
            }
            "target_placed" => {
                let mut restored = false;
                if source_exists {
                    let (src_hash, _, _, _) = tree_digest(&source)?;
                    let (bak_hash, _, _, _) = tree_digest(&backup_src)?;
                    if src_hash != bak_hash {
                        restore_backup_to_source(&backup_src, &source)?;
                        restored = true;
                    }
                } else {
                    restore_backup_to_source(&backup_src, &source)?;
                    restored = true;
                }
                clean_half_target(&target, &staging)?;
                (restored, true, "rollback_to_source".to_string())
            }
            "source_removed" => {
                restore_backup_to_source(&backup_src, &source)?;
                clean_half_target(&target, &staging)?;
                (true, true, "restore_source_from_backup".to_string())
            }
            other => return Err(format!("未知 journal 状态：{other}")),
        };

        // 标记 journal 已恢复。
        let recovered = json!({
            "status": "recovered",
            "plan": plan,
            "action": action,
            "source_restored": source_restored,
            "target_cleaned": target_cleaned,
            "recovered_at_ms": chrono::Utc::now().timestamp_millis(),
        });
        fs::write(
            &journal_path,
            serde_json::to_vec_pretty(&recovered).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("写恢复 journal: {e}"))?;

        items.push(RelocateRecoveryItem {
            id: plan.id.clone(),
            journal_status: status,
            action,
            source_restored,
            target_cleaned,
        });
    }
    Ok(items)
}

// ---------------------------------------------------------------------------
// Undo
// ---------------------------------------------------------------------------

/// 按已提交回执撤销搬迁：`backup-src` 原始字节 100% 还原回源目录，移除目标目录。
///
/// - 源目录已存在 → 冲突拒绝（绝不覆盖已有会话）；
/// - 目标目录被用户放入新文件（超出回执清单）→ 冲突拒绝，不盲删；
/// - 撤销成功后回执标记 `undone=true`。
pub fn undo_claude_relocate(
    receipt_path: &Path,
    projects_root: &Path,
    backup_root: &Path,
) -> Result<RelocateUndoReport, String> {
    let _ = backup_root;
    let root = canonical(projects_root)?;
    let receipt: RelocateReceipt = serde_json::from_slice(
        &fs::read(receipt_path).map_err(|e| format!("读回执失败: {e}"))?,
    )
    .map_err(|e| format!("解析回执失败: {e}"))?;

    let source = PathBuf::from(&receipt.source_dir);
    let target = PathBuf::from(&receipt.target_dir);
    if !source.starts_with(&root) || !target.starts_with(&root) {
        return Err("回执路径越出 projects_root".to_string());
    }
    if source.exists() {
        return Err("undo_refused: 源目录已存在，拒绝覆盖已有会话".to_string());
    }

    // 目标目录冲突检测：清单之外的新文件不盲删。
    if target.exists() {
        let expected: std::collections::BTreeSet<String> =
            receipt.files.iter().cloned().collect();
        let mut extra: Vec<String> = Vec::new();
        for (_, rel) in list_files(&target)? {
            if !expected.contains(&rel) {
                extra.push(rel);
            }
        }
        if !extra.is_empty() {
            return Err(format!(
                "undo_refused: 目标目录含新增文件，拒绝删除：{}",
                extra.join(", ")
            ));
        }
        fs::remove_dir_all(&target).map_err(|e| format!("移除目标目录: {e}"))?;
    }

    let backup_src = PathBuf::from(&receipt.backup_dir);
    if !backup_src.exists() {
        return Err("undo_refused: 原始备份不存在，无法还原".to_string());
    }
    restore_backup_to_source(&backup_src, &source)?;

    let mut updated = receipt.clone();
    updated.undone = true;
    fs::write(
        receipt_path,
        serde_json::to_vec_pretty(&updated).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("回写回执失败: {e}"))?;

    Ok(RelocateUndoReport {
        id: receipt.id,
        source_restored: true,
        target_removed: target.exists() == false,
        files_restored: receipt.file_count,
    })
}
