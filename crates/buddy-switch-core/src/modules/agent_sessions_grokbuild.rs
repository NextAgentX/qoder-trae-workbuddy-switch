//! Grok Build 会话扫描（移植自 cc-switch providers/grokbuild.rs，2026-12 口径）。
//!
//! ## 落盘
//! - 会话目录：`~/.grok/sessions/<session-id>/` 与 `~/.grok/archived_sessions/<session-id>/`；
//! - 元数据：同目录 `summary.json`（`info.id` / `info.cwd` / `generated_title` /
//!   `session_summary` / `created_at` / `last_active_at`）；
//! - 消息转录：同目录 `chat_history.jsonl`，记录 `{type, role, content, tool_calls,
//!   tool_call_id/call_id, timestamp/ts, model}`。
//!
//! ## 取舍
//! - 会话页删除按 cc-switch 口径整目录移除（限扫描根内）；无稳定 CLI resume 契约，不伪造命令。
//! - 仅识别 `chat_history.jsonl`；无历史转录的 summary 会话本轮不纳入列表（诚实标注）。

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::{for_each_jsonl, parse_ts, extra_common::*};

pub(crate) const PROVIDER_ID: &str = "grokbuild";
pub(crate) const LABEL: &str = "Grok Build";

/// Grok 扫描根：`~/.grok/sessions` 与 `~/.grok/archived_sessions`。
pub(crate) fn roots(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".grok").join("sessions"),
        home.join(".grok").join("archived_sessions"),
    ]
}

fn session_dir(history: &Path) -> Option<&Path> {
    history.parent()
}

fn read_summary(history: &Path) -> Option<Value> {
    let dir = session_dir(history)?;
    let path = dir.join("summary.json");
    let text = std::fs::read_to_string(&path).ok()?;
    serde_json::from_str::<Value>(&text).ok()
}

fn summary_field<'a>(summary: Option<&'a Value>, keys: &[&str]) -> Option<&'a str> {
    let summary = summary?;
    for key in keys {
        if let Some(value) = summary.get(*key).and_then(Value::as_str) {
            return Some(value);
        }
    }
    let info = summary.get("info")?;
    for key in keys {
        if let Some(value) = info.get(*key).and_then(Value::as_str) {
            return Some(value);
        }
    }
    None
}

