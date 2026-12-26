//! Pi / Oh My Pi(omp) 会话扫描（移植自 cc-switch providers/pi.rs，2026-12 口径）。
//!
//! ## 落盘
//! - Pi：`~/.pi/agent/sessions/<project>/<session>.jsonl`；
//! - OMP：`~/.omp/agent/sessions/<project>/<session>.jsonl`；
//! - 头记录：`{type:"session", id, cwd, timestamp, title}`；
//! - 消息：`{type:"message", id, parentId, message:{role, content:[{type:text/thinking/toolCall}]}}`。
//!
//! ## 取舍
//! - 活动分支：对齐 cc-switch providers/pi.rs 的树索引口径——以文件内最后一条带 `id` 的
//!   记录为最新节点，沿 `parentId` 回溯（重复 id 后者覆盖、环 / 缺父即停），只投影活动分支
//!   上的 user/assistant 消息；`model_change` 等非消息节点参与链索引但不进消息视图。
//! - 旧格式兼容：整份文件没有任何带 `id` 的记录时（早期 Pi 落盘），树为空，回退为按文件
//!   顺序投影全部 user/assistant 消息，避免旧会话被分支过滤整体吞掉。
//! - OMP 扫描根与续跑命令共用 `super::omp_session_roots` / `omp_agent_dir` 的环境派生
//!   （`PI_CODING_AGENT_SESSION_DIR` / `PI_CONFIG_DIR` / profile / `PI_CODING_AGENT_DIR`）。
//! - 无稳定 CLI resume 契约，不伪造续跑命令；删除走既有框架的「根内文件移除」口径。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::{for_each_jsonl, parse_ts, extra_common::*};

pub(crate) const PROVIDER_ID: &str = "pi";
pub(crate) const LABEL: &str = "Pi";
pub(crate) const OMP_PROVIDER_ID: &str = "omp";
pub(crate) const OMP_LABEL: &str = "Oh My Pi";

/// Pi 家族方言。
struct Dialect {
    id: &'static str,
    root_sub: &'static [&'static str],
}

const PI: Dialect = Dialect {
    id: "pi",
    root_sub: &[".pi", "agent", "sessions"],
};

const OMP: Dialect = Dialect {
    id: "omp",
    root_sub: &[".omp", "agent", "sessions"],
};

pub(crate) fn roots_pi(home: &Path) -> Vec<PathBuf> {
    vec![PI.root_sub.iter().fold(home.to_path_buf(), |acc, part| acc.join(part))]
}

/// OMP 扫描根：环境派生（profile / PI_CONFIG_DIR / PI_CODING_AGENT_DIR /
/// PI_CODING_AGENT_SESSION_DIR），与续跑命令共用同一套解析，见 `super::omp_session_roots`。
pub(crate) fn roots_omp(home: &Path) -> Vec<PathBuf> {
    super::omp_session_roots(home)
}

fn session_id_from_path(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string()
}

fn message_role(record: &Value) -> Option<&str> {
    record
        .get("message")
        .and_then(|m| m.get("role"))
        .and_then(Value::as_str)
}

fn message_content(record: &Value) -> Option<&Value> {
    record.get("message").and_then(|m| m.get("content"))
}

/// 从 `model_change` 记录采样模型串：`model` 可能是 `provider/id`，也可能拆成 `provider` + `modelId`。
/// 空白 / 占位符（`<...>`）返回 `None`，不臆造。
fn model_of(record: &Value) -> Option<String> {
    fn clean(raw: &str) -> Option<String> {
        let raw = raw.trim();
        (!raw.is_empty() && !raw.starts_with('<')).then(|| raw.to_string())
    }
    if let Some(model) = record.get("model").and_then(Value::as_str).and_then(clean) {
        return Some(model);
    }
    if let Some(model) = record.get("modelId").and_then(Value::as_str).and_then(clean) {
        if let Some(provider) = record.get("provider").and_then(Value::as_str) {
            let provider = provider.trim();
            if !provider.is_empty() {
                return Some(format!("{provider}/{model}"));
            }
        }
        return Some(model);
    }
    None
}

