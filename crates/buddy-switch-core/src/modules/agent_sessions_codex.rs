//! Codex CLI 会话解析（首版口径）。
//!
//! 落盘位置：`~/.codex/sessions/YYYY/MM/DD/rollout-<时间戳>-<uuid>.jsonl`，
//! 归档会话在 `~/.codex/archived_sessions/`（同样递归扫描）。每行一条 JSON 记录：
//! - `session_meta`：`payload.{id, cwd, timestamp, source}`（`source.subagent` 存在时是子 agent 转录，跳过）；
//! - `response_item`：`payload.type` 为 `message`（`role` + `content`）、`function_call`、
//!   `function_call_output`、`reasoning`、`local_shell_call` 等；
//! - `event_msg`：`payload.type == "agent_message"` 时 `payload.message` 是助手正文。
//!
//! 取舍：参考 cc-switch 的 `providers/codex.rs`。标题按 `~/.codex/session_index.jsonl`
//! 的 `thread_name` 补全（[`load_thread_titles`]，缺失 / 为空时回退首条用户消息 → 项目目录名）；
//! 不读 `state_*.db` 的线程标题，不做压缩 rollout 解压，
//! 不维护工具调用状态机（blocks 直接按记录类型简化输出）。

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::{extract_plain_text, for_each_jsonl, parse_ts, truncate_chars};

pub(crate) const PROVIDER_ID: &str = "codex";
pub(crate) const LABEL: &str = "Codex";

const TITLE_MAX_CHARS: usize = 80;
const SUMMARY_MAX_CHARS: usize = 160;

/// Codex 扫描根：`~/.codex/sessions` 与 `~/.codex/archived_sessions`。
pub(crate) fn roots(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".codex").join("sessions"),
        home.join(".codex").join("archived_sessions"),
    ]
}

/// 注入型用户文本（AGENTS.md / 环境上下文等）不作为标题候选。
fn is_injected_text(text: &str) -> bool {
    let trimmed = text.trim_start();
    trimmed.starts_with("# AGENTS.md")
        || trimmed.starts_with("<environment_context>")
        || trimmed.starts_with("<user_instructions>")
        || trimmed.starts_with("<turn_aborted>")
}

/// 从文件名提取 UUID（`rollout-2026-03-06T10-00-00-<uuid>.jsonl` 的最后 5 个 `-` 段）。
fn uuid_from_filename(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let parts: Vec<&str> = stem.split('-').collect();
    if parts.len() < 5 {
        return None;
    }
    let candidate = parts[parts.len() - 5..].join("-");
    uuid::Uuid::parse_str(&candidate).ok().map(|u| u.to_string())
}

/// 列表扫描的累积状态。
#[derive(Default)]
struct CodexMeta {
    session_id: Option<String>,
    project_dir: Option<String>,
    created_at: Option<i64>,
    last_active_at: Option<i64>,
    first_user: Option<String>,
    last_text: Option<String>,
    message_count: u64,
    /// 会话最近一次出现的真实模型名（A1）；无则 None（出参 null）。
    model: Option<String>,
    /// session_meta 标记为子 agent 转录时整文件跳过。
    skip: bool,
    /// 成功解析的 JSON 行数；为 0 说明文件全是坏行 / 空文件，不应产出 meta。
    parsed_records: u64,
}

