//! Claude Code 会话解析（首版口径）。
//!
//! 落盘位置：`~/.claude/projects/<项目目录编码>/<sessionId>.jsonl`（Windows 即
//! `%USERPROFILE%\.claude\projects\...`）。每行一条 JSON 记录，常见字段：
//! - 顶层：`type`（`user` / `assistant` / `custom-title` / `ai-title` / `relocated` …）、
//!   `sessionId`、`cwd`、`timestamp`（RFC3339 或毫秒）、`uuid`；
//! - `message`：`{ role, content: string | block[], model, usage }`；
//! - `content` 块：`text` / `thinking` / `tool_use` / `tool_result`。
//!
//! 取舍：参考 cc-switch 的 `providers/claude.rs`，但首版只做单遍顺序扫描（不做 head/tail
//! 窗口与解析缓存），标题优先级 custom-title > 首条真实用户消息 > ai-title > 项目目录名；
//! 不解析 `<stem>/` 工具附属目录与 `/cd` relocated 记录（见最终报告局限）。

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::{extract_plain_text, for_each_jsonl, parse_ts, truncate_chars};

pub(crate) const PROVIDER_ID: &str = "claude";
pub(crate) const LABEL: &str = "Claude Code";

const TITLE_MAX_CHARS: usize = 80;
const SUMMARY_MAX_CHARS: usize = 160;

/// Claude Code 扫描根：`~/.claude/projects`。
pub(crate) fn roots(home: &Path) -> Vec<PathBuf> {
    vec![home.join(".claude").join("projects")]
}

/// 子 agent 转录与 `journal.jsonl` 不是用户主会话，跳过（与 cc-switch 口径一致）。
fn is_skip_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.starts_with("agent-") || name == "journal.jsonl")
        .unwrap_or(false)
}

/// 注入型用户文本（系统提醒 / 命令回显 / AGENTS 注入）不作为标题候选。
fn is_injected_text(text: &str) -> bool {
    let trimmed = text.trim_start();
    trimmed.starts_with("<command-name>")
        || trimmed.starts_with("<system-reminder>")
        || trimmed.starts_with("<local-command-stdout>")
        || trimmed.starts_with("<local-command-stderr>")
        || trimmed.starts_with("# AGENTS.md")
        || trimmed.starts_with("<environment_context>")
        || trimmed.starts_with("<user_instructions>")
}

/// 列表扫描的累积状态。
#[derive(Default)]
struct ClaudeMeta {
    session_id: Option<String>,
    project_dir: Option<String>,
    created_at: Option<i64>,
    last_active_at: Option<i64>,
    first_user: Option<String>,
    last_text: Option<String>,
    custom_title: Option<String>,
    ai_title: Option<String>,
    message_count: u64,
    /// 会话最近一次出现的真实模型名（A1）；无真实模型时为 None（出参 null）。
    model: Option<String>,
    /// 成功解析的 JSON 行数；为 0 说明文件全是坏行 / 空文件，不应产出 meta。
    parsed_records: u64,
    /// Wave C · C1：列表级 token 汇总（`message.usage` 各字段累计；无 usage 时为 false）。
    usage_input: u64,
    usage_output: u64,
    usage_cache_read: u64,
    usage_cache_write: u64,
    usage_seen: bool,
}

/// 从 usage 对象读一个整数字段（兼容 snake_case / camelCase / OpenAI 命名）。
fn usage_field(usage: &Value, keys: &[&str]) -> Option<u64> {
    keys.iter()
        .find_map(|key| usage.get(*key).and_then(Value::as_u64))
}

