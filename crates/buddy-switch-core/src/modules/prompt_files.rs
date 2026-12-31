//! 提示词 / 规则库 → Agent 指令文件的托管块投影（移植自 cc-switch
//! `prompt_files.rs` + `services/prompt.rs` 的启用即写文件语义，并按本仓红线收紧）。
//!
//! ## 与 cc-switch 的差异（红线）
//!
//! cc-switch 是「整文件覆盖」写入 `CLAUDE.md` / `AGENTS.md`：启用一条提示词就会
//! 覆盖用户自己写的全部指令。本仓按「多文件配置修改必须保留用户内容」与
//! 「不得静默丢失」的约定，改为**带标记的托管块**：
//!
//! ```text
//! <!-- buddy-switch:prompt:begin <promptId> -->
//! ...提示词正文...
//! <!-- buddy-switch:prompt:end <promptId> -->
//! ```
//!
//! - 用户自己写的内容永远原样保留，只增 / 改 / 删自己的块；
//! - 改文件前先把原文件保留为 `.bak`（[`super::lastgood`]），若托管块内容
//!   与上次投影记录相比被外部手改过，再另存一份 `.drift-<时间>.bak` 保留漂移版本；
//! - 标记只出现一半（begin / end 缺一）视为漂移：**拒绝改写该文件**并记入 issues，
//!   绝不猜测性覆盖；
//! - 不启用的提示词块会从目标文件中摘除（停用 / 删除即撤销投影）。
//!
//! 只有显式带 `targets: ["claude-code", ...]` 且 `enabled: true` 的提示词才投影；
//! 未配置 targets 的提示词仍只是 v4-policies.json 里的本地文本，不碰任何文件。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 可投影的目标：`(targetId, 指令文件名)`，目录取 [`super::agent_wiring::TARGETS`]
/// 的配置目录规则（见 [`target_prompt_path`]）。
pub const PROJECTION_TARGETS: &[(&str, &str)] = &[
    ("claude-code", "CLAUDE.md"),
    ("codex", "AGENTS.md"),
    ("opencode", "AGENTS.md"),
    ("dsh", "AGENTS.md"),
    ("kimi", "AGENTS.md"),
    ("zcode", "AGENTS.md"),
    ("codebuddy", "CODEBUDDY.md"),
    ("gemini", "GEMINI.md"),
    ("copilot", "copilot-instructions.md"),
    ("pi", "AGENTS.md"),
    ("grokbuild", "AGENTS.md"),
    ("mcode", "AGENTS.md"),
    ("agy", "AGENTS.md"),
    ("omp", "AGENTS.md"),
];

const STATE_FILE: &str = "prompt_projection.json";
const MARKER_PREFIX: &str = "<!-- buddy-switch:prompt:";

/// 一个目标文件上的投影结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectedFile {
    pub target_id: String,
    pub path: String,
    /// `created` / `updated` / `unchanged` / `cleared`
    pub action: String,
    /// 本次投影生效的提示词 id。
    pub prompt_ids: Vec<String>,
    /// 因检测到外部手改而另存的漂移备份路径。
    pub drift_backup: Option<String>,
}

/// 单条未能投影的原因（不影响其它目标）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectionIssue {
    pub target_id: String,
    pub message: String,
}

/// 一次投影的完整报告。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectionReport {
    pub applied: Vec<ProjectedFile>,
    pub issues: Vec<ProjectionIssue>,
}

/// 目标对应的提示词文件路径。
pub fn target_prompt_path(target_id: &str, home: &Path) -> Result<PathBuf, String> {
    let file_name = PROJECTION_TARGETS
        .iter()
        .find(|(id, _)| *id == target_id)
        .map(|(_, file)| *file)
        .ok_or_else(|| format!("未知的投影目标：{target_id}"))?;
    let rel: &[&str] = match target_id {
        "claude-code" => &[".claude"],
        "codex" => &[".codex"],
        "opencode" => &[".config", "opencode"],
        "dsh" => &[".dsh"],
        "kimi" => &[".kimi-code"],
        "zcode" => &[".zcode"],
        "codebuddy" => &[".codebuddy"],
        "gemini" | "agy" => &[".gemini"],
        "copilot" => &[".copilot"],
        "pi" => &[".pi", "agent"],
        "grokbuild" => &[".grok"],
        "mcode" => &[".minimax"],
        "omp" => &[".omp", "agent"],
        other => return Err(format!("未知的投影目标：{other}")),
    };
    Ok(home.join(PathBuf::from_iter(rel.iter().copied())).join(file_name))
}

