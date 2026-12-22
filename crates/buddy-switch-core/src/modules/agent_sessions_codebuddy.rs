//! CodeBuddy CLI 会话扫描（移植自 cc-switch providers/codebuddy.rs，2026-12 口径）。
//!
//! ## 落盘
//! - 会话目录：`~/.codebuddy/projects/<project>/<session-id>.jsonl`；
//! - 事件类型：`message` / `reasoning` / `function_call` / `function_call_result` / `ai-title`。
//!
//! ## 取舍
//! - 删除固定拒绝（cc-switch 口径：会话由 CodeBuddy IDE/CLI 自管，外部删除会破坏其索引）。
//! - 本机真机采样时 projects 下唯一 jsonl 为 0 字节；无数据时路径扫描正确、列表为空。
//! - CodeBuddy 会话与实际 model 的配对在本机未核实，meta.model 诚实置 null，不臆造。

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::{for_each_jsonl, parse_ts, extra_common::*};

pub(crate) const PROVIDER_ID: &str = "codebuddy";
pub(crate) const LABEL: &str = "CodeBuddy";

/// CodeBuddy 扫描根：`~/.codebuddy/projects`。
pub(crate) fn roots(home: &Path) -> Vec<PathBuf> {
    vec![home.join(".codebuddy").join("projects")]
}

fn session_id_from_path(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string()
}

fn record_role(record: &Value) -> Option<&str> {
    let message = record.get("message").unwrap_or(record);
    message.get("role").and_then(Value::as_str)
}

/// 采样会话模型：`providerData.model`（参考 codebuddy 用量口径），兜底顶层 `model`。
/// 空白 / 占位符（`<...>`）返回 `None`。
fn record_model(record: &Value) -> Option<String> {
    fn clean(raw: &str) -> Option<String> {
        let raw = raw.trim();
        (!raw.is_empty() && !raw.starts_with('<')).then(|| raw.to_string())
    }
    record
        .get("providerData")
        .and_then(|p| p.get("model"))
        .and_then(Value::as_str)
        .and_then(clean)
        .or_else(|| record.get("model").and_then(Value::as_str).and_then(clean))
}

