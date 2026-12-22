//! GitHub Copilot CLI 会话扫描（移植自 cc-switch providers/copilot.rs，2026-12 口径）。
//!
//! ## 落盘
//! - 会话目录：`~/.copilot/session-state/<session-id>/`；
//! - 事件转录：`events.jsonl`；同级 `workspace.yaml` 记录 `cwd` / `name` / `summary` /
//!   `created_at` / `updated_at`（无 serde_yaml 依赖，这里做 key: value 行级轻量解析）。
//!
//! ## 取舍
//! - 删除固定拒绝（cc-switch 口径：会话由 Copilot CLI 自己管理，外部删除会破坏其索引）。
//! - 无稳定 CLI resume 契约，不伪造续跑命令；本机无数据时路径扫描正确、列表为空。

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::{for_each_jsonl, parse_ts, extra_common::*};

pub(crate) const PROVIDER_ID: &str = "copilot";
pub(crate) const LABEL: &str = "Copilot CLI";

/// Copilot 扫描根：`~/.copilot/session-state`。
pub(crate) fn roots(home: &Path) -> Vec<PathBuf> {
    vec![home.join(".copilot").join("session-state")]
}

/// 轻量解析 `workspace.yaml`（仅 `key: value` 标量行；嵌套 / 列表忽略）。
fn parse_workspace_yaml(path: &Path) -> Map<String, Value> {
    let mut out = Map::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return out;
    };
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim().trim_matches('"').trim_matches('\'');
        if key.is_empty() || value.is_empty() {
            continue;
        }
        out.insert(key.to_string(), json!(value));
    }
    out
}

fn session_id_from_path(events: &Path) -> String {
    events
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string()
}

fn record_role(record: &Value) -> Option<&str> {
    let message = record.get("message")?;
    message.get("role").and_then(Value::as_str)
}