fn begin_marker(id: &str) -> String {
    format!("{MARKER_PREFIX}begin {id} -->")
}

fn end_marker(id: &str) -> String {
    format!("{MARKER_PREFIX}end {id} -->")
}

/// 渲染单个托管块（不带结尾换行）。
pub fn render_block(id: &str, content: &str) -> String {
    format!(
        "{}\n{}\n{}",
        begin_marker(id),
        content.trim_end_matches(['\r', '\n']),
        end_marker(id)
    )
}

/// 把某个提示词块写入已有文本：有则替换，无则追加，保留块外用户内容。
///
/// 标记不完整（只有 begin 或只有 end / 顺序颠倒）⇒ `Err`（漂移，拒绝改写）。
pub fn apply_managed_block(existing: &str, id: &str, content: &str) -> Result<String, String> {
    if content.contains(MARKER_PREFIX) {
        return Err("提示词正文不得包含托管块标记".to_string());
    }
    let begin = begin_marker(id);
    let end = end_marker(id);
    let rendered = render_block(id, content);
    match (existing.find(&begin), existing.find(&end)) {
        (Some(begin_at), Some(end_at)) => {
            if end_at < begin_at {
                return Err(format!("托管块标记顺序异常（{id}）"));
            }
            let end_exclusive = end_at + end.len();
            let mut out = String::with_capacity(existing.len());
            out.push_str(&existing[..begin_at]);
            out.push_str(&rendered);
            out.push_str(&existing[end_exclusive..]);
            Ok(out)
        }
        (None, None) => {
            let mut out = existing.to_string();
            if !out.is_empty() {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                if !out.ends_with("\n\n") {
                    out.push('\n');
                }
            }
            out.push_str(&rendered);
            out.push('\n');
            Ok(out)
        }
        _ => Err(format!("托管块标记不完整（{id}），已拒绝改写该文件")),
    }
}

/// 从文本中摘除某个提示词块（停用 / 删除 / 清理孤儿块时使用）。
///
/// 标记不完整同样返回 `Err`；未找到块返回 `Ok(None)`。
pub fn remove_managed_block(existing: &str, id: &str) -> Result<Option<String>, String> {
    let begin = begin_marker(id);
    let end = end_marker(id);
    match (existing.find(&begin), existing.find(&end)) {
        (None, None) => Ok(None),
        (Some(begin_at), Some(end_at)) if begin_at <= end_at => {
            let end_exclusive = end_at + end.len();
            let mut out = String::with_capacity(existing.len());
            out.push_str(&existing[..begin_at]);
            out.push_str(&existing[end_exclusive..]);
            // 收敛移除块后可能留下的多余空行（最多一个换行）。
            while out.contains("\n\n\n") {
                out = out.replace("\n\n\n", "\n\n");
            }
            while out.starts_with('\n') {
                out.remove(0);
            }
            Ok(Some(out))
        }
        _ => Err(format!("托管块标记不完整或顺序异常（{id}），已拒绝改写该文件")),
    }
}

/// 提取文本里某个提示词块的正文（用于漂移检测）。
fn extract_block(existing: &str, id: &str) -> Option<String> {
    let begin = begin_marker(id);
    let end = end_marker(id);
    let begin_at = existing.find(&begin)? + begin.len();
    let end_at = existing.find(&end)?;
    if end_at < begin_at {
        return None;
    }
    Some(existing[begin_at..end_at].trim_matches(['\r', '\n']).to_string())
}