/// 从一条 Codex rollout 记录提取模型名（2026-12 真机核实）：
/// 新版主要在 `turn_context.payload.model`（如 `gpt-6-luna`），
/// 兜底 `response_item.payload.model` 与 `session_meta.payload.model`。
fn extract_model(value: &Value) -> Option<String> {
    value
        .get("payload")
        .and_then(|payload| payload.get("model"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .map(str::to_string)
}

impl CodexMeta {
    fn ingest(&mut self, value: &Value) {
        self.parsed_records += 1;
        // A1：turn_context / response_item / session_meta 的 payload.model，最后有效值胜出。
        if let Some(model) = extract_model(value) {
            self.model = Some(model);
        }
        if let Some(ts) = value.get("timestamp").and_then(parse_ts) {
            self.created_at = Some(self.created_at.map_or(ts, |old| old.min(ts)));
            self.last_active_at = Some(self.last_active_at.map_or(ts, |old| old.max(ts)));
        }

        let record_type = value.get("type").and_then(Value::as_str);
        let payload = value.get("payload");

        if record_type == Some("session_meta") {
            if let Some(payload) = payload.and_then(Value::as_object) {
                if payload.get("source").and_then(Value::as_object).is_some_and(|s| {
                    s.contains_key("subagent")
                }) {
                    self.skip = true;
                }
                if self.session_id.is_none() {
                    self.session_id = payload
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
                if self.project_dir.is_none() {
                    self.project_dir = payload
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
                if let Some(ts) = payload.get("timestamp").and_then(parse_ts) {
                    self.created_at = Some(self.created_at.map_or(ts, |old| old.min(ts)));
                }
            }
            return;
        }

        if record_type == Some("response_item") {
            let Some(payload) = payload else { return };
            if payload.get("type").and_then(Value::as_str) != Some("message") {
                return;
            }
            let role = payload.get("role").and_then(Value::as_str).unwrap_or("");
            if role != "user" && role != "assistant" {
                return;
            }
            self.message_count += 1;
            let text = extract_plain_text(payload.get("content").unwrap_or(&Value::Null));
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return;
            }
            if role == "user" && self.first_user.is_none() && !is_injected_text(trimmed) {
                self.first_user = Some(trimmed.to_string());
            }
            self.last_text = Some(trimmed.to_string());
            return;
        }

        if record_type == Some("event_msg") {
            if let Some(payload) = payload.and_then(Value::as_object) {
                if payload.get("type").and_then(Value::as_str) == Some("agent_message") {
                    if let Some(message) = payload.get("message").and_then(Value::as_str) {
                        if !message.trim().is_empty() {
                            self.last_text = Some(message.to_string());
                        }
                    }
                }
            }
        }
    }

    fn into_meta(self, path: &Path) -> Option<Value> {
        if self.skip {
            return None;
        }
        let session_id = self
            .session_id
            .or_else(|| uuid_from_filename(path))
            .or_else(|| path.file_stem().and_then(|s| s.to_str()).map(str::to_string))?;

        let title = self
            .first_user
            .map(|t| truncate_chars(&t, TITLE_MAX_CHARS))
            .or_else(|| {
                self.project_dir
                    .as_deref()
                    .and_then(|dir| Path::new(dir).file_name())
                    .and_then(|name| name.to_str())
                    .map(str::to_string)
            });
        let summary = self
            .last_text
            .as_deref()
            .map(|t| truncate_chars(t, SUMMARY_MAX_CHARS));

        let mut meta = Map::new();
        meta.insert("providerId".into(), json!(PROVIDER_ID));
        meta.insert("sessionId".into(), json!(session_id));
        if let Some(title) = title {
            meta.insert("title".into(), json!(title));
        }
        if let Some(summary) = summary {
            meta.insert("summary".into(), json!(summary));
        }
        if let Some(project_dir) = self.project_dir {
            meta.insert("projectDir".into(), json!(project_dir));
        }
        if let Some(created_at) = self.created_at {
            meta.insert("createdAt".into(), json!(created_at));
        }
        if let Some(last_active_at) = self.last_active_at {
            meta.insert("lastActiveAt".into(), json!(last_active_at));
        }
        meta.insert("sourcePath".into(), json!(path.to_string_lossy()));
        meta.insert(
            "resumeCommand".into(),
            json!(format!("codex resume {session_id}")),
        );
        meta.insert("messageCount".into(), json!(self.message_count));
        // A1：始终输出 model 键（无真实模型时为 null）。
        meta.insert("model".into(), json!(self.model));
        Some(Value::Object(meta))
    }
}

/// 从会话文件路径向上找最近的 `.codex` 目录，读取 `session_index.jsonl` 的线程标题映射。
///
/// 每行 `{ id, thread_name, updated_at }`；空 `id` / 空 `thread_name` 跳过，后写覆盖先写。
/// 文件缺失 / 全是坏行时返回空映射（标题回退首条用户消息 / 项目目录名）。
fn load_thread_titles(path: &Path) -> std::collections::HashMap<String, String> {
    let mut titles = std::collections::HashMap::new();
    let Some(codex_dir) = path
        .ancestors()
        .find(|dir| dir.file_name().and_then(|name| name.to_str()) == Some(".codex"))
    else {
        return titles;
    };
    let index_path = codex_dir.join("session_index.jsonl");
    let _ = for_each_jsonl(&index_path, |value| {
        let Some(id) = value
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        let Some(name) = value
            .get("thread_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            return;
        };
        titles.insert(id.to_string(), name.to_string());
    });
    titles
}

/// 扫描单个 Codex rollout 文件；非会话文件返回 `None`。
pub(crate) fn scan_file(path: &Path) -> Option<Value> {
    let mut state = CodexMeta::default();
    for_each_jsonl(path, |value| state.ingest(value)).ok()?;
    if state.parsed_records == 0 {
        return None;
    }
    let mut meta = state.into_meta(path)?;
    // 标题补全：`session_index.jsonl` 的 `thread_name` 优先于首条用户消息 / 项目目录名。
    let session_id = meta
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(session_id) = session_id {
        let titles = load_thread_titles(path);
        if let Some(name) = titles.get(&session_id) {
            let title = truncate_chars(name, TITLE_MAX_CHARS);
            if let Some(object) = meta.as_object_mut() {
                if !title.is_empty() {
                    object.insert("title".into(), json!(title));
                }
            }
        }
    }
    Some(meta)
}

/// 读取 Codex 会话消息，归一化为简化 blocks。
pub(crate) fn parse_messages(path: &Path) -> Result<(Vec<Value>, Option<Value>), String> {
    let mut messages: Vec<Value> = Vec::new();
    let mut session_id: Option<String> = None;
    let mut project_dir: Option<String> = None;
    let mut session_model: Option<String> = None;

    for_each_jsonl(path, |value| {
        let record_type = value.get("type").and_then(Value::as_str);
        let payload = value.get("payload");

        // A1：详情路径同样收集会话级模型（turn_context.payload.model）。
        if let Some(model) = extract_model(value) {
            session_model = Some(model);
        }

        if record_type == Some("session_meta") {
            if let Some(payload) = payload.and_then(Value::as_object) {
                if session_id.is_none() {
                    session_id = payload.get("id").and_then(Value::as_str).map(str::to_string);
                }
                if project_dir.is_none() {
                    project_dir = payload.get("cwd").and_then(Value::as_str).map(str::to_string);
                }
            }
            return;
        }

        // event_msg.agent_message → 助手正文（旧版 Codex 主要走这条）。
        if record_type == Some("event_msg") {
            if let Some(payload) = payload.and_then(Value::as_object) {
                if payload.get("type").and_then(Value::as_str) == Some("agent_message") {
                    if let Some(text) = payload.get("message").and_then(Value::as_str) {
                        if !text.trim().is_empty() {
                            let ts = value.get("timestamp").and_then(parse_ts);
                            let mut msg = Map::new();
                            msg.insert("role".into(), json!("assistant"));
                            if let Some(ts) = ts {
                                msg.insert("ts".into(), json!(ts));
                            }
                            msg.insert("blocks".into(), json!([{ "type": "text", "text": text }]));
                            messages.push(Value::Object(msg));
                        }
                    }
                }
            }
            return;
        }

        if record_type != Some("response_item") {
            return;
        }
        let Some(payload) = payload else { return };
        let item_type = payload.get("type").and_then(Value::as_str).unwrap_or("");
        let ts = value.get("timestamp").and_then(parse_ts);
        let id = payload.get("id").and_then(Value::as_str).map(str::to_string);
        let turn_id = payload.get("turn_id").and_then(Value::as_str).map(str::to_string);

        let mut blocks: Vec<Value> = Vec::new();
        let mut role: Option<&str> = None;

        match item_type {
            "message" => {
                role = Some(payload.get("role").and_then(Value::as_str).unwrap_or("user"));
                let text = extract_plain_text(payload.get("content").unwrap_or(&Value::Null));
                if !text.trim().is_empty() {
                    blocks.push(json!({ "type": "text", "text": text }));
                }
            }
            "reasoning" => {
                let summary = payload
                    .get("summary")
                    .map(extract_plain_text)
                    .unwrap_or_default();
                let content = payload
                    .get("content")
                    .map(extract_plain_text)
                    .unwrap_or_default();
                let text = if !summary.trim().is_empty() { summary } else { content };
                if !text.trim().is_empty() {
                    blocks.push(json!({ "type": "thinking", "text": text }));
                }
            }
            "function_call" => {
                let call_id = payload
                    .get("call_id")
                    .and_then(Value::as_str)
                    .or_else(|| payload.get("id").and_then(Value::as_str))
                    .unwrap_or("");
                let name = payload.get("name").and_then(Value::as_str).unwrap_or("unknown");
                let arguments = payload
                    .get("arguments")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                blocks.push(json!({
                    "type": "tool_call",
                    "id": call_id,
                    "name": name,
                    "input": arguments,
                }));
            }
            "function_call_output" => {
                let call_id = payload
                    .get("call_id")
                    .and_then(Value::as_str)
                    .or_else(|| payload.get("id").and_then(Value::as_str))
                    .unwrap_or("");
                let output = match payload.get("output") {
                    Some(Value::String(s)) => s.clone(),
                    Some(other) => other.to_string(),
                    None => String::new(),
                };
                blocks.push(json!({
                    "type": "tool_result",
                    "callId": call_id,
                    "text": output,
                    "isError": false,
                }));
            }
            "local_shell_call" => {
                let command = payload
                    .get("action")
                    .and_then(|a| a.get("command"))
                    .and_then(Value::as_array)
                    .map(|parts| {
                        parts
                            .iter()
                            .filter_map(|p| p.as_str())
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
                let call_id = payload.get("id").and_then(Value::as_str).unwrap_or("");
                blocks.push(json!({
                    "type": "tool_call",
                    "id": call_id,
                    "name": "shell",
                    "title": command,
                    "input": { "command": command },
                }));
            }
            _ => return,
        }

        let Some(role) = role else {
            // 工具调用 / 结果记录也作为消息下发（role 用 tool，前端按 block 渲染）。
            if blocks.is_empty() {
                return;
            }
            let mut msg = Map::new();
            msg.insert("role".into(), json!("tool"));
            if let Some(ts) = ts {
                msg.insert("ts".into(), json!(ts));
            }
            if let Some(id) = id {
                msg.insert("id".into(), json!(id));
            }
            if let Some(turn_id) = turn_id {
                msg.insert("turnId".into(), json!(turn_id));
            }
            msg.insert("blocks".into(), json!(blocks));
            messages.push(Value::Object(msg));
            return;
        };

        if blocks.is_empty() {
            return;
        }
        let mut msg = Map::new();
        msg.insert("role".into(), json!(role));
        if let Some(ts) = ts {
            msg.insert("ts".into(), json!(ts));
        }
        if let Some(id) = id {
            msg.insert("id".into(), json!(id));
        }
        if let Some(turn_id) = turn_id {
            msg.insert("turnId".into(), json!(turn_id));
        }
        msg.insert("blocks".into(), json!(blocks));
        messages.push(Value::Object(msg));
    })
    .map_err(|e| format!("读取 Codex 会话文件失败：{e}"))?;

    let meta = json!({
        "providerId": PROVIDER_ID,
        "sessionId": session_id,
        "projectDir": project_dir,
        "model": session_model,
    });
    Ok((messages, Some(meta)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_session(dir: &Path, rel: &str, content: &str) -> PathBuf {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn scan_parses_session_meta_and_first_user_message() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("sessions");
        let jsonl = [
            r#"{"type":"session_meta","timestamp":"2026-03-06T10:00:00Z","payload":{"id":"codex-sess-1","cwd":"/proj/codex","source":{"cli_version":"0.1.0"}}}"#,
            r#"{"type":"response_item","timestamp":"2026-03-06T10:00:01Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"写个排序函数"}]}}"#,
            r#"{"type":"response_item","timestamp":"2026-03-06T10:00:02Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"好的"}]}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "2026/03/06/rollout-2026-03-06T10-00-00-11111111-2222-3333-4444-555555555555.jsonl", &jsonl);

        let meta = scan_file(&path).expect("应解析出会话");
        assert_eq!(meta["providerId"], "codex");
        assert_eq!(meta["sessionId"], "codex-sess-1");
        assert_eq!(meta["title"], "写个排序函数");
        assert_eq!(meta["projectDir"], "/proj/codex");
        assert_eq!(meta["messageCount"], 2);
        assert_eq!(meta["resumeCommand"], "codex resume codex-sess-1");
    }

    #[test]
    fn scan_skips_subagent_source_and_falls_back_to_filename_uuid() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("sessions");
        let sub = write_session(
            &root,
            "2026/03/06/rollout-2026-03-06T10-00-00-aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee.jsonl",
            r#"{"type":"session_meta","payload":{"id":"sub-1","source":{"subagent":{}}}}"#,
        );
        assert!(scan_file(&sub).is_none());

        // 无 session_meta 时从文件名 UUID 兜底
        let fallback = write_session(
            &root,
            "2026/03/06/rollout-2026-03-06T10-00-00-12345678-1234-1234-1234-123456789abc.jsonl",
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"hi"}]}}"#,
        );
        let meta = scan_file(&fallback).unwrap();
        assert_eq!(meta["sessionId"], "12345678-1234-1234-1234-123456789abc");
        assert_eq!(meta["title"], "hi");
    }

    #[test]
    fn scan_uses_session_index_thread_name_as_title() {
        let dir = tempdir().unwrap();
        let codex_dir = dir.path().join(".codex");
        let root = codex_dir.join("sessions");
        let index = [
            r#"{"id":"idx-1","thread_name":"旧标题","updated_at":"2026-03-06T10:00:00Z"}"#,
            r#"{"id":"idx-1","thread_name":"会话索引里的新标题","updated_at":"2026-03-06T11:00:00Z"}"#,
            r#"{"id":"idx-empty","thread_name":"   ","updated_at":"2026-03-06T11:00:00Z"}"#,
            r#"{"id":"idx-unrelated","thread_name":"别的会话","updated_at":"2026-03-06T11:00:00Z"}"#,
        ]
        .join("\n");
        fs::create_dir_all(&codex_dir).unwrap();
        fs::write(codex_dir.join("session_index.jsonl"), index).unwrap();

        // 后写覆盖先写：标题取最新一条 thread_name，而不是首条用户消息。
        let path = write_session(
            &root,
            "2026/03/06/rollout-2026-03-06T10-00-00-11111111-2222-3333-4444-555555555555.jsonl",
            r#"{"type":"session_meta","payload":{"id":"idx-1","cwd":"/p"}}"#,
        );
        let meta = scan_file(&path).unwrap();
        assert_eq!(meta["title"], "会话索引里的新标题");

        // thread_name 为空 → 回退首条用户消息。
        let empty = write_session(
            &root,
            "2026/03/06/rollout-2026-03-06T10-00-00-aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee.jsonl",
            r#"{"type":"session_meta","payload":{"id":"idx-empty","cwd":"/p"}}"#,
        );
        let content = fs::read_to_string(&empty).unwrap();
        fs::write(
            &empty,
            format!(
                "{content}\n{}",
                r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"用户第一句话"}]}}"#
            ),
        )
        .unwrap();
        let meta = scan_file(&empty).unwrap();
        assert_eq!(meta["title"], "用户第一句话");

        // 不在 .codex 目录树下（无索引）也能正常扫描。
        let standalone_root = dir.path().join("plain-sessions");
        let standalone = write_session(
            &standalone_root,
            "rollout-2026-03-06T10-00-00-12345678-1234-1234-1234-123456789abc.jsonl",
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"没有索引"}]}}"#,
        );
        let meta = scan_file(&standalone).unwrap();
        assert_eq!(meta["title"], "没有索引");
    }

    #[test]
    fn scan_archived_root_is_supported() {
        let dir = tempdir().unwrap();
        let archived = dir.path().join("archived_sessions");
        let path = write_session(
            &archived,
            "rollout-2026-01-01T00-00-00-00000000-0000-0000-0000-000000000000.jsonl",
            r#"{"type":"session_meta","payload":{"id":"arch-1","cwd":"/p"}}"#,
        );
        let meta = scan_file(&path).unwrap();
        assert_eq!(meta["sessionId"], "arch-1");
    }

    #[test]
    fn messages_normalize_function_call_output_and_agent_message() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("sessions");
        let jsonl = [
            r#"{"type":"session_meta","payload":{"id":"c1","cwd":"/p"}}"#,
            r#"{"type":"response_item","payload":{"type":"function_call","id":"fc1","call_id":"call_1","name":"shell","arguments":"{\"command\":\"ls\"}"}}"#,
            r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"call_1","output":"file1\nfile2"}}"#,
            r#"{"type":"event_msg","payload":{"type":"agent_message","message":"完成了"}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "rollout-x.jsonl", &jsonl);

        let (messages, meta) = parse_messages(&path).unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0]["role"], "tool");
        assert_eq!(messages[0]["blocks"][0]["type"], "tool_call");
        assert_eq!(messages[0]["blocks"][0]["name"], "shell");
        assert_eq!(messages[1]["blocks"][0]["type"], "tool_result");
        assert_eq!(messages[1]["blocks"][0]["text"], "file1\nfile2");
        assert_eq!(messages[2]["role"], "assistant");
        assert_eq!(messages[2]["blocks"][0]["text"], "完成了");
        assert_eq!(meta.unwrap()["sessionId"], "c1");
    }

    #[test]
    fn scan_captures_turn_context_model_and_null_when_absent() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("sessions");
        let jsonl = [
            r#"{"type":"session_meta","payload":{"id":"c9","cwd":"/p"}}"#,
            r#"{"type":"turn_context","payload":{"turn_id":"t1","model":"gpt-6-luna"}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"ok"}]}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "rollout-c9.jsonl", &jsonl);
        let meta = scan_file(&path).expect("应解析出会话");
        assert_eq!(meta["model"], "gpt-6-luna");

        let (_, detail_meta) = parse_messages(&path).unwrap();
        assert_eq!(detail_meta.unwrap()["model"], "gpt-6-luna");

        // 无 turn_context / payload.model 时为 null。
        let no_model = write_session(
            &root,
            "rollout-c10.jsonl",
            r#"{"type":"session_meta","payload":{"id":"c10","cwd":"/p"}}"#,
        );
        let meta10 = scan_file(&no_model).unwrap();
        assert!(meta10["model"].is_null());
    }
}