/// 从一条 Claude Code 记录提取真实模型名（2026-12 真机核实）：
/// 优先 assistant `message.model`（新版可能是 `<synthetic>` 占位，必须跳过），
/// 其次 `api-request.params.model`（真实请求模型，如 `claude-opus-5-5`），
/// 最后兜底顶层 `model`。返回 trim 后的非空串；占位 / 缺失返回 None。
fn extract_model(value: &Value) -> Option<String> {
    let valid = |raw: &str| {
        let trimmed = raw.trim();
        !trimmed.is_empty() && !trimmed.starts_with('<')
    };
    if let Some(model) = value
        .get("message")
        .and_then(|message| message.get("model"))
        .and_then(Value::as_str)
    {
        if valid(model) {
            return Some(model.trim().to_string());
        }
    }
    if let Some(model) = value
        .get("params")
        .and_then(|params| params.get("model"))
        .and_then(Value::as_str)
    {
        if valid(model) {
            return Some(model.trim().to_string());
        }
    }
    if let Some(model) = value.get("model").and_then(Value::as_str) {
        if valid(model) {
            return Some(model.trim().to_string());
        }
    }
    None
}

impl ClaudeMeta {
    /// Wave C · C1：累计消息自带 usage（列表级 token 汇总）。
    ///
    /// 只认 `message.usage` / 顶层 `usage` 里真实存在的字段；一个都没有 ⇒ 不标记
    /// `usage_seen`（列表不输出 usage 键，前端显示 `—` 而不是 0）。
    fn ingest_usage(&mut self, value: &Value) {
        let Some(usage) = value
            .get("message")
            .and_then(|message| message.get("usage"))
            .or_else(|| value.get("usage"))
        else {
            return;
        };
        let input = usage_field(usage, &["input_tokens", "inputTokens", "prompt_tokens"]);
        let output = usage_field(usage, &["output_tokens", "outputTokens", "completion_tokens"]);
        let cache_read = usage_field(
            usage,
            &["cache_read_input_tokens", "cacheReadTokens", "cached_tokens"],
        );
        let cache_write = usage_field(
            usage,
            &["cache_creation_input_tokens", "cacheWriteTokens"],
        );
        if input.is_none() && output.is_none() && cache_read.is_none() && cache_write.is_none() {
            return;
        }
        self.usage_seen = true;
        self.usage_input += input.unwrap_or(0);
        self.usage_output += output.unwrap_or(0);
        self.usage_cache_read += cache_read.unwrap_or(0);
        self.usage_cache_write += cache_write.unwrap_or(0);
    }

    fn ingest(&mut self, value: &Value) {
        self.parsed_records += 1;
        self.ingest_usage(value);
        // A1：最后一个有效值胜出（<synthetic> 占位不会覆盖已捕获的真实模型）。
        if let Some(model) = extract_model(value) {
            self.model = Some(model);
        }
        if self.session_id.is_none() {
            self.session_id = value
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_string);
        }
        if self.project_dir.is_none() {
            self.project_dir = value
                .get("cwd")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }
        if let Some(ts) = value.get("timestamp").and_then(parse_ts) {
            self.created_at = Some(self.created_at.map_or(ts, |old| old.min(ts)));
            self.last_active_at = Some(self.last_active_at.map_or(ts, |old| old.max(ts)));
        }
        match value.get("type").and_then(Value::as_str) {
            Some("custom-title") => {
                if self.custom_title.is_none() {
                    self.custom_title = value
                        .get("customTitle")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
            }
            Some("ai-title") if self.ai_title.is_none() => {
                self.ai_title = value
                    .get("aiTitle")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
            }
            _ => {}
        }

        let Some(message) = value.get("message") else {
            return;
        };
        let role = message.get("role").and_then(Value::as_str).unwrap_or("");
        if role != "user" && role != "assistant" {
            return;
        }
        self.message_count += 1;

        let text = extract_plain_text(message.get("content").unwrap_or(&Value::Null));
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if role == "user" && self.first_user.is_none() && !is_injected_text(trimmed) {
            self.first_user = Some(trimmed.to_string());
        }
        // 最后一条有正文的 user/assistant 消息作为摘要预览（assistant 通常在后面，自然覆盖）。
        self.last_text = Some(trimmed.to_string());
    }

