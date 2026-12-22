//! Kimi Code 会话扫描（移植自 cc-switch session_manager/providers/kimi.rs，2026-12 口径）。
//!
//! ## 落盘
//! - 会话目录：`~/.kimi-code/sessions/<workspace>/<session-id>/`；
//! - 元数据：`state.json`（或 `session-meta/state.json`），含 `title` / `lastPrompt` /
//!   `cwd`(`workDir` / `custom.cwd`) / `createdAt` / `updatedAt`；
//! - 消息转录：`agents/main/wire.jsonl`，事件为 `agent.message.appended` /
//!   `human.agent.message.appended` / `context.append_message`。
//!
//! ## 取舍
//! - 列表扫描只认 `wire.jsonl`；state.json 缺失时回退转录内字段，空转录诚实返回 None。
//! - 删除按 cc-switch 口径整目录移除（限扫描根内）；无稳定 CLI resume 契约，不伪造续跑命令。
//! - 本机无 Kimi 数据时路径扫描正确、列表为空。

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::{
    for_each_jsonl, parse_ts,
    extra_common::{
        content_text, message_meta, model_from_meta, summary_of, text_block, thinking_block,
        title_of, tokens_meta, tool_call_block,
    },
};

pub(crate) const PROVIDER_ID: &str = "kimi";
pub(crate) const LABEL: &str = "Kimi Code";

/// Kimi 扫描根：`~/.kimi-code/sessions`。
pub(crate) fn roots(home: &Path) -> Vec<PathBuf> {
    vec![home.join(".kimi-code").join("sessions")]
}

/// 从 wire.jsonl 路径反推会话目录（`.../<session>/agents/main/wire.jsonl`）。
fn session_dir(wire: &Path) -> Option<&Path> {
    let mut dir = wire.parent();
    for _ in 0..2 {
        dir = dir.and_then(Path::parent);
    }
    dir
}

fn read_state(wire: &Path) -> Option<Value> {
    let dir = session_dir(wire)?;
    for candidate in [dir.join("state.json"), dir.join("session-meta").join("state.json")] {
        if let Ok(text) = std::fs::read_to_string(&candidate) {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                return Some(value);
            }
        }
    }
    None
}

/// 解析 wire 单条记录的角色；非对话事件返回 None。
fn record_role(record: &Value) -> Option<&str> {
    let message = record.get("message").or_else(|| record.get("data"))?;
    let inner = message.get("message").unwrap_or(message);
    inner.get("role").and_then(Value::as_str)
}

fn record_model(record: &Value) -> Option<String> {
    let message = record.get("message").or_else(|| record.get("data"))?;
    let inner = message.get("message").unwrap_or(message);
    model_from_meta(inner.get("meta").and_then(|m| m.get("model")))
}

/// 单条 wire 记录的正文（text / think 块）。
fn record_text(record: &Value) -> String {
    let message = record.get("message").or_else(|| record.get("data"));
    let inner = message.map(|m| m.get("message").unwrap_or(m));
    let content = inner.and_then(|i| i.get("content"));
    content_text(content)
}