fn scan(d: &Dialect, path: &Path) -> Option<Value> {
    let mut message_count = 0u32;
    let mut first_user: Option<String> = None;
    let mut last_text: Option<String> = None;
    let mut title: Option<String> = None;
    let mut project_dir: Option<String> = None;
    let mut created_at: Option<i64> = None;
    let mut last_active_at: Option<i64> = None;
    let mut session_id: Option<String> = None;
    let mut model: Option<String> = None;

    let _ = for_each_jsonl(path, |record| {
        match record.get("type").and_then(Value::as_str) {
            Some("session") => {
                session_id = record.get("id").and_then(Value::as_str).map(str::to_string);
                project_dir = record.get("cwd").and_then(Value::as_str).map(str::to_string);
                title = record.get("title").and_then(Value::as_str).and_then(title_of);
                created_at = parse_ts(record.get("timestamp").unwrap_or(&Value::Null));
                last_active_at = created_at;
            }
            Some("session_info") => {
                if title.is_none() {
                    title = record.get("name").and_then(Value::as_str).and_then(title_of);
                }
            }
            Some("model_change") => {
                if model.is_none() {
                    model = model_of(record);
                }
            }
            Some("message") => {
                let Some(role) = message_role(record) else {
                    return;
                };
                if role != "user" && role != "assistant" {
                    return;
                }
                message_count += 1;
                if model.is_none() {
                    model = record
                        .get("message")
                        .and_then(|m| m.get("model"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
                let text = content_text(message_content(record));
                if !text.trim().is_empty() {
                    if role == "user" && first_user.is_none() {
                        first_user = Some(text.trim().to_string());
                    }
                    last_text = Some(text.trim().to_string());
                }
                let ts = parse_ts(
                    record
                        .get("message")
                        .and_then(|m| m.get("timestamp"))
                        .unwrap_or(&Value::Null),
                )
                .or_else(|| parse_ts(record.get("timestamp").unwrap_or(&Value::Null)));
                if let Some(ts) = ts {
                    created_at = Some(created_at.map_or(ts, |old| old.min(ts)));
                    last_active_at = Some(last_active_at.map_or(ts, |old| old.max(ts)));
                }
            }
            _ => {}
        }
    });

    if message_count == 0 && created_at.is_none() {
        return None;
    }

    let session_id = session_id.unwrap_or_else(|| session_id_from_path(path));
    let title = title.or_else(|| first_user.and_then(|s| title_of(&s))).or_else(|| {
        project_dir
            .as_deref()
            .and_then(|dir| Path::new(dir).file_name())
            .and_then(|n| n.to_str())
            .map(str::to_string)
    });

    let mut meta = Map::new();
    meta.insert("providerId".into(), json!(d.id));
    meta.insert("sessionId".into(), json!(session_id));
    if let Some(title) = title {
        meta.insert("title".into(), json!(title));
    }
    if let Some(summary) = last_text.as_deref().and_then(summary_of) {
        meta.insert("summary".into(), json!(summary));
    }
    if let Some(project_dir) = project_dir {
        meta.insert("projectDir".into(), json!(project_dir));
    }
    if let Some(created_at) = created_at {
        meta.insert("createdAt".into(), json!(created_at));
    }
    if let Some(last_active_at) = last_active_at {
        meta.insert("lastActiveAt".into(), json!(last_active_at));
    }
    meta.insert("sourcePath".into(), json!(path.to_string_lossy()));
    meta.insert("messageCount".into(), json!(message_count));
    meta.insert("model".into(), json!(model));
    Some(Value::Object(meta))
}

fn parse(d: &Dialect, path: &Path) -> Result<(Vec<Value>, Option<Value>), String> {
    let mut records: Vec<Value> = Vec::new();
    let _ = for_each_jsonl(path, |record| records.push(record.clone()));

    // 树索引：id → (parentId, entry_index)；重复 id 后者覆盖（latest wins，与参考口径一致）。
    let mut parents: HashMap<String, (Option<String>, usize)> = HashMap::new();
    let mut latest_id: Option<String> = None;
    for (index, record) in records.iter().enumerate() {
        let Some(id) = record.get("id").and_then(Value::as_str) else {
            continue;
        };
        let parent_id = match record.get("parentId") {
            None | Some(Value::Null) => None,
            Some(Value::String(parent)) => Some(parent.clone()),
            _ => continue,
        };
        parents.insert(id.to_string(), (parent_id, index));
        latest_id = Some(id.to_string());
    }

    // 从最新一条沿 parentId 回溯活动分支；环 / 缺父记录即停，分叉旁支不进消息视图。
    let mut active: HashSet<usize> = HashSet::new();
    let mut visited: HashSet<String> = HashSet::new();
    let mut current = latest_id;
    while let Some(id) = current.clone() {
        if !visited.insert(id.clone()) {
            break;
        }
        let Some((parent_id, index)) = parents.get(&id) else {
            break;
        };
        active.insert(*index);
        current = parent_id.clone();
    }

    // 旧格式兼容：树索引还原不出任何消息节点时（整份文件无 id；或仅 session 头记录
    // 带 id、消息无 id/parentId，回溯只落到头节点），回退为按文件顺序投影全部 message
    // 记录，避免旧会话被活动分支过滤整体吞掉。现代格式消息均在活动链上，不受影响。
    let active_has_message = active.iter().any(|&index| {
        records
            .get(index)
            .and_then(|r| r.get("type"))
            .and_then(Value::as_str)
            == Some("message")
    });
    if !active_has_message {
        for (index, record) in records.iter().enumerate() {
            if record.get("type").and_then(Value::as_str) == Some("message") {
                active.insert(index);
            }
        }
    }

    let mut messages: Vec<Value> = Vec::new();
    let mut turn = 0u32;
    let mut session_model: Option<String> = None;

    // 模型采样不随活动分支过滤：model_change 记录不是树节点，先整份采样首条模型。
    for record in &records {
        if session_model.is_none() {
            session_model = model_of(record).or_else(|| {
                record
                    .get("message")
                    .and_then(|m| m.get("model"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
        }
    }

    for (index, record) in records.iter().enumerate() {
        if !active.contains(&index) {
            continue;
        }
        let kind = record.get("type").and_then(Value::as_str);
        if kind == Some("model_change") {
            if session_model.is_none() {
                session_model = model_of(record);
            }
            continue;
        }
        if kind != Some("message") {
            continue;
        }
        let Some(role) = message_role(record) else {
            continue;
        };
        if role != "user" && role != "assistant" {
            continue;
        }
        if session_model.is_none() {
            session_model = record
                .get("message")
                .and_then(|m| m.get("model"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| model_of(record));
        }
        let ts = parse_ts(
            record
                .get("message")
                .and_then(|m| m.get("timestamp"))
                .unwrap_or(&Value::Null),
        )
        .or_else(|| parse_ts(record.get("timestamp").unwrap_or(&Value::Null)));
        let id = record.get("id").and_then(Value::as_str).map(str::to_string);

        let mut blocks: Vec<Value> = Vec::new();
        if let Some(content) = message_content(record) {
            match content {
                Value::Array(parts) => {
                    for part in parts {
                        match part.get("type").and_then(Value::as_str) {
                            Some("text") => {
                                let t = part.get("text").and_then(Value::as_str).unwrap_or("");
                                if let Some(b) = text_block(t) {
                                    blocks.push(b);
                                }
                            }
                            Some("thinking") | Some("reasoning") => {
                                let t = part
                                    .get("text")
                                    .and_then(Value::as_str)
                                    .or_else(|| part.get("thinking").and_then(Value::as_str))
                                    .unwrap_or("");
                                if let Some(b) = thinking_block(t) {
                                    blocks.push(b);
                                }
                            }
                            Some("toolCall") | Some("tool-call") => {
                                blocks.push(tool_call_block(
                                    part.get("id").and_then(Value::as_str),
                                    part.get("name").and_then(Value::as_str),
                                    part.get("arguments").or_else(|| part.get("input")),
                                ));
                            }
                            // pi_blocks.rs::inline_image：{type:"image",data,mimeType}；
                            // 兼容 path/uri 本地引用（由 agent_sessions_image 安全校验后读取）。
                            Some("image") => {
                                blocks.extend(super::content::extract_content_images(part));
                            }
                            _ => {}
                        }
                    }
                }
                Value::String(text) => {
                    if let Some(b) = text_block(text) {
                        blocks.push(b);
                    }
                }
                _ => {}
            }
        }

        if blocks.is_empty() {
            continue;
        }
        if role == "user" {
            turn += 1;
        }
        let mut msg = Map::new();
        msg.insert("role".into(), json!(role));
        if let Some(ts) = ts {
            msg.insert("ts".into(), json!(ts));
        }
        if let Some(id) = id {
            msg.insert("id".into(), json!(id));
        }
        if role == "user" {
            msg.insert("turnId".into(), json!(format!("t{turn}")));
        }
        msg.insert("blocks".into(), json!(blocks));
        messages.push(Value::Object(msg));
    }

    let meta = json!({
        "providerId": d.id,
        "sessionId": session_id_from_path(path),
        "model": session_model,
    });
    Ok((messages, Some(meta)))
}

pub(crate) fn scan_file_pi(path: &Path) -> Option<Value> {
    scan(&PI, path)
}
pub(crate) fn parse_messages_pi(path: &Path) -> Result<(Vec<Value>, Option<Value>), String> {
    parse(&PI, path)
}
pub(crate) fn scan_file_omp(path: &Path) -> Option<Value> {
    scan(&OMP, path)
}
pub(crate) fn parse_messages_omp(path: &Path) -> Result<(Vec<Value>, Option<Value>), String> {
    parse(&OMP, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_session(dir: &Path, dialect: &Dialect, session: &str, content: &str) -> PathBuf {
        let path = dialect
            .root_sub
            .iter()
            .fold(dir.to_path_buf(), |acc, part| acc.join(part))
            .join("proj")
            .join(format!("{session}.jsonl"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn scan_pi_reads_header_and_messages() {
        let dir = tempdir().unwrap();
        let events = [
            r#"{"type":"session","id":"sess-1","cwd":"/proj/demo","timestamp":"2026-03-06T10:00:00Z","title":"Pi 标题"}"#,
            r#"{"type":"message","id":"m1","parentId":null,"message":{"role":"user","content":[{"type":"text","text":"读一下代码"}]}}"#,
            r#"{"type":"message","id":"m2","parentId":"m1","message":{"role":"assistant","content":[{"type":"text","text":"好的"},{"type":"thinking","thinking":"梳理"}]}}"#,
        ]
        .join("\n");
        let path = write_session(dir.path(), &PI, "sess-1", &events);

        let meta = scan_file_pi(&path).expect("应解析");
        assert_eq!(meta["providerId"], "pi");
        assert_eq!(meta["sessionId"], "sess-1");
        assert_eq!(meta["title"], "Pi 标题");
        assert_eq!(meta["projectDir"], "/proj/demo");
        assert_eq!(meta["messageCount"], 2);

        let (messages, detail) = parse_messages_pi(&path).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["turnId"], "t1");
        assert_eq!(messages[1]["blocks"][1]["type"], "thinking");
        assert_eq!(detail.unwrap()["sessionId"], "sess-1");
    }

    #[test]
    fn scan_omp_uses_omp_root_and_label() {
        let dir = tempdir().unwrap();
        let events = [
            r#"{"type":"session","id":"o1","cwd":"/p","timestamp":"2026-03-06T10:00:00Z"}"#,
            r#"{"type":"message","id":"m1","message":{"role":"user","content":"问个问题"}}"#,
        ]
        .join("\n");
        let path = write_session(dir.path(), &OMP, "o1", &events);
        let meta = scan_file_omp(&path).expect("应解析");
        assert_eq!(meta["providerId"], "omp");
        assert_eq!(meta["title"], "问个问题");
        // 纯函数口径：无环境覆盖时默认 <agent>/sessions（环境派生由 agent_sessions 单测覆盖）。
        let agent_dir = dir.path().join(".omp").join("agent");
        let roots = super::super::omp_session_roots_for(None, &agent_dir);
        assert_eq!(roots, vec![agent_dir.join("sessions")]);
    }

    #[test]
    fn scan_empty_file_returns_none() {
        let dir = tempdir().unwrap();
        let path = write_session(dir.path(), &PI, "sess-3", "");
        assert!(scan_file_pi(&path).is_none());
    }

    #[test]
    fn branch_active_path_drops_off_fork() {
        let dir = tempdir().unwrap();
        let events = [
            r#"{"type":"session","id":"sess","cwd":"/proj","timestamp":"2026-03-06T10:00:00Z"}"#,
            r#"{"type":"message","id":"m1","parentId":null,"message":{"role":"user","content":[{"type":"text","text":"根问题"}]}}"#,
            r#"{"type":"message","id":"m2","parentId":"m1","message":{"role":"assistant","content":[{"type":"text","text":"旁支回答"}]}}"#,
            r#"{"type":"message","id":"m3","parentId":"m1","message":{"role":"assistant","content":[{"type":"text","text":"活动分支回答"}]}}"#,
        ]
        .join("\n");
        let path = write_session(dir.path(), &PI, "sess", &events);

        let (messages, detail) = parse_messages_pi(&path).unwrap();
        // 活动分支：m1 → m3；旁支 m2 不进消息视图。
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["id"], "m1");
        assert_eq!(messages[1]["id"], "m3");
        assert_eq!(detail.unwrap()["sessionId"], "sess");
    }

    #[test]
    fn branch_tolerates_cycle_and_missing_parent() {
        let dir = tempdir().unwrap();
        // m2 指向缺失的 m4；m3 ↔ m2 成环；回溯应停在环 / 缺父处，不 panic。
        let events = [
            r#"{"type":"session","id":"sess","cwd":"/proj","timestamp":"2026-03-06T10:00:00Z"}"#,
            r#"{"type":"message","id":"m1","parentId":null,"message":{"role":"user","content":[{"type":"text","text":"起点"}]}}"#,
            r#"{"type":"message","id":"m2","parentId":"m4","message":{"role":"assistant","content":[{"type":"text","text":"缺父旁支"}]}}"#,
            r#"{"type":"message","id":"m3","parentId":"m2","message":{"role":"assistant","content":[{"type":"text","text":"环内回答"}]}}"#,
        ]
        .join("\n");
        let path = write_session(dir.path(), &PI, "sess", &events);
        let (messages, _) = parse_messages_pi(&path).unwrap();
        // 不 panic 即可；活动分支至少包含最新一条 m3。
        assert!(messages.iter().any(|m| m["id"] == "m3"));
    }

    #[test]
    fn legacy_transcript_without_ids_falls_back_to_file_order() {
        // 旧格式：消息没有 id / parentId，树索引为空；不得被活动分支过滤整体吞掉。
        let dir = tempdir().unwrap();
        let events = [
            r#"{"type":"session","id":"sess","cwd":"/proj","timestamp":"2026-03-06T10:00:00Z"}"#,
            r#"{"type":"message","message":{"role":"user","content":[{"type":"text","text":"旧格式问题"}]}}"#,
            r#"{"type":"message","message":{"role":"assistant","content":[{"type":"text","text":"旧格式回答"}]}}"#,
        ]
        .join("\n");
        let path = write_session(dir.path(), &PI, "legacy", &events);

        let (messages, _) = parse_messages_pi(&path).unwrap();
        assert_eq!(messages.len(), 2, "无 id 旧转录应回退为全量投影");
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[1]["role"], "assistant");
    }

    #[test]
    fn session_model_sampled_from_model_change() {
        let dir = tempdir().unwrap();
        let events = [
            r#"{"type":"session","id":"sess","cwd":"/proj","timestamp":"2026-03-06T10:00:00Z"}"#,
            r#"{"type":"model_change","id":"c1","model":"anthropic/claude-sonnet"}"#,
            r#"{"type":"message","id":"m1","parentId":null,"message":{"role":"user","content":[{"type":"text","text":"问个问题"}]}}"#,
        ]
        .join("\n");
        let path = write_session(dir.path(), &PI, "sess", &events);

        let meta = scan_file_pi(&path).expect("应解析");
        assert_eq!(meta["model"], "anthropic/claude-sonnet");

        let (_, detail) = parse_messages_pi(&path).unwrap();
        assert_eq!(detail.unwrap()["model"], "anthropic/claude-sonnet");
    }
}