    fn into_meta(self, path: &Path) -> Option<Value> {
        let session_id = self
            .session_id
            .or_else(|| path.file_stem().and_then(|s| s.to_str()).map(str::to_string))?;

        let title = self
            .custom_title
            .or(self.first_user)
            .or(self.ai_title)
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
            json!(format!("claude --resume {session_id}")),
        );
        meta.insert("messageCount".into(), json!(self.message_count));
        if self.usage_seen {
            meta.insert(
                "usage".into(),
                json!({
                    "inputTokens": self.usage_input,
                    "outputTokens": self.usage_output,
                    "cacheReadTokens": self.usage_cache_read,
                    "cacheWriteTokens": self.usage_cache_write,
                    "totalTokens": self.usage_input
                        + self.usage_output
                        + self.usage_cache_read
                        + self.usage_cache_write,
                }),
            );
        }
        // A1：始终输出 model 键（无真实模型时为 null），前端按 `model ?? null` 消费。
        meta.insert("model".into(), json!(self.model));
        Some(Value::Object(meta))
    }
}

/// 扫描单个 Claude 会话文件；非会话文件返回 `None`。
pub(crate) fn scan_file(path: &Path) -> Option<Value> {
    if is_skip_file(path) {
        return None;
    }
    let mut state = ClaudeMeta::default();
    for_each_jsonl(path, |value| state.ingest(value)).ok()?;
    if state.parsed_records == 0 {
        return None;
    }
    state.into_meta(path)
}

/// 从 Claude `content`（块数组 / 单个 image 对象）抽取图片块。
///
/// 对齐 cc-switch `providers/claude.rs::image_ref`：
/// - `{type:"image", source:{type:"base64", media_type, data}}` → 内联占位块
///   （装饰阶段改写为 opaque `agent_image` 引用，`agent_sessions_image` 回取 base64）；
/// - `source.type=="file"` 且带 `path`/`file_path` → 本地文件块（由 image 命令做安全校验）。
fn extract_claude_image_blocks(content: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let items: Vec<&Value> = match content {
        Value::Array(items) => items.iter().collect(),
        Value::Object(_) => vec![content],
        _ => return out,
    };
    for item in items {
        if item.get("type").and_then(Value::as_str) != Some("image") {
            continue;
        }
        let Some(source) = item.get("source").and_then(Value::as_object) else {
            continue;
        };
        let media_type = source
            .get("media_type")
            .and_then(Value::as_str)
            .unwrap_or("image/png");
        match source.get("type").and_then(Value::as_str) {
            Some("base64") => {
                if let Some(data) = source.get("data").and_then(Value::as_str) {
                    if !data.is_empty() {
                        out.push(super::content::inline_image_block(media_type, data, None));
                    }
                }
            }
            Some("file") => {
                let path = source
                    .get("path")
                    .or_else(|| source.get("file_path"))
                    .and_then(Value::as_str);
                if let Some(path) = path {
                    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    let mt = super::content::image_media_type_from_ext(Path::new(path));
                    out.push(super::content::local_image_block(path, mt, size, None));
                }
            }
            _ => {}
        }
    }
    out
}