fn session_id_from_history(history: &Path) -> String {
    session_dir(history)
        .and_then(|d| d.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string()
}

/// 扫描单个 Grok Build 会话文件；无有效记录返回 None。
pub(crate) fn scan_file(path: &Path) -> Option<Value> {
    let summary = read_summary(path);
    let mut message_count = 0u32;
    let mut first_user: Option<String> = None;
    let mut last_text: Option<String> = None;
    let mut model: Option<String> = None;
    let mut created_at: Option<i64> = None;
    let mut last_active_at: Option<i64> = None;
    let project_dir = summary_field(summary.as_ref(), &["cwd"]).map(str::to_string);
    let title = summary_field(summary.as_ref(), &["generated_title"]).and_then(title_of);

    let _ = for_each_jsonl(path, |record| {
        let role = record.get("role").and_then(Value::as_str);
        let kind = record.get("type").and_then(Value::as_str);
        let role = match role {
            Some(r) => r,
            None => match kind {
                Some("user") => "user",
                Some("assistant") => "assistant",
                Some("tool") => "tool",
                Some("system") => "system",
                _ => return,
            },
        };
        if role != "user" && role != "assistant" && role != "tool" && role != "system" {
            return;
        }
        message_count += 1;
        let text = content_text(record.get("content"));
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
                .map(str::to_string);
        }
        let ts = parse_ts(record.get("timestamp").unwrap_or(&Value::Null))
            .or_else(|| parse_ts(record.get("ts").unwrap_or(&Value::Null)));
        if let Some(ts) = ts {
            created_at = Some(created_at.map_or(ts, |old| old.min(ts)));
            last_active_at = Some(last_active_at.map_or(ts, |old| old.max(ts)));
        }
    });

    // summary.json 自带时间戳时并入列表索引。
    if let Some(summary) = summary.as_ref() {
        if created_at.is_none() {
            created_at = parse_ts(summary.get("created_at").unwrap_or(&Value::Null));
        }
        last_active_at = last_active_at
            .or_else(|| parse_ts(summary.get("last_active_at").unwrap_or(&Value::Null)))
            .or_else(|| parse_ts(summary.get("updated_at").unwrap_or(&Value::Null)));
    }

    if message_count == 0 && summary.is_none() {
        return None;
    }

    let title = title.or_else(|| first_user.and_then(|s| title_of(&s)));
    let summary_text = summary_field(summary.as_ref(), &["session_summary"])
        .and_then(summary_of)
        .or_else(|| last_text.as_deref().and_then(summary_of));

    let mut meta = Map::new();
    meta.insert("providerId".into(), json!(PROVIDER_ID));
    meta.insert("sessionId".into(), json!(session_id_from_history(path)));
    if let Some(title) = title {
        meta.insert("title".into(), json!(title));
    }
    if let Some(summary_text) = summary_text {
        meta.insert("summary".into(), json!(summary_text));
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

/// 读取 Grok Build 会话消息，归一化为简化 blocks。
pub(crate) fn parse_messages(path: &Path) -> Result<(Vec<Value>, Option<Value>), String> {
    let mut messages: Vec<Value> = Vec::new();
    let mut session_model: Option<String> = None;
    let mut turn = 0u32;

    let _ = for_each_jsonl(path, |record| {
        let kind = record.get("type").and_then(Value::as_str);
        let role = match record.get("role").and_then(Value::as_str) {
            Some(r) => r,
            None => match kind {
                Some("user") => "user",
                Some("assistant") => "assistant",
                Some("tool") => "tool",
                Some("system") => "system",
                _ => return,
            },
        };
        if role != "user" && role != "assistant" {
            return;
        }
        let ts = parse_ts(record.get("timestamp").unwrap_or(&Value::Null))
            .or_else(|| parse_ts(record.get("ts").unwrap_or(&Value::Null)));
        let id = record.get("id").and_then(Value::as_str).map(str::to_string);

        let mut blocks: Vec<Value> = Vec::new();
        if let Some(content) = record.get("content") {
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
        if let Some(calls) = record.get("tool_calls").and_then(Value::as_array) {
            for call in calls {
                blocks.push(tool_call_block(
                    call.get("id").and_then(Value::as_str),
                    call.get("name").and_then(Value::as_str),
                    call.get("arguments").or_else(|| call.get("input")),
                ));
            }
        }
        if kind == Some("tool") {
            let call_id = record
                .get("tool_call_id")
                .and_then(Value::as_str)
                .or_else(|| record.get("call_id").and_then(Value::as_str));
            let text = content_text(record.get("output").or_else(|| record.get("content")));
            blocks.push(tool_result_block(call_id, &text, false));
        }

        if blocks.is_empty() {
            return;
        }
        if role == "user" {
            turn += 1;
        }
        let model = record.get("model").and_then(Value::as_str).map(str::to_string);
        if model.is_some() {
            session_model = model.clone();
        }
        let tokens = tokens_meta(record.get("usage"));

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
        "sessionId": session_id_from_history(path),
        "model": session_model,
    });
    Ok((messages, Some(meta)))
}

/// 删除：整会话目录移除（限扫描根内）；目录不存在视为成功。
pub(crate) fn delete_handler(payload: &Value, home: &Path) -> Result<Value, String> {
    let source_path = payload
        .get("sourcePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "缺少 sourcePath".to_string())?;
    let history = PathBuf::from(source_path);
    let Some(dir) = session_dir(&history) else {
        return Ok(json!({ "success": false, "error": "无法定位 Grok Build 会话目录" }));
    };
    let roots = roots(home);
    let Ok(canon) = std::fs::canonicalize(dir) else {
        return Ok(json!({ "success": false, "error": "会话目录不存在或不可读" }));
    };
    let inside = roots.iter().any(|root| {
        std::fs::canonicalize(root)
            .map(|r| canon.starts_with(r))
            .unwrap_or(false)
    });
    if !inside {
        return Ok(json!({ "success": false, "error": "会话目录不在扫描根内，已拒绝删除" }));
    }
    match std::fs::remove_dir_all(&canon) {
        Ok(_) => Ok(json!({ "success": true })),
        Err(e) => Ok(json!({ "success": false, "error": format!("删除 Grok Build 会话目录失败：{e}") })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_session(dir: &Path, session: &str, summary: Option<&str>, history: &str) -> PathBuf {
        let path = dir.join(".grok").join("sessions").join(session).join("chat_history.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        if let Some(summary) = summary {
            fs::write(path.parent().unwrap().join("summary.json"), summary).unwrap();
        }
        fs::write(&path, history).unwrap();
        path
    }

    #[test]
    fn scan_reads_summary_and_history() {
        let dir = tempdir().unwrap();
        let summary = r#"{"info":{"id":"sess-1","cwd":"/proj/demo"},"generated_title":"Grok 标题","session_summary":"Grok 摘要","created_at":"2026-03-06T10:00:00Z","last_active_at":"2026-03-06T10:02:00Z"}"#;
        let history = [
            r#"{"role":"user","content":"设计一下接口","timestamp":"2026-03-06T10:00:00Z"}"#,
            r#"{"role":"assistant","content":[{"type":"text","text":"好的"}],"model":"grok-4","usage":{"input":12,"output":4}}"#,
        ]
        .join("\n");
        let path = write_session(dir.path(), "sess-1", Some(summary), &history);

        let meta = scan_file(&path).expect("应解析");
        assert_eq!(meta["providerId"], "grokbuild");
        assert_eq!(meta["sessionId"], "sess-1");
        assert_eq!(meta["title"], "Grok 标题");
        assert_eq!(meta["summary"], "Grok 摘要");
        assert_eq!(meta["projectDir"], "/proj/demo");
        assert_eq!(meta["messageCount"], 2);
        assert_eq!(meta["model"], "grok-4");

        let (messages, detail) = parse_messages(&path).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1]["meta"]["model"], "grok-4");
        assert_eq!(messages[1]["meta"]["tokens"]["outputTokens"], 4);
        assert_eq!(detail.unwrap()["sessionId"], "sess-1");
    }

    #[test]
    fn delete_removes_session_dir_within_root() {
        let dir = tempdir().unwrap();
        let path = write_session(dir.path(), "sess-2", None, r#"{"role":"user","content":"hi"}"#);
        let result = delete_handler(&json!({ "sourcePath": path.to_string_lossy() }), dir.path()).unwrap();
        assert_eq!(result["success"], true);
        assert!(!path.exists());
    }
}
