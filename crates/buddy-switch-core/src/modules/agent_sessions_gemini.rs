//! Gemini / Antigravity 会话解析（首版口径，2026-12 真机核实）。
//!
//! 落盘位置：`~/.gemini/antigravity/brain/<brain-uuid>/.system_generated/logs/`。
//! 每个 brain 目录下有两份转录：`transcript.jsonl`（精简 / 实时）与
//! `transcript_full.jsonl`（完整），**二者内容同源**，列表扫描时只取完整份，避免同一会话重复。
//! 同目录树里的 `000000xx.jsonl` 是步骤产物（非会话转录），本扫描器按文件名前缀过滤。
//!
//! 每行一条 JSON 记录（真机抽样）：
//! - `source`：`USER_EXPLICIT` / `MODEL`；`type`：`USER_INPUT` / `PLANNER_RESPONSE` / `GENERIC`；
//! - `created_at`：RFC3339；`content`：用户请求或模型文本；
//! - MODEL 步顶层 `model`（如 `gemini-4-hydrogen-high`，仅部分步携带，首个非空值胜出）；
//! - `input_tokens` / `output_tokens` / `cache_read_tokens`；可选 `thinking`、`tool_calls`
//!   （`{ name, args }`，`args` 为对象；个别版本用字符串 `arguments`）。
//!
//! 取舍：只做单遍顺序扫描；标题取首条真实用户请求（剥掉 `<USER_REQUEST>` 包裹与
//! `<ADDITIONAL_METADATA>` / `<USER_SETTINGS_CHANGE>` 注入块）；不伪造 CLI resume 命令
//! （Antigravity 为 GUI，无稳定 `gemini --resume` 契约），故 meta 不输出 `resumeCommand`。

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::{extract_plain_text, for_each_jsonl, parse_ts, truncate_chars};

pub(crate) const PROVIDER_ID: &str = "gemini";
pub(crate) const LABEL: &str = "Gemini / Antigravity";

const TITLE_MAX_CHARS: usize = 80;
const SUMMARY_MAX_CHARS: usize = 160;

/// Gemini / Antigravity 扫描根：`~/.gemini/antigravity/brain`。
pub(crate) fn roots(home: &Path) -> Vec<PathBuf> {
    vec![home.join(".gemini").join("antigravity").join("brain")]
}

/// 定向枚举：按文档化布局 `<brain>/<uuid>/.system_generated/logs/{transcript.jsonl,transcript_full.jsonl}`
/// 直接探测两份转录，不再对 brain 全量递归。
///
/// 真机 brain 下除 uuid 目录外还有 `tempmediaStorage` 等构建 / 缓存目录（数百个子目录、上千个
/// 非转录文件），旧的全量 `read_dir` 递归遍历是 list 阶段最大单点。这里只读 brain 一级子目录，
/// 对每个目录拼出 logs 路径后用 `metadata` 判文件存在；两份转录同时存在时由 [`scan_file`] 按
/// 完整份去重，与旧递归扫描语义一致。
///
/// 覆盖范围：文档化布局 `<uuid>/.system_generated/logs/transcript{,_full}.jsonl`。非标准嵌套
/// 布局（转录被放到其它层级目录）不在覆盖范围内；若后续发现新布局，需在此补充探测路径。
pub(crate) fn collect_transcripts(home: &Path, out: &mut Vec<PathBuf>) {
    let brain = home
        .join(".gemini")
        .join("antigravity")
        .join("brain");
    let Ok(entries) = fs::read_dir(brain) else {
        return; // brain 不存在 / 无权限：当作空清单
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let logs = path.join(".system_generated").join("logs");
        for name in ["transcript_full.jsonl", "transcript.jsonl"] {
            let candidate = logs.join(name);
            if candidate.is_file() {
                out.push(candidate);
            }
        }
    }
}

/// 仅识别会话转录文件名；步骤产物 `000000xx.jsonl` 等返回 `None`。
fn transcript_kind(path: &Path) -> Option<&'static str> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name == "transcript_full.jsonl" {
        Some("full")
    } else if name == "transcript.jsonl" {
        Some("short")
    } else {
        None
    }
}