/// 读取 Claude 会话消息，归一化为简化 blocks：text / thinking / tool_call / tool_result / image。
pub(crate) fn parse_messages(path: &Path) -> Result<(Vec<Value>, Option<Value>), String> {
    let mut messages: Vec<Value> = Vec::new();
    let mut session_id: Option<String> = None;
    let mut project_dir: Option<String> = None;
    let mut session_model: Option<String> = None;
    let mut turn = 0u32;

    for_each_jsonl(path, |value| {
        if session_id.is_none() {
            session_id = value
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_string);
        }
        if project_dir.is_none() {
            project_dir = value
                .get("cwd")
                .and_then(Value::as_str)
                .map(str::to_string);
        }
        // A1：详情路径同样收集会话级模型（含无 message 的 api-request 记录）。
        if let Some(model) = extract_model(value) {
            session_model = Some(model);
        }

        let Some(message) = value.get("message") else {
            return;
        };
        let role = message.get("role").and_then(Value::as_str).unwrap_or("");
        if role != "user" && role != "assistant" {
            return;
        }

        let ts = value.get("timestamp").and_then(parse_ts);
        let id = value.get("uuid").and_then(Value::as_str).map(str::to_string);
        let mut blocks: Vec<Value> = Vec::new();
        let mut plain = String::new();

        if let Some(content) = message.get("content") {
            match content {
                Value::String(text) => {
                    if !text.trim().is_empty() {
                        blocks.push(json!({ "type": "text", "text": text }));
                        plain.push_str(text);
                    }
                }
                Value::Array(items) => {
                    for item in items {
                        match item.get("type").and_then(Value::as_str) {
                            Some("text") => {
                                let text = item.get("text").and_then(Value::as_str).unwrap_or("");
                                if !text.is_empty() {
                                    blocks.push(json!({ "type": "text", "text": text }));
                                    plain.push_str(text);
                                    plain.push('\n');
                                }
                            }
                            Some("thinking") => {
                                let text = item
                                    .get("thinking")
                                    .and_then(Value::as_str)
                                    .or_else(|| item.get("text").and_then(Value::as_str))
                                    .unwrap_or("");
                                if !text.is_empty() {
                                    blocks.push(json!({ "type": "thinking", "text": text }));
                                }
                            }
                            Some("tool_use") => {
                                let name = item.get("name").and_then(Value::as_str).unwrap_or("unknown");
                                let call_id = item.get("id").and_then(Value::as_str).unwrap_or("");
                                let input = item.get("input").cloned().unwrap_or_else(|| json!({}));
                                blocks.push(json!({
                                    "type": "tool_call",
                                    "id": call_id,
                                    "name": name,
                                    "input": input,
                                }));
                            }
                            Some("tool_result") => {
                                let call_id =
                                    item.get("tool_use_id").and_then(Value::as_str).unwrap_or("");
                                let text = extract_plain_text(
                                    item.get("content").unwrap_or(&Value::Null),
                                );
                                let is_error =
                                    item.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                                blocks.push(json!({
                                    "type": "tool_result",
                                    "callId": call_id,
                                    "text": text,
                                    "isError": is_error,
                                }));
                                // tool_result.content 可能是图片数组（Claude 工具返回图片）。
                                blocks.extend(extract_claude_image_blocks(
                                    item.get("content").unwrap_or(&Value::Null),
                                ));
                            }
                            Some("image") => {
                                // 用户 / 助手消息 content 数组里的直接图片块。
                                blocks.extend(extract_claude_image_blocks(item));
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }

        if blocks.is_empty() && plain.trim().is_empty() {
            return;
        }

        // 同一轮 user 消息递增生成 turnId（assistant 消息不单独编号，前端按顺序渲染即可）。
        let turn_id = if role == "user" {
            turn += 1;
            Some(format!("t{turn}"))
        } else {
            None
        };

        let mut meta = Map::new();
        if let Some(model) = message.get("model").and_then(Value::as_str) {
            meta.insert("model".into(), json!(model));
        }
        if let Some(usage) = message.get("usage").and_then(Value::as_object) {
            let mut tokens = Map::new();
            for (source, target) in [
                ("input_tokens", "inputTokens"),
                ("output_tokens", "outputTokens"),
                ("cache_read_input_tokens", "cacheReadTokens"),
                ("cache_creation_input_tokens", "cacheWriteTokens"),
            ] {
                if let Some(n) = usage.get(source).and_then(Value::as_u64) {
                    tokens.insert(target.into(), json!(n));
                }
            }
            if !tokens.is_empty() {
                meta.insert("tokens".into(), Value::Object(tokens));
            }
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
        if !blocks.is_empty() {
            msg.insert("blocks".into(), json!(blocks));
        } else {
            msg.insert("content".into(), json!(plain.trim()));
        }
        if !meta.is_empty() {
            msg.insert("meta".into(), Value::Object(meta));
        }
        messages.push(Value::Object(msg));
    })
    .map_err(|e| format!("读取 Claude 会话文件失败：{e}"))?;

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

    fn write_session(dir: &Path, name: &str, content: &str) -> PathBuf {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn scan_aggregates_message_usage_for_list() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("projects");
        let jsonl = [
            r#"{"type":"assistant","sessionId":"u1","timestamp":"2026-03-06T10:00:00Z","message":{"role":"assistant","content":[{"type":"text","text":"a"}],"usage":{"input_tokens":100,"output_tokens":20,"cache_read_input_tokens":30,"cache_creation_input_tokens":5}}}"#,
            r#"{"type":"assistant","sessionId":"u1","timestamp":"2026-03-06T10:01:00Z","message":{"role":"assistant","content":[{"type":"text","text":"b"}],"usage":{"input_tokens":10,"output_tokens":2}}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "u/u1.jsonl", &jsonl);
        let meta = scan_file(&path).expect("应解析出会话");
        assert_eq!(meta["usage"]["inputTokens"], 110);
        assert_eq!(meta["usage"]["outputTokens"], 22);
        assert_eq!(meta["usage"]["cacheReadTokens"], 30);
        assert_eq!(meta["usage"]["cacheWriteTokens"], 5);
        assert_eq!(meta["usage"]["totalTokens"], 167);

        // 没有任何 usage 的会话不输出该键（前端显示 `—`，不造 0）。
        let no_usage = write_session(
            &root,
            "v/v1.jsonl",
            r#"{"type":"user","sessionId":"v1","timestamp":"2026-03-06T10:00:00Z","message":{"role":"user","content":"hi"}}"#,
        );
        let plain = scan_file(&no_usage).unwrap();
        assert!(plain.get("usage").is_none());
    }

    #[test]
    fn scan_parses_meta_title_timestamp_and_count() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("projects");
        let jsonl = [
            r#"{"type":"user","sessionId":"sess-1","cwd":"/proj/demo","timestamp":"2026-03-06T10:00:00Z","message":{"role":"user","content":"帮我修个 bug"}}"#,
            r#"{"type":"assistant","sessionId":"sess-1","timestamp":"2026-03-06T10:01:00Z","message":{"role":"assistant","content":[{"type":"text","text":"好的"}]}}"#,
            r#"{"type":"user","sessionId":"sess-1","timestamp":"2026-03-06T10:02:00Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "demo/sess-1.jsonl", &jsonl);

        let meta = scan_file(&path).expect("应解析出会话");
        assert_eq!(meta["providerId"], "claude");
        assert_eq!(meta["sessionId"], "sess-1");
        assert_eq!(meta["title"], "帮我修个 bug");
        assert_eq!(meta["projectDir"], "/proj/demo");
        assert_eq!(meta["createdAt"], 1_772_791_200_000_i64);
        assert_eq!(meta["lastActiveAt"], 1_772_791_320_000_i64);
        assert_eq!(meta["messageCount"], 3);
        assert_eq!(meta["resumeCommand"], "claude --resume sess-1");
        assert_eq!(
            meta["sourcePath"],
            Value::String(path.to_string_lossy().into_owned())
        );
    }

    #[test]
    fn scan_prefers_custom_title_and_falls_back_to_dirname() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("projects");
        let jsonl = r#"{"type":"custom-title","sessionId":"s2","customTitle":"我的标题","timestamp":"2026-03-06T10:00:00Z"}"#;
        let path = write_session(&root, "my-proj/s2.jsonl", jsonl);
        let meta = scan_file(&path).unwrap();
        assert_eq!(meta["title"], "我的标题");

        // 无任何用户消息 / 标题时回退项目目录名
        let jsonl2 = r#"{"sessionId":"s3","cwd":"/proj/hello","timestamp":"2026-03-06T10:00:00Z"}"#;
        let path2 = write_session(&root, "hello/s3.jsonl", jsonl2);
        let meta2 = scan_file(&path2).unwrap();
        assert_eq!(meta2["title"], "hello");
    }

    #[test]
    fn scan_truncates_long_first_user_message() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("projects");
        let long = "字".repeat(200);
        let jsonl = format!(
            r#"{{"sessionId":"s4","cwd":"/p","timestamp":"2026-03-06T10:00:00Z","message":{{"role":"user","content":"{long}"}}}}"#
        );
        let path = write_session(&root, "p/s4.jsonl", &jsonl);
        let meta = scan_file(&path).unwrap();
        let title = meta["title"].as_str().unwrap();
        assert!(title.ends_with("..."));
        assert_eq!(title.chars().count(), TITLE_MAX_CHARS + 3);
    }

    #[test]
    fn scan_skips_agent_subagent_files_and_bad_lines() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("projects");
        let path = write_session(&root, "p/agent-abc.jsonl", r#"{"sessionId":"x"}"#);
        assert!(scan_file(&path).is_none());

        let bad = write_session(&root, "p/bad.jsonl", "{not json\n");
        assert!(scan_file(&bad).is_none());
    }

    #[test]
    fn messages_normalize_text_tool_call_and_result() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("projects");
        let jsonl = [
            r#"{"type":"user","uuid":"u1","sessionId":"s1","timestamp":"2026-03-06T10:00:00Z","message":{"role":"user","content":"运行测试"}}"#,
            r#"{"type":"assistant","uuid":"a1","sessionId":"s1","timestamp":"2026-03-06T10:00:01Z","message":{"role":"assistant","model":"claude-test","usage":{"input_tokens":10,"output_tokens":5},"content":[{"type":"text","text":"好的"},{"type":"tool_use","id":"toolu_1","name":"Bash","input":{"command":"cargo test"}}]}}"#,
            r#"{"type":"user","uuid":"u2","sessionId":"s1","timestamp":"2026-03-06T10:00:02Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"ok","is_error":false}]}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "p/s1.jsonl", &jsonl);

        let (messages, meta) = parse_messages(&path).unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[0]["blocks"][0]["type"], "text");
        assert_eq!(messages[0]["turnId"], "t1");

        let assistant = &messages[1];
        assert_eq!(assistant["blocks"][0]["type"], "text");
        assert_eq!(assistant["blocks"][1]["type"], "tool_call");
        assert_eq!(assistant["blocks"][1]["name"], "Bash");
        assert_eq!(assistant["meta"]["model"], "claude-test");
        assert_eq!(assistant["meta"]["tokens"]["inputTokens"], 10);

        let result = &messages[2];
        assert_eq!(result["blocks"][0]["type"], "tool_result");
        assert_eq!(result["blocks"][0]["callId"], "toolu_1");
        assert_eq!(result["blocks"][0]["text"], "ok");
        assert_eq!(meta.unwrap()["sessionId"], "s1");
    }

    #[test]
    fn scan_captures_real_model_and_skips_synthetic_placeholder() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("projects");
        // 新版真机形态：api-request.params.model 是真模型；assistant.message.model=<synthetic> 占位。
        let jsonl = [
            r#"{"type":"api-request","sessionId":"s9","timestamp":"2026-12-20T10:00:00Z","params":{"model":"claude-opus-5-5"}}"#,
            r#"{"type":"assistant","sessionId":"s9","timestamp":"2026-12-20T10:00:01Z","message":{"role":"assistant","model":"<synthetic>","content":[{"type":"text","text":"ok"}]}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "p/s9.jsonl", &jsonl);
        let meta = scan_file(&path).expect("应解析出会话");
        assert_eq!(meta["model"], "claude-opus-5-5");

        // 详情路径顶层 meta 也带会话级 model。
        let (_, detail_meta) = parse_messages(&path).unwrap();
        assert_eq!(detail_meta.unwrap()["model"], "claude-opus-5-5");

        // 无任何真实模型时输出 null（不是缺键）。
        let no_model = write_session(
            &root,
            "p/s10.jsonl",
            r#"{"type":"user","sessionId":"s10","message":{"role":"user","content":"hi"}}"#,
        );
        let meta10 = scan_file(&no_model).unwrap();
        assert!(meta10["model"].is_null());
    }
}