/// 扫描单个 CodeBuddy 会话文件；无有效记录返回 None。
pub(crate) fn scan_file(path: &Path) -> Option<Value> {
    let mut message_count = 0u32;
    let mut first_user: Option<String> = None;
    let mut last_text: Option<String> = None;
    let mut title: Option<String> = None;
    let mut project_dir: Option<String> = None;
    let mut created_at: Option<i64> = None;
    let mut last_active_at: Option<i64> = None;
    let mut session_model: Option<String> = None;

    let _ = for_each_jsonl(path, |record| {
        match record.get("type").and_then(Value::as_str) {
            Some("ai-title") => {
                if title.is_none() {
                    title = record
                        .get("title")
                        .and_then(Value::as_str)
                        .or_else(|| record.get("text").and_then(Value::as_str))
                        .and_then(title_of);
                }
            }
            Some("message") => {
                let Some(role) = record_role(record) else {
                    return;
                };
                if role != "user" && role != "assistant" {
                    return;
                }
                message_count += 1;
                if session_model.is_none() {
                    session_model = record_model(record);
                }
                let text = content_text(record.get("message").and_then(|m| m.get("content")));
                if !text.trim().is_empty() {
                    if role == "user" && first_user.is_none() {
                        first_user = Some(text.trim().to_string());
                    }
                    last_text = Some(text.trim().to_string());
                }
                if project_dir.is_none() {
                    project_dir = record
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(str::to_string);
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

    if message_count == 0 && title.is_none() {
        return None;
    }

    let title = title.or_else(|| first_user.and_then(|s| title_of(&s))).or_else(|| {
        project_dir
            .as_deref()
            .and_then(|dir| Path::new(dir).file_name())
            .and_then(|n| n.to_str())
            .map(str::to_string)
    });

    let mut meta = Map::new();
    meta.insert("providerId".into(), json!(PROVIDER_ID));
    meta.insert("sessionId".into(), json!(session_id_from_path(path)));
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
    meta.insert("model".into(), json!(session_model));
    Some(Value::Object(meta))
}

/// 读取 CodeBuddy 会话消息，归一化为简化 blocks。
pub(crate) fn parse_messages(path: &Path) -> Result<(Vec<Value>, Option<Value>), String> {
    let mut messages: Vec<Value> = Vec::new();
    let mut turn = 0u32;
    let mut session_model: Option<String> = None;

    let _ = for_each_jsonl(path, |record| {
        let kind = record.get("type").and_then(Value::as_str);
        let mut blocks: Vec<Value> = Vec::new();
        let mut role: Option<&str> = None;
        let model = record_model(record);
        if session_model.is_none() {
            session_model = model.clone();
        }

        match kind {
            Some("message") => {
                role = record_role(record);
                let message = record.get("message").unwrap_or(record);
                match message.get("content") {
                    Some(Value::Array(parts)) => {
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
                    Some(Value::String(text)) => {
                        if let Some(b) = text_block(text) {
                            blocks.push(b);
                        }
                    }
                    _ => {}
                }
            }
            Some("reasoning") => {
                role = Some("assistant");
                let t = record
                    .get("text")
                    .and_then(Value::as_str)
                    .or_else(|| record.get("thinking").and_then(Value::as_str))
                    .unwrap_or("");
                if let Some(b) = thinking_block(t) {
                    blocks.push(b);
                }
            }
            Some("function_call") => {
                role = Some("assistant");
                blocks.push(tool_call_block(
                    record.get("id").and_then(Value::as_str),
                    record.get("name").and_then(Value::as_str),
                    record.get("input").or_else(|| record.get("arguments")),
                ));
            }
            Some("function_call_result") => {
                role = Some("tool");
                let text = content_text(record.get("output").or_else(|| record.get("content")));
                let is_error = record
                    .get("status")
                    .and_then(Value::as_str)
                    .map(|s| s == "error")
                    .unwrap_or(false);
                blocks.push(tool_result_block(
                    record.get("callId").and_then(Value::as_str),
                    &text,
                    is_error,
                ));
            }
            _ => {}
        }

        let Some(role) = role else {
            return;
        };
        if blocks.is_empty() {
            return;
        }
        if role == "user" {
            turn += 1;
        }
        let ts = parse_ts(record.get("timestamp").unwrap_or(&Value::Null));
        let id = record.get("id").and_then(Value::as_str).map(str::to_string);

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
        if let Some(meta) = message_meta(model.as_deref(), None) {
            msg.insert("meta".into(), meta);
        }
        msg.insert("blocks".into(), json!(blocks));
        messages.push(Value::Object(msg));
    });

    let meta = json!({
        "providerId": PROVIDER_ID,
        "sessionId": session_id_from_path(path),
        "model": session_model,
    });
    Ok((messages, Some(meta)))
}

/// CodeBuddy 会话由客户端自管，会话页固定拒绝删除。
pub(crate) fn delete_handler(_payload: &Value, _home: &Path) -> Result<Value, String> {
    refuse_delete(
        "CodeBuddy 会话由 CodeBuddy IDE / CLI 自行管理，暂不支持在会话页删除；请在 CodeBuddy 内删除会话。",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_session(dir: &Path, session: &str, content: &str) -> PathBuf {
        let path = dir.join("projects").join("proj").join(format!("{session}.jsonl"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn scan_reads_messages_and_title() {
        let dir = tempdir().unwrap();
        let events = [
            r#"{"type":"ai-title","title":"AI 标题"}"#,
            r#"{"type":"message","message":{"role":"user","content":"重构模块"}}"#,
            r#"{"type":"message","message":{"role":"assistant","content":[{"type":"text","text":"好的"}]}}"#,
        ]
        .join("\n");
        let path = write_session(dir.path(), "sess-1", &events);
        let meta = scan_file(&path).expect("应解析");
        assert_eq!(meta["providerId"], "codebuddy");
        assert_eq!(meta["sessionId"], "sess-1");
        assert_eq!(meta["title"], "AI 标题");
        assert_eq!(meta["messageCount"], 2);
        assert!(meta["model"].is_null());

        let (messages, _) = parse_messages(&path).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["turnId"], "t1");
    }

    #[test]
    fn scan_samples_model_from_provider_data() {
        let dir = tempdir().unwrap();
        let events = [
            r#"{"type":"message","message":{"role":"user","content":"问个问题"},"providerData":{"model":"hy4-preview"}}"#,
            r#"{"type":"message","message":{"role":"assistant","content":[{"type":"text","text":"回答"}]},"providerData":{"model":"hy4-preview"}}"#,
        ]
        .join("\n");
        let path = write_session(dir.path(), "sess-m", &events);
        let meta = scan_file(&path).expect("应解析");
        assert_eq!(meta["model"], "hy4-preview");

        let (messages, detail) = parse_messages(&path).unwrap();
        assert_eq!(messages[1]["meta"]["model"], "hy4-preview");
        assert_eq!(detail.unwrap()["model"], "hy4-preview");
    }

    #[test]
    fn scan_falls_back_to_first_user() {
        let dir = tempdir().unwrap();
        let path = write_session(
            dir.path(),
            "sess-2",
            r#"{"type":"message","message":{"role":"user","content":"裸用户消息"}}"#,
        );
        let meta = scan_file(&path).unwrap();
        assert_eq!(meta["title"], "裸用户消息");
    }

    #[test]
    fn delete_is_refused() {
        let result = delete_handler(&json!({"sourcePath":"x"}), Path::new("/")).unwrap();
        assert_eq!(result["success"], false);
    }
}