/// 列表索引缓存的额外依赖：精简份 `transcript.jsonl` 是否被跳过，取决于同目录
/// 完整份 `transcript_full.jsonl` 是否存在；把完整份指纹并入缓存，增删都会失效。
pub(crate) fn list_cache_deps(path: &Path) -> Vec<PathBuf> {
    if transcript_kind(path) == Some("short") {
        if let Some(parent) = path.parent() {
            return vec![parent.join("transcript_full.jsonl")];
        }
    }
    Vec::new()
}

/// 从转录路径反推 brain UUID：`.../brain/<uuid>/.system_generated/logs/transcript.jsonl`。
fn brain_session_id(path: &Path) -> Option<String> {
    let mut dir = path.parent();
    while let Some(d) = dir {
        let parent_is_brain = d
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            == Some("brain");
        if parent_is_brain {
            return d.file_name().and_then(|n| n.to_str()).map(str::to_string);
        }
        dir = d.parent();
    }
    path.file_stem().and_then(|s| s.to_str()).map(str::to_string)
}

/// 从用户消息原文抽取真实请求文本：优先 `<USER_REQUEST>...</USER_REQUEST>` 包裹，
/// 否则去掉常见注入块后整体 trim。
fn extract_user_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(start) = trimmed.find("<USER_REQUEST>") {
        let after = &trimmed[start + "<USER_REQUEST>".len()..];
        if let Some(end) = after.find("</USER_REQUEST>") {
            return after[..end].trim().to_string();
        }
    }
    trimmed.to_string()
}

/// 列表扫描累积状态。
#[derive(Default)]
struct GeminiMeta {
    session_id: Option<String>,
    created_at: Option<i64>,
    last_active_at: Option<i64>,
    first_user: Option<String>,
    last_text: Option<String>,
    message_count: u64,
    model: Option<String>,
    parsed_records: u64,
}

impl GeminiMeta {
    fn ingest(&mut self, value: &Value) {
        self.parsed_records += 1;
        if let Some(model) = value.get("model").and_then(Value::as_str) {
            let model = model.trim();
            if !model.is_empty() && !model.starts_with('<') && self.model.is_none() {
                self.model = Some(model.to_string());
            }
        }
        if let Some(ts) = value.get("created_at").and_then(parse_ts) {
            self.created_at = Some(self.created_at.map_or(ts, |old| old.min(ts)));
            self.last_active_at = Some(self.last_active_at.map_or(ts, |old| old.max(ts)));
        }

        let source = value.get("source").and_then(Value::as_str).unwrap_or("");
        let content = value
            .get("content")
            .map(extract_plain_text)
            .unwrap_or_default();
        let has_tool_calls = value
            .get("tool_calls")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        let text = content.trim();
        if text.is_empty() && !has_tool_calls {
            return;
        }
        self.message_count += 1;

        if source == "USER_EXPLICIT" {
            let user_text = extract_user_text(text);
            if self.first_user.is_none() && !user_text.trim().is_empty() {
                self.first_user = Some(user_text);
            }
        }
        if !text.is_empty() {
            self.last_text = Some(text.to_string());
        }
    }

    fn into_meta(self, path: &Path) -> Option<Value> {
        let session_id = self
            .session_id
            .or_else(|| brain_session_id(path))
            .or_else(|| path.file_stem().and_then(|s| s.to_str()).map(str::to_string))?;

        let title = self
            .first_user
            .as_deref()
            .map(|t| truncate_chars(t, TITLE_MAX_CHARS));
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
        if let Some(created_at) = self.created_at {
            meta.insert("createdAt".into(), json!(created_at));
        }
        if let Some(last_active_at) = self.last_active_at {
            meta.insert("lastActiveAt".into(), json!(last_active_at));
        }
        meta.insert("sourcePath".into(), json!(path.to_string_lossy()));
        meta.insert("messageCount".into(), json!(self.message_count));
        // 始终输出 model 键（无真实模型时为 null），前端按 `model ?? null` 消费。
        meta.insert("model".into(), json!(self.model));
        Some(Value::Object(meta))
    }
}