/// 扫描单个 Kimi 会话文件；无有效记录返回 None。
pub(crate) fn scan_file(path: &Path) -> Option<Value> {
    let state = read_state(path);
    let mut message_count = 0u32;
    let mut first_user: Option<String> = None;
    let mut last_text: Option<String> = None;
    let mut model: Option<String> = None;
    let mut created_at: Option<i64> = None;
    let mut last_active_at: Option<i64> = None;
    let mut project_dir: Option<String> = None;
    let mut title: Option<String> = None;

    if let Some(state) = &state {
        title = state.get("title").and_then(Value::as_str).and_then(title_of);
        project_dir = state
            .get("cwd")
            .and_then(Value::as_str)
            .or_else(|| state.get("workDir").and_then(Value::as_str))
            .or_else(|| {
                state
                    .get("custom")
                    .and_then(|c| c.get("cwd"))
                    .and_then(Value::as_str)
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        created_at = parse_ts(state.get("createdAt").unwrap_or(&Value::Null));
        last_active_at = parse_ts(state.get("updatedAt").unwrap_or(&Value::Null));
    }

    let _ = for_each_jsonl(path, |record| {
        let Some(role) = record_role(record) else {
            return;
        };
        if role != "user" && role != "assistant" && role != "tool" && role != "system" {
            return;
        }
        message_count += 1;
        let text = record_text(record);
        if !text.trim().is_empty() {
            if role == "user" && first_user.is_none() {
                first_user = Some(text.trim().to_string());
            }
            last_text = Some(text.trim().to_string());
        }
        if model.is_none() {
            model = record_model(record);
        }
        let ts = parse_ts(record.get("timestamp").unwrap_or(&Value::Null))
            .or_else(|| parse_ts(record.get("createdAt").unwrap_or(&Value::Null)));
        if let Some(ts) = ts {
            created_at = Some(created_at.map_or(ts, |old| old.min(ts)));
            last_active_at = Some(last_active_at.map_or(ts, |old| old.max(ts)));
        }
    });

    if message_count == 0 && state.is_none() {
        return None;
    }

    let session_id = session_dir(path)
        .and_then(|d| d.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();

    let title = title.or_else(|| first_user.and_then(|s| title_of(&s))).or_else(|| {
        project_dir
            .as_deref()
            .and_then(|dir| Path::new(dir).file_name())
            .and_then(|n| n.to_str())
            .map(str::to_string)
    });
    let summary = last_text.as_deref().and_then(summary_of);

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

/// 读取 Kimi 会话消息，归一化为简化 blocks。
pub(crate) fn parse_messages(path: &Path) -> Result<(Vec<Value>, Option<Value>), String> {
    let mut messages: Vec<Value> = Vec::new();
    let mut session_model: Option<String> = None;
    let mut turn = 0u32;

    let _ = for_each_jsonl(path, |record| {
        let Some(role) = record_role(record) else {
            return;
        };
        if role != "user" && role != "assistant" {
            return;
        }
        let message = record.get("message").or_else(|| record.get("data"));
        let inner = message.map(|m| m.get("message").unwrap_or(m));
        let ts = parse_ts(record.get("timestamp").unwrap_or(&Value::Null));
        let id = record
            .get("id")
            .or_else(|| record.get("messageId"))
            .and_then(Value::as_str)
            .map(str::to_string);

        let mut blocks: Vec<Value> = Vec::new();
        if let Some(inner) = inner {
            if let Some(content) = inner.get("content").and_then(Value::as_array) {
                for part in content {
                    match part.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            let t = part.get("text").and_then(Value::as_str).unwrap_or("");
                            if let Some(b) = text_block(t) {
                                blocks.push(b);
                            }
                        }
                        Some("think") => {
                            let t = part
                                .get("think")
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
            } else if let Some(text) = inner.get("content").and_then(Value::as_str) {
                if let Some(b) = text_block(text) {
                    blocks.push(b);
                }
            }
            // 工具调用：message.toolCalls[]
            if let Some(calls) = inner.get("toolCalls").and_then(Value::as_array) {
                for call in calls {
                    let id = call.get("id").and_then(Value::as_str);
                    let name = call.get("name").and_then(Value::as_str);
                    blocks.push(tool_call_block(id, name, call.get("arguments")));
                }
            }
        }

        if blocks.is_empty() {
            return;
        }
        if role == "user" {
            turn += 1;
        }
        let model = record_model(record);
        if model.is_some() {
            session_model = model.clone();
        }
        let tokens = tokens_meta(inner.and_then(|i| i.get("meta").and_then(|m| m.get("usage"))));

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

    let session_id = session_dir(path)
        .and_then(|d| d.file_name())
        .and_then(|n| n.to_str())
        .map(str::to_string);

    let meta = json!({
        "providerId": PROVIDER_ID,
        "sessionId": session_id,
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
    let wire = PathBuf::from(source_path);
    let Some(dir) = session_dir(&wire) else {
        return Ok(json!({ "success": false, "error": "无法定位 Kimi 会话目录" }));
    };
    let root = roots(home)[0].clone();
    let Ok(canon) = std::fs::canonicalize(dir) else {
        return Ok(json!({ "success": false, "error": "会话目录不存在或不可读" }));
    };
    let Ok(canon_root) = std::fs::canonicalize(&root) else {
        return Ok(json!({ "success": false, "error": "Kimi 会话根目录不可读" }));
    };
    if !canon.starts_with(&canon_root) {
        return Ok(json!({ "success": false, "error": "会话目录不在扫描根内，已拒绝删除" }));
    }
    match std::fs::remove_dir_all(&canon) {
        Ok(_) => Ok(json!({ "success": true })),
        Err(e) => Ok(json!({ "success": false, "error": format!("删除 Kimi 会话目录失败：{e}") })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_wire(dir: &Path, session: &str, content: &str) -> PathBuf {
        let path = dir
            .join(".kimi-code")
            .join("sessions")
            .join("ws")
            .join(session)
            .join("agents")
            .join("main")
            .join("wire.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn scan_reads_state_and_wire_events() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let state_dir = root.join(".kimi-code/sessions/ws/sess-1");
        fs::create_dir_all(state_dir.join("state.json").parent().unwrap()).unwrap();
        fs::write(
            state_dir.join("state.json"),
            r#"{"title":"状态标题","cwd":"/proj/demo","createdAt":"2026-03-06T10:00:00Z","updatedAt":"2026-03-06T10:02:00Z"}"#,
        )
        .unwrap();
        let wire = write_wire(
            root,
            "sess-1",
            &[
                r#"{"message":{"message":{"role":"user","content":[{"type":"text","text":"帮我看下日志"}]}}}"#,
                r#"{"message":{"message":{"role":"assistant","content":[{"type":"text","text":"好的"},{"type":"think","think":"思考中"}],"meta":{"model":{"provider":"kimi","model":"k2"},"usage":{"input":10,"output":5}}}}}"#,
            ]
            .join("\n"),
        );

        let meta = scan_file(&wire).expect("应解析出会话");
        assert_eq!(meta["providerId"], "kimi");
        assert_eq!(meta["sessionId"], "sess-1");
        assert_eq!(meta["title"], "状态标题");
        assert_eq!(meta["projectDir"], "/proj/demo");
        assert_eq!(meta["messageCount"], 2);
        assert_eq!(meta["model"], "kimi/k2");
        assert_eq!(meta["createdAt"], 1_772_791_200_000_i64);
        assert_eq!(meta["lastActiveAt"], 1_772_791_320_000_i64);

        let (messages, detail) = parse_messages(&wire).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["blocks"][0]["type"], "text");
        assert_eq!(messages[0]["turnId"], "t1");
        assert_eq!(messages[1]["blocks"][1]["type"], "thinking");
        assert_eq!(messages[1]["meta"]["model"], "kimi/k2");
        assert_eq!(messages[1]["meta"]["tokens"]["inputTokens"], 10);
        assert_eq!(detail.unwrap()["sessionId"], "sess-1");
    }

    #[test]
    fn scan_falls_back_to_wire_when_state_missing() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let wire = write_wire(
            root,
            "sess-2",
            r#"{"message":{"message":{"role":"user","content":[{"type":"text","text":"裸 wire 标题"}]}}}"#,
        );
        let meta = scan_file(&wire).expect("无 state 也应解析");
        assert_eq!(meta["title"], "裸 wire 标题");
        assert_eq!(meta["messageCount"], 1);
    }

    #[test]
    fn scan_returns_none_for_empty_records() {
        let dir = tempdir().unwrap();
        let wire = write_wire(dir.path(), "sess-3", "");
        assert!(scan_file(&wire).is_none());
    }

    #[test]
    fn delete_removes_session_dir_within_root() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let wire = write_wire(root, "sess-4", r#"{"message":{"message":{"role":"user","content":"hi"}}}"#);
        let payload = json!({ "sourcePath": wire.to_string_lossy() });
        let result = delete_handler(&payload, root).unwrap();
        assert_eq!(result["success"], true);
        assert!(!wire.exists());
    }
}