fn stable_hash(text: &str) -> String {
    // FNV-1a 64：稳定、不依赖 std 内部哈希种子，足够做漂移比较。
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredTarget {
    #[serde(default)]
    path: String,
    #[serde(default)]
    hashes: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectionState {
    #[serde(default)]
    targets: BTreeMap<String, StoredTarget>,
}

fn load_state(path: &Path) -> ProjectionState {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_state(path: &Path, state: &ProjectionState) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = super::state_store::write_json_atomic(path, state);
}

struct ActivePrompt {
    id: String,
    content: String,
    targets: Vec<String>,
}

fn collect_active_prompts(policies: &Value, issues: &mut Vec<ProjectionIssue>) -> Vec<ActivePrompt> {
    let mut prompts = Vec::new();
    let Some(items) = policies
        .get("prompts")
        .and_then(|section| section.get("items"))
        .and_then(Value::as_array)
    else {
        return prompts;
    };
    let known: Vec<&str> = PROJECTION_TARGETS.iter().map(|(id, _)| *id).collect();
    for item in items {
        let Some(object) = item.as_object() else { continue };
        if !object.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let content = object
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if content.trim().is_empty() {
            continue;
        }
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if id.is_empty() {
            continue;
        }
        let mut targets: Vec<String> = object
            .get("targets")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(|target| target.trim().to_string())
                    .filter(|target| !target.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        targets.sort();
        targets.dedup();
        let mut accepted = Vec::new();
        for target in targets {
            if known.contains(&target.as_str()) {
                accepted.push(target);
            } else {
                issues.push(ProjectionIssue {
                    target_id: target.clone(),
                    message: format!("提示词「{id}」指定了未知的投影目标：{target}"),
                });
            }
        }
        if accepted.is_empty() {
            continue;
        }
        prompts.push(ActivePrompt {
            id,
            content,
            targets: accepted,
        });
    }
    prompts
}

/// 按当前策略对象执行投影（真实 home / store）。
pub fn project_policies(policies: &Value) -> ProjectionReport {
    project_policies_in(policies, &super::config::home_dir(), &super::config::store_dir())
}

/// 可注入 home / 状态目录的投影入口（单测用）。
pub fn project_policies_in(policies: &Value, home: &Path, store_dir: &Path) -> ProjectionReport {
    let mut report = ProjectionReport::default();
    let active = collect_active_prompts(policies, &mut report.issues);
    let state_path = store_dir.join(STATE_FILE);
    let mut state = load_state(&state_path);

    let mut by_target: BTreeMap<String, Vec<&ActivePrompt>> = BTreeMap::new();
    for prompt in &active {
        for target in &prompt.targets {
            by_target.entry(target.clone()).or_default().push(prompt);
        }
    }
    // 待清理的目标 = 上次投影过但本次已没有启用提示词的目标。
    let stale_targets: Vec<String> = state
        .targets
        .keys()
        .filter(|target| !by_target.contains_key(*target))
        .cloned()
        .collect();
    for target in stale_targets {
        let Some(stored) = state.targets.get(&target).cloned() else {
            continue;
        };
        let path = if stored.path.is_empty() {
            match target_prompt_path(&target, home) {
                Ok(path) => path,
                Err(_) => continue,
            }
        } else {
            PathBuf::from(&stored.path)
        };
        if let Ok(existing) = std::fs::read_to_string(&path) {
            let mut next = existing.clone();
            let mut removed_any = false;
            let mut failed = None;
            for id in stored.hashes.keys() {
                match remove_managed_block(&next, id) {
                    Ok(Some(updated)) => {
                        next = updated;
                        removed_any = true;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        failed = Some(error);
                        break;
                    }
                }
            }
            if let Some(message) = failed {
                report.issues.push(ProjectionIssue {
                    target_id: target.clone(),
                    message,
                });
                continue;
            }
            if removed_any && next != existing {
                if let Err(error) = write_with_backup(&path, &next, None) {
                    report.issues.push(ProjectionIssue {
                        target_id: target.clone(),
                        message: format!("写回 {} 失败：{error}", path.display()),
                    });
                    continue;
                }
                report.applied.push(ProjectedFile {
                    target_id: target.clone(),
                    path: path.to_string_lossy().to_string(),
                    action: "cleared".to_string(),
                    prompt_ids: Vec::new(),
                    drift_backup: None,
                });
            }
        }
        state.targets.remove(&target);
    }

    for (target, prompts) in by_target {
        let path = match target_prompt_path(&target, home) {
            Ok(path) => path,
            Err(message) => {
                report.issues.push(ProjectionIssue {
                    target_id: target,
                    message,
                });
                continue;
            }
        };
        let existed = path.exists();
        let existing = std::fs::read_to_string(&path).unwrap_or_default();
        let stored = state.targets.get(&target).cloned().unwrap_or_default();

        // 漂移检测：文件里该提示词块的内容与上次投影记录的哈希不一致 ⇒ 外面有人手改过。
        let mut drift = false;
        for prompt in &prompts {
            if let Some(previous_hash) = stored.hashes.get(&prompt.id) {
                if let Some(on_disk) = extract_block(&existing, &prompt.id) {
                    if stable_hash(&on_disk) != *previous_hash {
                        drift = true;
                    }
                }
            }
        }

        let mut next = existing.clone();
        let mut failed = None;
        for prompt in &prompts {
            match apply_managed_block(&next, &prompt.id, &prompt.content) {
                Ok(updated) => next = updated,
                Err(message) => {
                    failed = Some(format!("提示词「{}」：{message}", prompt.id));
                    break;
                }
            }
        }
        let stale_ids: Vec<String> = stored
            .hashes
            .keys()
            .filter(|id| !prompts.iter().any(|prompt| prompt.id == **id))
            .cloned()
            .collect();
        if failed.is_none() {
            for id in &stale_ids {
                match remove_managed_block(&next, id) {
                    Ok(Some(updated)) => next = updated,
                    Ok(None) => {}
                    Err(message) => {
                        failed = Some(message);
                        break;
                    }
                }
            }
        }
        if let Some(message) = failed {
            report.issues.push(ProjectionIssue {
                target_id: target.clone(),
                message,
            });
            continue;
        }

        let mut hashes = BTreeMap::new();
        for prompt in &prompts {
            hashes.insert(prompt.id.clone(), stable_hash(&prompt.content));
        }
        let previous_stored = state.targets.get(&target).cloned();
        state.targets.insert(
            target.clone(),
            StoredTarget {
                path: path.to_string_lossy().to_string(),
                hashes,
            },
        );
        if next == existing && previous_stored.is_some() {
            // 内容没变但记录可能更新过（首次成功投影后也有记录）；无需写文件。
            continue;
        }
        let drift_source = if drift { Some(existing.as_str()) } else { None };
        if let Err(error) = write_with_backup(&path, &next, drift_source) {
            report.issues.push(ProjectionIssue {
                target_id: target.clone(),
                message: format!("写回 {} 失败：{error}", path.display()),
            });
            continue;
        }
        let drift_backup = if drift {
            last_drift_backup_path(&path)
                .filter(|backup| backup.exists())
                .map(|backup| backup.to_string_lossy().to_string())
        } else {
            None
        };
        report.applied.push(ProjectedFile {
            target_id: target,
            path: path.to_string_lossy().to_string(),
            action: if existed { "updated" } else { "created" }.to_string(),
            prompt_ids: prompts.iter().map(|prompt| prompt.id.clone()).collect(),
            drift_backup,
        });
    }

    save_state(&state_path, &state);
    report
}

fn last_drift_backup_path(path: &Path) -> Option<PathBuf> {
    let dir = path.parent()?;
    let prefix = format!("{}.drift-", path.file_name()?.to_string_lossy());
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|candidate| {
            candidate
                .file_name()
                .map(|name| name.to_string_lossy().starts_with(&prefix))
                .unwrap_or(false)
        })
        .collect();
    candidates.sort();
    candidates.pop()
}

/// 写前保留 `.bak`；`drift_source` 存在时另存 `.drift-<时间>.bak`。
fn write_with_backup(path: &Path, next: &str, drift_source: Option<&str>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    if path.exists() {
        let _ = super::lastgood::keep_before_write(path, |bytes| {
            std::str::from_utf8(bytes).is_ok()
        });
        if let Some(source) = drift_source {
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
            let drift_path = path.with_file_name(format!(
                "{}.drift-{stamp}.bak",
                path.file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| "prompt".to_string())
            ));
            std::fs::write(&drift_path, source).map_err(|error| error.to_string())?;
        }
    }
    super::state_store::write_bytes_atomic(path, next.as_bytes())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policies_with(prompts: Value) -> Value {
        serde_json::json!({ "prompts": { "items": prompts } })
    }

    #[test]
    fn every_projection_target_exists_in_agent_wiring_targets() {
        let wiring_ids: Vec<&str> = super::super::agent_wiring::TARGETS
            .iter()
            .map(|spec| spec.id)
            .collect();
        for (id, _) in PROJECTION_TARGETS {
            assert!(
                wiring_ids.contains(id),
                "投影目标 {id} 不在 agent_wiring::TARGETS 中"
            );
        }
        assert!(target_prompt_path("unknown", Path::new("/tmp")).is_err());
    }

    #[test]
    fn apply_to_empty_file_creates_block_and_appends_after_user_content() {
        let created = apply_managed_block("", "p1", "第一行\n第二行").unwrap();
        assert!(created.contains("<!-- buddy-switch:prompt:begin p1 -->"));
        assert!(created.contains("第一行\n第二行"));
        assert!(created.ends_with('\n'));

        let appended = apply_managed_block("# 用户自己的规则\n\n保持简洁\n", "p1", "块内容").unwrap();
        assert!(appended.starts_with("# 用户自己的规则\n\n保持简洁\n"));
        assert!(appended.contains("块内容"));
    }

    #[test]
    fn update_replaces_only_managed_block() {
        let before = "# 手写\n\n<!-- buddy-switch:prompt:begin p1 -->\n旧内容\n<!-- buddy-switch:prompt:end p1 -->\n\n尾部手写\n";
        let after = apply_managed_block(before, "p1", "新内容").unwrap();
        assert!(after.contains("# 手写"));
        assert!(after.contains("尾部手写"));
        assert!(after.contains("新内容"));
        assert!(!after.contains("旧内容"));
    }

    #[test]
    fn incomplete_marker_is_refused() {
        let broken = "<!-- buddy-switch:prompt:begin p1 -->\n半截\n";
        assert!(apply_managed_block(broken, "p1", "x").is_err());
        assert!(remove_managed_block(broken, "p1").is_err());
    }

    #[test]
    fn project_creates_updates_and_preserves_user_content() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let store = dir.path().join("store");
        let claude_file = target_prompt_path("claude-code", &home).unwrap();
        std::fs::create_dir_all(claude_file.parent().unwrap()).unwrap();
        std::fs::write(&claude_file, "# 用户手写内容\n").unwrap();

        let policies = policies_with(serde_json::json!([
            { "id": "p1", "name": "规则一", "content": "规则一正文", "enabled": true, "targets": ["claude-code", "codex"] },
            { "id": "p2", "name": "未指定目标", "content": "不投影", "enabled": true }
        ]));
        let report = project_policies_in(&policies, &home, &store);
        assert!(report.issues.is_empty(), "{:?}", report.issues);
        assert_eq!(report.applied.len(), 2, "{:?}", report.applied);

        let claude_text = std::fs::read_to_string(&claude_file).unwrap();
        assert!(claude_text.starts_with("# 用户手写内容\n"));
        assert!(claude_text.contains("规则一正文"));
        let codex_file = target_prompt_path("codex", &home).unwrap();
        assert!(std::fs::read_to_string(&codex_file).unwrap().contains("规则一正文"));
        // 未指定目标的提示词不得碰任何文件：只有两个目标被创建。
        assert!(!report
            .applied
            .iter()
            .any(|file| file.target_id == "gemini"));

        // 再次投影同一策略：内容不变 ⇒ 全部 unchanged（不进 applied）。
        let again = project_policies_in(&policies, &home, &store);
        assert!(again.applied.is_empty(), "{:?}", again.applied);

        // 改正文后更新：只替换托管块，用户手写内容保留，且留下 .bak。
        let updated = policies_with(serde_json::json!([
            { "id": "p1", "name": "规则一", "content": "规则一正文 v2", "enabled": true, "targets": ["claude-code", "codex"] }
        ]));
        let report = project_policies_in(&updated, &home, &store);
        assert_eq!(report.applied.len(), 2);
        let claude_text = std::fs::read_to_string(&claude_file).unwrap();
        assert!(claude_text.contains("# 用户手写内容"));
        assert!(claude_text.contains("规则一正文 v2"));
        assert!(!claude_text.contains("规则一正文\n"));
        assert!(crate::modules::lastgood::bak_path(&claude_file).exists());

        // 停用：托管块被摘除，别的目标文件不再包含该块。
        let disabled = policies_with(serde_json::json!([
            { "id": "p1", "name": "规则一", "content": "规则一正文 v2", "enabled": false, "targets": ["claude-code", "codex"] }
        ]));
        let report = project_policies_in(&disabled, &home, &store);
        assert_eq!(report.applied.len(), 2);
        assert!(report.applied.iter().all(|file| file.action == "cleared"));
        let claude_text = std::fs::read_to_string(&claude_file).unwrap();
        assert!(claude_text.contains("# 用户手写内容"));
        assert!(!claude_text.contains("buddy-switch:prompt"));
    }

    #[test]
    fn external_edit_inside_block_creates_drift_backup() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let store = dir.path().join("store");
        let policies = policies_with(serde_json::json!([
            { "id": "p1", "name": "规则", "content": "初版", "enabled": true, "targets": ["claude-code"] }
        ]));
        project_policies_in(&policies, &home, &store);
        let file = target_prompt_path("claude-code", &home).unwrap();
        // 模拟用户在编辑器里手改托管块内文字。
        let hand_edited = std::fs::read_to_string(&file)
            .unwrap()
            .replace("初版", "初版（我手改过）");
        std::fs::write(&file, hand_edited).unwrap();

        let updated = policies_with(serde_json::json!([
            { "id": "p1", "name": "规则", "content": "二版", "enabled": true, "targets": ["claude-code"] }
        ]));
        let report = project_policies_in(&updated, &home, &store);
        assert_eq!(report.applied.len(), 1);
        let drift_backup = report.applied[0]
            .drift_backup
            .as_ref()
            .expect("外部手改应生成漂移备份");
        let drift_text = std::fs::read_to_string(drift_backup).unwrap();
        assert!(drift_text.contains("我手改过"), "漂移备份应保留用户手改版本");
        assert!(std::fs::read_to_string(&file).unwrap().contains("二版"));
    }

    #[test]
    fn marker_in_content_is_rejected_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let store = dir.path().join("store");
        let policies = policies_with(serde_json::json!([
            { "id": "p1", "name": "坏内容", "content": "x <!-- buddy-switch:prompt:end p1 --> y", "enabled": true, "targets": ["claude-code"] }
        ]));
        let report = project_policies_in(&policies, &home, &store);
        assert_eq!(report.applied.len(), 0);
        assert_eq!(report.issues.len(), 1);
        let file = target_prompt_path("claude-code", &home).unwrap();
        assert!(!file.exists());
    }

    #[test]
    fn unknown_target_is_reported_as_issue() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let store = dir.path().join("store");
        let policies = policies_with(serde_json::json!([
            { "id": "p1", "name": "未知", "content": "x", "enabled": true, "targets": ["no-such-agent"] }
        ]));
        let report = project_policies_in(&policies, &home, &store);
        assert_eq!(report.issues.len(), 1);
        assert!(report.issues[0].message.contains("no-such-agent"));
    }
}