/// 扫描单个 Gemini 转录文件；非转录 / 重复精简版 / 空文件返回 `None`。
pub(crate) fn scan_file(path: &Path) -> Option<Value> {
    let kind = transcript_kind(path)?;
    if kind == "short"
        && path
            .parent()
            .map(|parent| parent.join("transcript_full.jsonl").exists())
            .unwrap_or(false)
    {
        // 完整份存在时跳过精简份，避免同一 brain 产出两条会话。
        return None;
    }

    let mut state = GeminiMeta::default();
    for_each_jsonl(path, |value| state.ingest(value)).ok()?;
    if state.parsed_records == 0 {
        return None;
    }
    state.into_meta(path)
}

/// 读取 Gemini 会话消息，归一化为简化 blocks：text / thinking / tool_call。
pub(crate) fn parse_messages(path: &Path) -> Result<(Vec<Value>, Option<Value>), String> {
    let mut messages: Vec<Value> = Vec::new();
    let mut session_id: Option<String> = None;
    let mut session_model: Option<String> = None;
    let mut turn = 0u32;

    for_each_jsonl(path, |value| {
        if session_id.is_none() {
            session_id = brain_session_id(path);
        }
        if let Some(model) = value.get("model").and_then(Value::as_str) {
            let model = model.trim();
            if !model.is_empty() && !model.starts_with('<') && session_model.is_none() {
                session_model = Some(model.to_string());
            }
        }

        let source = value.get("source").and_then(Value::as_str).unwrap_or("");
        let ts = value.get("created_at").and_then(parse_ts);
        let raw_content = value
            .get("content")
            .map(extract_plain_text)
            .unwrap_or_default();
        let content = raw_content.trim();
        let tool_calls = value
            .get("tool_calls")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let thinking = value
            .get("thinking")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty());

        if source == "USER_EXPLICIT" {
            let text = extract_user_text(content);
            if text.trim().is_empty() {
                return;
            }
            turn += 1;
            let mut msg = Map::new();
            msg.insert("role".into(), json!("user"));
            if let Some(ts) = ts {
                msg.insert("ts".into(), json!(ts));
            }
            msg.insert("turnId".into(), json!(format!("t{turn}")));
            msg.insert("content".into(), json!(text));
            messages.push(Value::Object(msg));
            return;
        }

        if source != "MODEL" {
            return;
        }

        let mut blocks: Vec<Value> = Vec::new();
        if let Some(thinking) = thinking {
            blocks.push(json!({ "type": "thinking", "text": thinking }));
        }
        if !content.is_empty() {
            blocks.push(json!({ "type": "text", "text": content }));
        }
        for call in tool_calls {
            let name = call
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let input = call
                .get("args")
                .cloned()
                .or_else(|| {
                    call.get("arguments")
                        .and_then(Value::as_str)
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                })
                .unwrap_or_else(|| json!({}));
            let mut block = Map::new();
            block.insert("type".into(), json!("tool_call"));
            block.insert("name".into(), json!(name));
            block.insert("input".into(), input);
            if let Some(id) = call.get("id").and_then(Value::as_str) {
                block.insert("id".into(), json!(id));
            }
            blocks.push(Value::Object(block));
        }
        if blocks.is_empty() {
            return;
        }

        let mut meta = Map::new();
        if let Some(model) = value.get("model").and_then(Value::as_str) {
            meta.insert("model".into(), json!(model));
        }
        let mut tokens = Map::new();
        for (source_key, target) in [
            ("input_tokens", "inputTokens"),
            ("output_tokens", "outputTokens"),
            ("cache_read_tokens", "cacheReadTokens"),
        ] {
            if let Some(n) = value.get(source_key).and_then(Value::as_u64) {
                tokens.insert(target.into(), json!(n));
            }
        }
        if !tokens.is_empty() {
            meta.insert("tokens".into(), Value::Object(tokens));
        }

        let mut msg = Map::new();
        msg.insert("role".into(), json!("assistant"));
        if let Some(ts) = ts {
            msg.insert("ts".into(), json!(ts));
        }
        msg.insert("blocks".into(), json!(blocks));
        if !meta.is_empty() {
            msg.insert("meta".into(), Value::Object(meta));
        }
        messages.push(Value::Object(msg));
    })
    .map_err(|e| format!("读取 Gemini 会话文件失败：{e}"))?;

    let meta = json!({
        "providerId": PROVIDER_ID,
        "sessionId": session_id,
        "model": session_model,
    });
    Ok((messages, Some(meta)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_transcript(dir: &Path, brain: &str, name: &str, content: &str) -> PathBuf {
        let logs = dir
            .join(".gemini")
            .join("antigravity")
            .join("brain")
            .join(brain)
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&logs).unwrap();
        let path = logs.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    const SAMPLE: &str = "\
{\"step_index\":0,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"status\":\"DONE\",\"created_at\":\"2026-12-15T10:22:47Z\",\"content\":\"<USER_REQUEST>\\n你好\\n</USER_REQUEST>\\n<ADDITIONAL_METADATA>\\nlocal time\\n</ADDITIONAL_METADATA>\"}
{\"step_index\":1,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"created_at\":\"2026-12-15T10:22:48Z\",\"model\":\"gemini-4-hydrogen-high\",\"input_tokens\":18239,\"cache_read_tokens\":0,\"output_tokens\":38,\"content\":\"你好！请问有什么我可以帮你的吗？\"}
{\"step_index\":2,\"source\":\"MODEL\",\"type\":\"GENERIC\",\"status\":\"DONE\",\"created_at\":\"2026-12-15T10:22:49Z\",\"content\":\"Created At: ...\"}";

    #[test]
    fn scan_parses_model_title_timestamps_and_count() {
        let dir = tempdir().unwrap();
        let path = write_transcript(dir.path(), "brain-uuid-1", "transcript.jsonl", SAMPLE);

        let meta = scan_file(&path).expect("应解析出 Gemini 会话");
        assert_eq!(meta["providerId"], "gemini");
        assert_eq!(meta["sessionId"], "brain-uuid-1");
        assert_eq!(meta["model"], "gemini-4-hydrogen-high");
        assert_eq!(meta["title"], "你好");
        assert_eq!(meta["messageCount"], 3);
        assert_eq!(meta["createdAt"], 1_797_330_167_000_i64);
        assert_eq!(meta["lastActiveAt"], 1_797_330_169_000_i64);
        assert_eq!(
            meta["sourcePath"],
            Value::String(path.to_string_lossy().into_owned())
        );
        // 不伪造 resume 命令。
        assert!(meta.get("resumeCommand").is_none());
    }

    #[test]
    fn scan_dedups_short_transcript_when_full_exists() {
        let dir = tempdir().unwrap();
        let short = write_transcript(dir.path(), "b1", "transcript.jsonl", SAMPLE);
        let full = write_transcript(dir.path(), "b1", "transcript_full.jsonl", SAMPLE);

        // 精简份在完整份存在时跳过。
        assert!(scan_file(&short).is_none());
        // 完整份正常解析。
        let meta = scan_file(&full).expect("完整转录应解析");
        assert_eq!(meta["sessionId"], "b1");
    }

    #[test]
    fn scan_ignores_numbered_step_files_and_bad_lines() {
        let dir = tempdir().unwrap();
        let logs = dir
            .path()
            .join(".gemini")
            .join("antigravity")
            .join("brain")
            .join("b2")
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&logs).unwrap();
        let numbered = logs.join("00000000.jsonl");
        fs::write(&numbered, r#"{"step_index":0,"source":"MODEL","model":"x"}"#).unwrap();
        assert!(scan_file(&numbered).is_none());

        let bad = write_transcript(dir.path(), "b3", "transcript.jsonl", "{not json\n");
        assert!(scan_file(&bad).is_none());
    }

    #[test]
    fn enumerate_targets_full_and_short_transcripts() {
        let dir = tempdir().unwrap();
        let short = write_transcript(dir.path(), "b1", "transcript.jsonl", SAMPLE);
        let full = write_transcript(dir.path(), "b1", "transcript_full.jsonl", SAMPLE);

        let mut files = Vec::new();
        collect_transcripts(dir.path(), &mut files);
        // 定向枚举同时列出两份；scan_file 按完整份去重（精简份被跳过）。
        assert!(files.contains(&short));
        assert!(files.contains(&full));
        assert_eq!(files.len(), 2);
        assert!(scan_file(&short).is_none());
        assert!(scan_file(&full).is_some());
    }

    #[test]
    fn enumerate_collects_only_short_transcript() {
        let dir = tempdir().unwrap();
        let short = write_transcript(dir.path(), "b1", "transcript.jsonl", SAMPLE);

        let mut files = Vec::new();
        collect_transcripts(dir.path(), &mut files);
        assert_eq!(files, vec![short.clone()]);
        assert!(scan_file(&short).is_some());
    }

    #[test]
    fn enumerate_mixed_full_and_short_across_brains() {
        let dir = tempdir().unwrap();
        let full = write_transcript(dir.path(), "b1", "transcript_full.jsonl", SAMPLE);
        let short = write_transcript(dir.path(), "b2", "transcript.jsonl", SAMPLE);

        let mut files = Vec::new();
        collect_transcripts(dir.path(), &mut files);
        assert_eq!(files.len(), 2);
        assert!(files.contains(&full));
        assert!(files.contains(&short));
    }

    #[test]
    fn enumerate_ignores_other_jsonl_under_brain() {
        let dir = tempdir().unwrap();
        let logs = dir
            .path()
            .join(".gemini")
            .join("antigravity")
            .join("brain")
            .join("b1")
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&logs).unwrap();
        // 步骤产物 / 嵌套目录里的 jsonl 都不应被定向枚举收进来。
        fs::write(logs.join("00000000.jsonl"), r#"{"source":"MODEL"}"#).unwrap();
        let nested = logs.join("scratch").join("extra.jsonl");
        fs::create_dir_all(nested.parent().unwrap()).unwrap();
        fs::write(&nested, r#"{"source":"MODEL"}"#).unwrap();
        // 非 uuid 形态的缓存目录（真机 tempmediaStorage）同样不递归。
        let media = dir
            .path()
            .join(".gemini")
            .join("antigravity")
            .join("brain")
            .join("tempmediaStorage");
        fs::create_dir_all(&media).unwrap();
        fs::write(media.join("cached.jsonl"), r#"{"source":"MODEL"}"#).unwrap();

        let mut files = Vec::new();
        collect_transcripts(dir.path(), &mut files);
        assert!(files.is_empty(), "非 transcript*.jsonl 一律不收：{files:?}");
    }

    #[test]
    fn messages_normalize_user_assistant_tool_call_and_tokens() {
        let dir = tempdir().unwrap();
        let jsonl = [
            r#"{"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":"2026-12-15T10:22:47Z","content":"<USER_REQUEST>运行测试</USER_REQUEST>"}"#,
            r#"{"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-12-15T10:22:48Z","model":"gemini-4-hydrogen-high","input_tokens":100,"output_tokens":20,"cache_read_tokens":5,"thinking":"先规划","content":"好的","tool_calls":[{"name":"run_command","args":{"CommandLine":"cargo test"}}]}"#,
        ]
        .join("\n");
        let path = write_transcript(dir.path(), "b4", "transcript.jsonl", &jsonl);

        let (messages, meta) = parse_messages(&path).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[0]["content"], "运行测试");
        assert_eq!(messages[0]["turnId"], "t1");

        let assistant = &messages[1];
        assert_eq!(assistant["role"], "assistant");
        let blocks = assistant["blocks"].as_array().unwrap();
        assert_eq!(blocks[0]["type"], "thinking");
        assert_eq!(blocks[1]["type"], "text");
        assert_eq!(blocks[2]["type"], "tool_call");
        assert_eq!(blocks[2]["name"], "run_command");
        assert_eq!(blocks[2]["input"]["CommandLine"], "cargo test");
        assert_eq!(assistant["meta"]["model"], "gemini-4-hydrogen-high");
        assert_eq!(assistant["meta"]["tokens"]["inputTokens"], 100);
        assert_eq!(assistant["meta"]["tokens"]["outputTokens"], 20);
        assert_eq!(assistant["meta"]["tokens"]["cacheReadTokens"], 5);

        let detail = meta.unwrap();
        assert_eq!(detail["providerId"], "gemini");
        assert_eq!(detail["sessionId"], "b4");
        assert_eq!(detail["model"], "gemini-4-hydrogen-high");
    }
}