/// 扫描单个 Copilot 会话文件；无有效记录返回 None。
pub(crate) fn scan_file(path: &Path) -> Option<Value> {
    let yaml = path
        .parent()
        .map(|p| p.join("workspace.yaml"))
        .as_ref()
        .map(|p| parse_workspace_yaml(p))
        .unwrap_or_default();

    let mut message_count = 0u32;
    let mut first_user: Option<String> = None;
    let mut last_text: Option<String> = None;
    let mut model: Option<String> = None;
    let mut created_at: Option<i64> = None;
    let mut last_active_at: Option<i64> = None;
    let mut project_dir = yaml.get("cwd").and_then(Value::as_str).map(str::to_string);
    let mut title = yaml.get("name").and_then(Value::as_str).and_then(title_of);
    let summary = yaml.get("summary").and_then(Value::as_str).and_then(summary_of);

    let _ = for_each_jsonl(path, |record| {
        match record.get("type").and_then(Value::as_str) {
            Some("session.start") => {
                if project_dir.is_none() {
                    project_dir = record.get("cwd").and_then(Value::as_str).map(str::to_string);
                }
                if title.is_none() {
                    title = record.get("title").and_then(Value::as_str).and_then(title_of);
                }
            }
            Some("user.message") | Some("assistant.message") => {
                let Some(role) = record_role(record) else {
                    return;
                };
                if role != "user" && role != "assistant" {
                    return;
                }
                message_count += 1;
                let text = content_text(record.get("message").and_then(|m| m.get("content")));
                if !text.trim().is_empty() {
                    if role == "user" && first_user.is_none() {
                        first_user = Some(text.trim().to_string());
                    }
                    last_text = Some(text.trim().to_string());
                }
                if model.is_none() {
                    model = record
                        .get("model")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| record_model_from_message(record));
                }
                let ts = parse_ts(record.get("timestamp").unwrap_or(&Value::Null));
                if let Some(ts) = ts {
                    created_at = Some(created_at.map_or(ts, |old| old.min(ts)));
                    last_active_at = Some(last_active_at.map_or(ts, |old| old.max(ts)));
                }
            }
            _ => {}
        }
    });

    // 无正文且无 workspace.yaml 时，仍允许退回 `session.start` 头记录（标题 / 工作目录）；
    // 连头记录都解析不出字段才判空。
    if message_count == 0 && yaml.is_empty() && project_dir.is_none() && title.is_none() {
        return None;
    }

    let session_id = session_id_from_path(path);
    let title = title.or_else(|| first_user.and_then(|s| title_of(&s)));
    let summary = summary.or_else(|| last_text.as_deref().and_then(summary_of));

    let mut meta = Map::new();
    meta.insert("providerId".into(), json!(PROVIDER_ID));
    meta.insert("sessionId".into(), json!(session_id));
    if let Some(title) = title {
        meta.insert("title".into(), json!(title));
    }
    if let Some(summary) = summary {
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

fn record_model_from_message(record: &Value) -> Option<String> {
    record
        .get("message")
        .and_then(|m| m.get("model"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// 读取 Copilot 会话消息，归一化为简化 blocks。
pub(crate) fn parse_messages(path: &Path) -> Result<(Vec<Value>, Option<Value>), String> {
    let mut messages: Vec<Value> = Vec::new();
    let mut session_model: Option<String> = None;
    let mut turn = 0u32;

    let _ = for_each_jsonl(path, |record| {
        let kind = record.get("type").and_then(Value::as_str);
        let role = match kind {
            Some("user.message") | Some("assistant.message") => record_role(record),
            _ => None,
        };
        let Some(role) = role else {
            return;
        };
        if role != "user" && role != "assistant" {
            return;
        }
        let message = record.get("message");
        let ts = parse_ts(record.get("timestamp").unwrap_or(&Value::Null));
        let id = record.get("id").and_then(Value::as_str).map(str::to_string);

        let mut blocks: Vec<Value> = Vec::new();
        if let Some(content) = message.and_then(|m| m.get("content")) {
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
                            Some("thinking") => {
                                let t = part
                                    .get("thinking")
                                    .and_then(Value::as_str)
                                    .or_else(|| part.get("text").and_then(Value::as_str))
                                    .unwrap_or("");
                                if let Some(b) = thinking_block(t) {
                                    blocks.push(b);
                                }
                            }
                            Some("tool_call") => {
                                blocks.push(tool_call_block(
                                    part.get("id").and_then(Value::as_str),
                                    part.get("name").and_then(Value::as_str),
                                    part.get("input"),
                                ));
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

        // tool.execution_complete 投影为 tool_result（按 toolCallId 配对）。
        if kind == Some("tool.execution_complete") {
            let call_id = record.get("toolCallId").and_then(Value::as_str);
            let text = content_text(record.get("output"));
            let is_error = record
                .get("status")
                .and_then(Value::as_str)
                .map(|s| s == "error")
                .unwrap_or(false);
            blocks.push(tool_result_block(call_id, &text, is_error));
        }

        if blocks.is_empty() {
            return;
        }
        if role == "user" {
            turn += 1;
        }
        let model = record
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| record_model_from_message(record));
        if model.is_some() {
            session_model = model.clone();
        }
        let tokens = tokens_meta(message.and_then(|m| m.get("usage")));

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
        if let Some(meta) = message_meta(model.as_deref(), tokens.as_ref()) {
            msg.insert("meta".into(), meta);
        }
        messages.push(Value::Object(msg));
    });

    let meta = json!({
        "providerId": PROVIDER_ID,
        "sessionId": session_id_from_path(path),
        "model": session_model,
    });
    Ok((messages, Some(meta)))
}

/// Copilot 会话由 CLI 自管，会话页固定拒绝删除。
pub(crate) fn delete_handler(_payload: &Value, _home: &Path) -> Result<Value, String> {
    refuse_delete(
        "Copilot 会话由 GitHub Copilot CLI 自行管理，暂不支持在会话页删除；请在 Copilot CLI 内删除会话。",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_events(dir: &Path, session: &str, yaml: Option<&str>, events: &str) -> PathBuf {
        let path = dir.join("session-state").join(session).join("events.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        if let Some(yaml) = yaml {
            fs::write(path.parent().unwrap().join("workspace.yaml"), yaml).unwrap();
        }
        fs::write(&path, events).unwrap();
        path
    }

    #[test]
    fn scan_reads_yaml_and_events() {
        let dir = tempdir().unwrap();
        let yaml = "cwd: /proj/demo\nname: YAML 标题\nsummary: YAML 摘要\ncreated_at: 2026-03-06T10:00:00Z\nupdated_at: 2026-03-06T10:02:00Z\n";
        let events = [
            r#"{"type":"user.message","message":{"role":"user","content":"看下 CI"}}"#,
            r#"{"type":"assistant.message","message":{"role":"assistant","content":[{"type":"text","text":"收到"}],"usage":{"input":8,"output":3}}}"#,
        ]
        .join("\n");
        let path = write_events(dir.path(), "sess-1", Some(yaml), &events);

        let meta = scan_file(&path).expect("应解析出会话");
        assert_eq!(meta["providerId"], "copilot");
        assert_eq!(meta["sessionId"], "sess-1");
        assert_eq!(meta["title"], "YAML 标题");
        assert_eq!(meta["projectDir"], "/proj/demo");
        assert_eq!(meta["messageCount"], 2);

        let (messages, _) = parse_messages(&path).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1]["blocks"][0]["type"], "text");
        assert_eq!(messages[1]["meta"]["tokens"]["inputTokens"], 8);
    }

    #[test]
    fn scan_falls_back_to_session_start() {
        let dir = tempdir().unwrap();
        let events = r#"{"type":"session.start","id":"sess-2","cwd":"/proj/other","title":"起始标题"}"#;
        let path = write_events(dir.path(), "sess-2", None, events);
        let meta = scan_file(&path).expect("应解析");
        assert_eq!(meta["title"], "起始标题");
        assert_eq!(meta["projectDir"], "/proj/other");
    }

    #[test]
    fn delete_is_refused() {
        let result = delete_handler(&json!({"sourcePath":"x"}), Path::new("/")).unwrap();
        assert_eq!(result["success"], false);
        assert!(result["error"].as_str().unwrap().contains("Copilot"));
    }
}
