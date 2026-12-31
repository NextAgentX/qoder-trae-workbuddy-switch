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
//! 不读 `state_*.db` 的线程标题；支持 Codex 压缩 rollout（`rollout-*.jsonl.zst` /
//! `.jsonl.zstd`，经 [`for_each_jsonl`] 透明解压，列表 / 详情 / 搜索同一口径，压缩份不走
//! 尾部增量寻址）；不维护工具调用状态机（blocks 直接按记录类型简化输出）。

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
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

/// 去掉压缩后缀后的逻辑文件名（`.jsonl.zst` / `.jsonl.zstd` → `.jsonl`）。
fn logical_name(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let stripped = name
        .strip_suffix(".zstd")
        .or_else(|| name.strip_suffix(".zst"))
        .unwrap_or(name);
    Some(stripped.to_string())
}

/// 从文件名提取 UUID（`rollout-2026-03-06T10-00-00-<uuid>.jsonl[.zst]` 的最后 5 个 `-` 段）。
fn uuid_from_filename(path: &Path) -> Option<String> {
    let name = logical_name(path)?;
    let stem = name.strip_suffix(".jsonl").unwrap_or(&name);
    let parts: Vec<&str> = stem.split('-').collect();
    if parts.len() < 5 {
        return None;
    }
    let candidate = parts[parts.len() - 5..].join("-");
    uuid::Uuid::parse_str(&candidate).ok().map(|u| u.to_string())
}

/// 列表扫描的累积状态。
///
/// `Serialize / Deserialize` 用于把增量续扫状态落进列表索引缓存：追加写入的活跃会话
/// 下次列表只从旧长度偏移读尾部新增行，不必全量重扫整份大转录。
#[derive(Default, Serialize, Deserialize, Clone)]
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
    /// 已完整消费到的字节偏移（末条完整行结束位置）。增量续扫从这里 seek；
    /// 末尾半截行不推进该偏移，下次追加整行出现后会从这里重读补全。
    #[serde(default)]
    consumed_len: u64,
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

    #[allow(clippy::type_complexity)]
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

/// `session_index.jsonl` 标题映射缓存：按索引文件路径 + mtime/长度指纹。
/// 同目录多个会话文件共享同一份索引，避免逐文件重读同一份大索引。
#[allow(clippy::type_complexity)]
static THREAD_TITLE_CACHE: LazyLock<Mutex<HashMap<PathBuf, ((i64, u64), HashMap<String, String>)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// 从会话文件路径向上找最近的 `.codex` 目录，读取 `session_index.jsonl` 的线程标题映射。
///
/// 每行 `{ id, thread_name, updated_at }`；空 `id` / 空 `thread_name` 跳过，后写覆盖先写。
/// 文件缺失 / 全是坏行时返回空映射（标题回退首条用户消息 / 项目目录名）。
fn load_thread_titles(path: &Path) -> HashMap<String, String> {
    let Some(codex_dir) = path
        .ancestors()
        .find(|dir| dir.file_name().and_then(|name| name.to_str()) == Some(".codex"))
    else {
        return HashMap::new();
    };
    let index_path = codex_dir.join("session_index.jsonl");
    let fp = fs::metadata(&index_path).ok().map(|meta| {
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        (mtime_ms, meta.len())
    });
    if let Some(fp) = fp {
        if let Some((cached_fp, titles)) = THREAD_TITLE_CACHE.lock().unwrap().get(&index_path) {
            if *cached_fp == fp {
                return titles.clone();
            }
        }
    }
    let mut titles = HashMap::new();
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
    if let Some(fp) = fp {
        THREAD_TITLE_CACHE
            .lock()
            .unwrap()
            .insert(index_path, (fp, titles.clone()));
    }
    titles
}

/// 标题补全：`session_index.jsonl` 的 `thread_name` 优先于首条用户消息 / 项目目录名。
fn apply_thread_title(mut meta: Value, path: &Path) -> Value {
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
    meta
}

/// 回扫定位最后一条完整行结束位置（最后一个 `\n` 的下一个字节偏移）；
/// 文件末尾存在半截行时，返回偏移停在半截行之前，保证增量续扫能重读补全。
fn last_line_end_offset(path: &Path) -> Option<u64> {
    let file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 {
        return Some(0);
    }
    let mut pos = len;
    let mut file = file;
    let mut buf = [0u8; 4096];
    while pos > 0 {
        let start = len.saturating_sub(4096).min(pos);
        let chunk = (pos - start) as usize;
        file.seek(SeekFrom::Start(start)).ok()?;
        let n = file.read(&mut buf[..chunk]).ok()?;
        if n == 0 {
            break;
        }
        if let Some(rel) = buf[..n].iter().rposition(|&b| b == b'\n') {
            return Some(start + rel as u64 + 1);
        }
        pos = start;
    }
    Some(0)
}

/// 全量扫描：返回 `(列表 meta, 序列化增量状态)`；非会话 / 全坏行返回 `None`。
fn scan_full(path: &Path) -> Option<(Value, Value)> {
    let mut state = CodexMeta::default();
    for_each_jsonl(path, |value| state.ingest(value)).ok()?;
    if state.parsed_records == 0 {
        return None;
    }
    // 已消费偏移停在最后完整行结束处；末尾半截行不被计入，留给下次增量重读补全。
    // 压缩 rollout 无法按明文偏移寻址（增量入口对它恒返回 None 回退全量），偏移记 0。
    state.consumed_len = if super::is_compressed_transcript(path) {
        0
    } else {
        last_line_end_offset(path)?
    };
    let state_value = serde_json::to_value(&state).ok()?;
    let meta = state.into_meta(path)?;
    Some((apply_thread_title(meta, path), state_value))
}

/// 扫描单个 Codex rollout 文件；非会话文件返回 `None`。
pub(crate) fn scan_file(path: &Path) -> Option<Value> {
    scan_full(path).map(|(meta, _)| meta)
}

/// 全量扫描并保留增量续扫状态（供列表索引缓存落盘，下次追加只扫尾部）。
pub(crate) fn scan_with_state(path: &Path) -> Option<(Value, Value)> {
    scan_full(path)
}

/// 增量追加扫描：基于旧状态从 `consumed_len` 偏移读取尾部新增行并 ingest，返回 `(meta, 新状态)`。
///
/// 任何不满足增量条件的情况（旧状态反序列化失败 / 已无记录 / 文件变短 / seek 失败）返回 `None`，
/// 由调用方回退全量 `scan_file`。`old_len` 仅作签名兼容，实际 seek 偏移取状态内的 `consumed_len`，
/// 保证末尾半截行被跳过、下次追加整行出现后从同一位置重读补全。
pub(crate) fn scan_incremental(
    path: &Path,
    old_state: &Value,
    _old_len: u64,
) -> Option<(Value, Value)> {
    // 压缩 rollout 是整帧 zstd，不能按明文字节偏移做尾部增量：回退全量扫描。
    if super::is_compressed_transcript(path) {
        return None;
    }
    let mut state: CodexMeta = serde_json::from_value(old_state.clone()).ok()?;
    // 旧状态没有解析过记录：头部内容无法从尾部补回，回退全量。
    if state.parsed_records == 0 {
        return None;
    }

    let file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    // 文件变短 / 偏移越界：不是纯追加，回退全量。
    if len < state.consumed_len {
        return None;
    }

    let mut reader = BufReader::new(file);
    reader.seek(SeekFrom::Start(state.consumed_len)).ok()?;
    let mut buf: Vec<u8> = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {
                let trimmed = buf.trim_ascii();
                if trimmed.is_empty() {
                    // 空行：字节已消费，推进偏移；不产生记录。
                    state.consumed_len = reader.stream_position().ok()?;
                    continue;
                }
                // 末尾半截行（没有换行结束、当前仍是不完整记录）：不 ingest，也不推进状态；
                // 下次追加整行完整出现后，下次增量从同一旧偏移把整行读全再算。
                if !buf.ends_with(b"\n") {
                    break;
                }
                if let Ok(value) = serde_json::from_slice::<Value>(trimmed) {
                    state.ingest(&value);
                }
                // 坏行跳过，与全量扫描口径一致；但该行字节已消费，偏移照常推进。
                state.consumed_len = reader.stream_position().ok()?;
            }
            Err(_) => return None,
        }
    }

    let state_value = serde_json::to_value(&state).ok()?;
    let meta = state.into_meta(path)?;
    Some((apply_thread_title(meta, path), state_value))
}

/// 去掉 `file://` 前缀（兼容 Windows `file:///C:/...` 与 Unix `file:///home/...`）。
fn strip_file_url(url: &str) -> String {
    let Some(rest) = url.strip_prefix("file://") else {
        return url.to_string();
    };
    // Windows 盘符：file:///C:/x → /C:/x → C:/x。
    if rest.len() >= 3
        && rest.starts_with('/')
        && rest.as_bytes()[1].is_ascii_alphabetic()
        && rest.as_bytes()[2] == b':'
    {
        return rest[1..].to_string();
    }
    rest.to_string()
}

/// 从 Codex message content 数组抽取图片（对齐 cc-switch `providers/codex_items.rs::image_from_url`）：
/// - `input_image`/`image` + `image_url` 为 `data:image/...;base64,...` → 内联占位块；
/// - `image_url` 为 `file://` / 绝对路径 / Windows 盘符路径 → 本地文件块。
fn extract_codex_image_blocks(content: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let Some(items) = content.as_array() else {
        return out;
    };
    for item in items {
        let ty = item.get("type").and_then(Value::as_str).unwrap_or("");
        if ty != "input_image" && ty != "image" {
            continue;
        }
        let url = item.get("image_url").and_then(|u| {
            u.as_str()
                .map(str::to_string)
                .or_else(|| u.get("url").and_then(Value::as_str).map(str::to_string))
        });
        let Some(url) = url else {
            continue;
        };
        if let Some(rest) = url.strip_prefix("data:") {
            if let Some((meta, data)) = rest.split_once(',') {
                let media_type = meta
                    .split(';')
                    .next()
                    .filter(|m| !m.is_empty())
                    .unwrap_or("image/png");
                if !data.is_empty() {
                    out.push(super::content::inline_image_block(media_type, data, None));
                }
            }
        } else if url.starts_with("file://") || url.starts_with('/') || url.contains(":\\") {
            let path = strip_file_url(&url);
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let mt = super::content::image_media_type_from_ext(Path::new(&path));
            out.push(super::content::local_image_block(&path, mt, size, None));
        }
    }
    out
}

/// 注入型用户文本的前缀（AGENTS.md、环境上下文等，不是用户的提问）
const INJECTED_USER_PREFIXES: [&str; 4] = [
    "# AGENTS.md instructions",
    "<environment_context>",
    "<user_instructions>",
    "<turn_aborted>",
];
const VSCODE_CONTEXT_PREFIX: &str = "# Context from my IDE setup:";
const CODEX_REQUEST_MARKER: &str = "my request for codex";

/// 整段被同一个 XML 风格标签包住（`<recommended_plugins>…</recommended_plugins>` 之类）：
/// 是客户端注入的上下文，不是用户手打的提问。
fn is_wrapped_in_tag(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('<') else {
        return false;
    };
    let name: &str = rest
        .split(|c: char| c == '>' || c.is_whitespace())
        .next()
        .unwrap_or_default();
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && text.ends_with(&format!("</{name}>"))
}

/// VS Code 注入上下文里取最后一段 `# My request for Codex:` 后面的真人提问。
fn extract_codex_prompt_from_ide_context(text: &str) -> Option<String> {
    let normalized = text.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.lines().collect();
    let mut prompt: Option<String> = None;
    for (index, line) in lines.iter().enumerate() {
        let Some(inline_prompt) = codex_request_heading_payload(line) else {
            continue;
        };
        if !inline_prompt.is_empty() {
            prompt = Some(inline_prompt.to_string());
            continue;
        }
        let following = lines[index + 1..].join("\n").trim().to_string();
        prompt = (!following.is_empty()).then_some(following);
    }
    prompt
}

fn codex_request_heading_payload(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if !trimmed.starts_with('#') {
        return None;
    }
    let heading = trimmed.trim_start_matches('#').trim_start();
    let lowered = heading.to_ascii_lowercase();
    if !lowered.starts_with(CODEX_REQUEST_MARKER) {
        return None;
    }
    let suffix = heading[CODEX_REQUEST_MARKER.len()..].trim_start();
    if suffix.is_empty() {
        return Some("");
    }
    let separator = suffix.chars().next()?;
    if !matches!(separator, ':' | '：' | '-' | '—') {
        return None;
    }
    Some(
        suffix
            .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '：' | '-' | '—'))
            .trim(),
    )
}

/// 解码 Codex 工具输出 `payload.output`（对齐 cc-switch `OutputInfo::from_contents`）：
/// - 字符串：原样返回（旧版 shell 输出 JSON / 纯文本由前端阅读器剥离输出头与 metadata）；
/// - 数组：按顺序拼接各文本项（**无分隔符**），并把 `input_image` / `image` 项抽成 `ImageRef`。
fn decode_codex_output(output: Option<&Value>) -> (String, Vec<Value>) {
    match output {
        None | Some(Value::Null) => (String::new(), Vec::new()),
        Some(Value::String(s)) => (s.clone(), Vec::new()),
        Some(Value::Array(items)) => {
            let mut text = String::new();
            let mut images: Vec<Value> = Vec::new();
            for item in items {
                let ty = item.get("type").and_then(Value::as_str).unwrap_or("");
                if ty == "input_image" || ty == "image" {
                    for block in extract_codex_image_blocks(&Value::Array(vec![item.clone()])) {
                        if let Some(image) = block.get("image") {
                            images.push(image.clone());
                        }
                    }
                    continue;
                }
                if let Some(t) = item.get("text").and_then(Value::as_str) {
                    text.push_str(t);
                }
            }
            (text, images)
        }
        Some(other) => (other.to_string(), Vec::new()),
    }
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
                            // cc-switch codex.rs::on_agent_message：带 author 的是子 agent 活动，
                            // 归一为 event{kind:"subagent"}；无 author 才是主会话助手正文。
                            let author = payload
                                .get("author")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|a| !a.is_empty());
                            let mut msg = Map::new();
                            if let Some(author) = author {
                                let first = text.lines().next().unwrap_or(text).trim();
                                let event_text = format!("{author}: {first}");
                                msg.insert("role".into(), json!("event"));
                                if let Some(ts) = ts {
                                    msg.insert("ts".into(), json!(ts));
                                }
                                msg.insert(
                                    "blocks".into(),
                                    json!([{ "type": "event", "kind": "subagent", "text": event_text }]),
                                );
                            } else {
                                msg.insert("role".into(), json!("assistant"));
                                if let Some(ts) = ts {
                                    msg.insert("ts".into(), json!(ts));
                                }
                                msg.insert("blocks".into(), json!([{ "type": "text", "text": text }]));
                            }
                            messages.push(Value::Object(msg));
                        }
                    }
                } else if payload.get("type").and_then(Value::as_str)
                    == Some("turn_aborted")
                {
                    // cc-switch EventKind::Aborted：reason 缺失时用 interrupted。
                    let reason = match payload.get("reason") {
                        Some(Value::String(reason)) if !reason.trim().is_empty() => reason.clone(),
                        Some(other) if !other.is_null() => other.to_string(),
                        _ => "interrupted".to_string(),
                    };
                    let ts = value.get("timestamp").and_then(parse_ts);
                    let mut msg = Map::new();
                    msg.insert("role".into(), json!("event"));
                    if let Some(ts) = ts {
                        msg.insert("ts".into(), json!(ts));
                    }
                    msg.insert(
                        "blocks".into(),
                        json!([{ "type": "event", "kind": "aborted", "text": reason }]),
                    );
                    messages.push(Value::Object(msg));
                } else if payload.get("type").and_then(Value::as_str)
                    == Some("thread_settings_applied")
                {
                    // cc-switch EventKind::ModelChange：thread_settings.model 非空时记录。
                    if let Some(model) = payload
                        .get("thread_settings")
                        .and_then(|s| s.get("model"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|m| !m.is_empty())
                    {
                        let ts = value.get("timestamp").and_then(parse_ts);
                        let mut msg = Map::new();
                        msg.insert("role".into(), json!("event"));
                        if let Some(ts) = ts {
                            msg.insert("ts".into(), json!(ts));
                        }
                        msg.insert(
                            "blocks".into(),
                            json!([{ "type": "event", "kind": "model_change", "text": model }]),
                        );
                        messages.push(Value::Object(msg));
                    }
                } else if payload.get("type").and_then(Value::as_str)
                    == Some("thread_goal_updated")
                {
                    // B2：Codex 目标更新事件（cc-switch EventKind::Goal 的低成本对齐）。
                    if let Some(goal) = payload.get("goal").and_then(Value::as_str) {
                        if !goal.trim().is_empty() {
                            let ts = value.get("timestamp").and_then(parse_ts);
                            let mut msg = Map::new();
                            msg.insert("role".into(), json!("event"));
                            if let Some(ts) = ts {
                                msg.insert("ts".into(), json!(ts));
                            }
                            msg.insert(
                                "blocks".into(),
                                json!([{ "type": "event", "kind": "goal", "text": goal }]),
                            );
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
        let mut injected_flag = false;

        match item_type {
            "message" => {
                let src_role = payload.get("role").and_then(Value::as_str).unwrap_or("user");
                let content = payload.get("content").unwrap_or(&Value::Null);
                let text = extract_plain_text(content);
                let images = extract_codex_image_blocks(content);
                match src_role {
                    "assistant" => {
                        role = Some("assistant");
                        if !text.trim().is_empty() {
                            blocks.push(json!({ "type": "text", "text": text }));
                        }
                        blocks.extend(images);
                    }
                    "user" => {
                        // 对齐 cc-switch on_user_message：AGENTS.md / environment_context /
                        // XML 包裹标签是客户端注入的上下文，不是真人提问 → 单独成一条
                        // injected 消息默认隐藏；IDE 上下文里抽真人提问；其余才是提问。
                        let trimmed = text.trim();
                        let mut visible: Option<String> = None;
                        let mut injected_text: Option<String> = None;
                        if !trimmed.is_empty() {
                            if INJECTED_USER_PREFIXES
                                .iter()
                                .any(|prefix| trimmed.starts_with(prefix))
                                || is_wrapped_in_tag(trimmed)
                            {
                                injected_text = Some(text.clone());
                            } else if trimmed.starts_with(VSCODE_CONTEXT_PREFIX) {
                                match extract_codex_prompt_from_ide_context(trimmed) {
                                    Some(prompt) => visible = Some(prompt),
                                    None => injected_text = Some(text.clone()),
                                }
                            } else {
                                visible = Some(text.clone());
                            }
                        }
                        if let Some(injected_body) = injected_text {
                            let mut injected_msg = Map::new();
                            injected_msg.insert("role".into(), json!("user"));
                            injected_msg.insert("injected".into(), json!(true));
                            if let Some(ts) = ts {
                                injected_msg.insert("ts".into(), json!(ts));
                            }
                            if let Some(id) = id.clone() {
                                injected_msg.insert("id".into(), json!(id));
                            }
                            injected_msg.insert(
                                "blocks".into(),
                                json!([{ "type": "text", "text": injected_body }]),
                            );
                            messages.push(Value::Object(injected_msg));
                        }
                        role = Some("user");
                        if let Some(visible_text) = visible {
                            blocks.push(json!({ "type": "text", "text": visible_text }));
                        }
                        blocks.extend(images);
                    }
                    // developer / system：系统注入，默认隐藏（对齐 codex.rs on_message）
                    _ => {
                        role = Some("system");
                        injected_flag = true;
                        if !text.trim().is_empty() {
                            blocks.push(json!({ "type": "text", "text": text }));
                        }
                    }
                }
            }
            "reasoning" => {
                role = Some("assistant");
                // summary/content 的条目类型是 summary_text / text，extract_plain_text 不认，单独拼接。
                let join_reasoning = |key: &str| -> String {
                    match payload.get(key) {
                        Some(Value::String(s)) => s.clone(),
                        Some(Value::Array(items)) => items
                            .iter()
                            .filter_map(|it| it.get("text").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join("\n\n"),
                        _ => String::new(),
                    }
                };
                let summary = join_reasoning("summary").trim().to_string();
                let content = join_reasoning("content").trim().to_string();
                let redacted = summary.is_empty() && content.is_empty();
                if redacted {
                    // 连续加密思考只留一条（对齐 cc-switch last_block_is_redacted_thinking）
                    let last_is_redacted = messages
                        .last()
                        .map(|m| {
                            m["role"] == "assistant"
                                && m.get("turnId").and_then(Value::as_str) == turn_id.as_deref()
                                && m["blocks"]
                                    .as_array()
                                    .and_then(|items| items.last())
                                    .map(|b| b["type"] == "thinking" && b["redacted"] == true)
                                    .unwrap_or(false)
                        })
                        .unwrap_or(false);
                    if last_is_redacted {
                        return;
                    }
                    blocks.push(json!({ "type": "thinking", "text": "", "redacted": true }));
                } else {
                    let mut block = json!({ "type": "thinking", "text": content });
                    if !summary.is_empty() {
                        block["summary"] = json!(summary);
                    }
                    blocks.push(block);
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
                let mut block = json!({
                    "type": "tool_call",
                    "id": call_id,
                    "name": name,
                    "input": arguments,
                });
                // MCP 命名空间（如 mcp__node_repl / collaboration）：cc-switch 用 namespace 归类 MCP server。
                if let Some(namespace) = payload
                    .get("namespace")
                    .and_then(Value::as_str)
                    .filter(|ns| !ns.trim().is_empty())
                {
                    block["namespace"] = json!(namespace);
                }
                blocks.push(block);
            }
            "function_call_output" => {
                let call_id = payload
                    .get("call_id")
                    .and_then(Value::as_str)
                    .or_else(|| payload.get("id").and_then(Value::as_str))
                    .unwrap_or("");
                let (output, images) = decode_codex_output(payload.get("output"));
                let mut block = json!({
                    "type": "tool_result",
                    "callId": call_id,
                    "text": output,
                    "isError": false,
                });
                if !images.is_empty() {
                    block["images"] = json!(images);
                }
                blocks.push(block);
            }
            "custom_tool_call" => {
                // Codex 自定义工具（exec 的 JS 编排脚本、apply_patch 的补丁文本）：input 是纯文本。
                let call_id = payload
                    .get("call_id")
                    .and_then(Value::as_str)
                    .or_else(|| payload.get("id").and_then(Value::as_str))
                    .unwrap_or("");
                let name = payload.get("name").and_then(Value::as_str).unwrap_or("unknown");
                let input = payload.get("input").and_then(Value::as_str).unwrap_or("");
                let mut block = json!({
                    "type": "tool_call",
                    "id": call_id,
                    "name": name,
                    "input": input,
                    "custom": true,
                });
                if let Some(namespace) = payload
                    .get("namespace")
                    .and_then(Value::as_str)
                    .filter(|ns| !ns.trim().is_empty())
                {
                    block["namespace"] = json!(namespace);
                }
                blocks.push(block);
            }
            "custom_tool_call_output" => {
                let call_id = payload
                    .get("call_id")
                    .and_then(Value::as_str)
                    .or_else(|| payload.get("id").and_then(Value::as_str))
                    .unwrap_or("");
                let (output, images) = decode_codex_output(payload.get("output"));
                let mut block = json!({
                    "type": "tool_result",
                    "callId": call_id,
                    "text": output,
                    "isError": false,
                });
                if !images.is_empty() {
                    block["images"] = json!(images);
                }
                blocks.push(block);
            }
            "web_search_call" => {
                // 浏览器检索：cc-switch 成对下发「调用 + 结果」，action 作为入参。
                let call_id = payload
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let action = payload.get("action").cloned().unwrap_or(Value::Null);
                let input = if action.is_null() {
                    String::new()
                } else {
                    action.to_string()
                };
                let status = payload.get("status").and_then(Value::as_str).unwrap_or("");
                let is_error = matches!(status, "failed" | "error" | "incomplete");
                blocks.push(json!({
                    "type": "tool_call",
                    "id": call_id,
                    "name": "web_search",
                    "input": input,
                }));
                blocks.push(json!({
                    "type": "tool_result",
                    "callId": call_id,
                    "text": "",
                    "isError": is_error,
                    "status": if is_error { "error" } else { "success" },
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
        if injected_flag {
            msg.insert("injected".into(), json!(true));
        }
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

    #[test]
    fn parse_messages_maps_aborted_model_change_and_subagent_events() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("sessions");
        let jsonl = [
            r#"{"type":"event_msg","timestamp":"2026-03-06T10:00:01Z","payload":{"type":"turn_aborted","reason":"interrupted"}}"#,
            r#"{"type":"event_msg","timestamp":"2026-03-06T10:00:02Z","payload":{"type":"thread_settings_applied","thread_settings":{"model":"gpt-6.1-codex"}}}"#,
            r#"{"type":"event_msg","timestamp":"2026-03-06T10:00:03Z","payload":{"type":"agent_message","author":"researcher","message":"found 2 links\nsecond line"}}"#,
            r#"{"type":"event_msg","timestamp":"2026-03-06T10:00:04Z","payload":{"type":"agent_message","message":"主会话正文"}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "rollout-events.jsonl", &jsonl);
        let (messages, _) = parse_messages(&path).unwrap();

        let kinds: Vec<(String, String)> = messages
            .iter()
            .filter_map(|m| {
                let block = m["blocks"].as_array()?.first()?;
                Some((
                    m["role"].as_str().unwrap_or("").to_string(),
                    block["kind"].as_str().unwrap_or("").to_string(),
                ))
            })
            .collect();
        assert!(kinds.contains(&("event".into(), "aborted".into())), "{kinds:?}");
        assert!(kinds.contains(&("event".into(), "model_change".into())), "{kinds:?}");
        assert!(kinds.contains(&("event".into(), "subagent".into())), "{kinds:?}");
        // 无 author 的 agent_message 仍投影为 assistant text。
        assert!(messages
            .iter()
            .any(|m| m["role"] == "assistant" && m["blocks"][0]["type"] == "text"));
        // subagent 事件文本取首行并带 author 前缀。
        let sub = messages
            .iter()
            .find(|m| m["blocks"][0]["kind"] == "subagent")
            .expect("应有 subagent 事件");
        assert_eq!(sub["blocks"][0]["text"], "researcher: found 2 links");
    }

    #[test]
    fn incremental_matches_full_scan_after_append() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("sessions");
        let base = [
            r#"{"type":"session_meta","timestamp":"2026-03-06T10:00:00Z","payload":{"id":"c-inc","cwd":"/proj/inc"}}"#,
            r#"{"type":"response_item","timestamp":"2026-03-06T10:00:01Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"第一条问题"}]}}"#,
            r#"{"type":"turn_context","payload":{"turn_id":"t1","model":"gpt-6-luna"}}"#,
            r#"{"type":"event_msg","payload":{"type":"agent_message","message":"助手回复一"}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "rollout-inc.jsonl", &base);

        // 全量首扫，保留增量状态。
        let (_, state0) = scan_with_state(&path).expect("首扫应产出");

        // 追加：用户问题 + 一行坏 JSON + 助手回复 + agent_message。
        let appended = [
            r#"{"type":"response_item","timestamp":"2026-03-06T10:00:02Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"第二条问题"}]}}"#,
            "这是一行坏的 JSON {{{",
            r#"{"type":"response_item","timestamp":"2026-03-06T10:00:03Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"助手回复二"}]}}"#,
            r#"{"type":"event_msg","payload":{"type":"agent_message","message":"助手回复三"}}"#,
        ]
        .join("\n");
        let content = fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("{content}\n{appended}\n")).unwrap();

        let (meta_inc, state_inc) = scan_incremental(&path, &state0, 0).expect("增量应成功");
        let (meta_full, _) = scan_full(&path).expect("全量应产出");
        assert_eq!(meta_inc, meta_full, "增量与全量 meta 应逐字段相等");

        // 增量状态已消费到文件末尾。
        let consumed: u64 = serde_json::from_value(state_inc["consumed_len"].clone()).unwrap();
        assert_eq!(consumed, fs::metadata(&path).unwrap().len());
        // 字段抽查：消息计数 = 2 条 user + 1 条 assistant（event_msg 不计入）。
        assert_eq!(meta_inc["messageCount"], 3);
        assert_eq!(meta_inc["title"], "第一条问题");
        assert_eq!(meta_inc["summary"], "助手回复三");
        assert_eq!(meta_inc["model"], "gpt-6-luna");
    }

    #[test]
    fn incremental_half_line_skipped_then_completes() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("sessions");
        let base = [
            r#"{"type":"session_meta","payload":{"id":"c-half","cwd":"/proj/half"}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"完整问题"}]}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "rollout-half.jsonl", &base);

        // 末尾半截行（无换行），不完整记录；按字节续写构造半截。
        let mut bytes = fs::read(&path).unwrap();
        bytes.extend_from_slice(b"\n");
        let partial = String::from(
            "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"半",
        );
        bytes.extend_from_slice(partial.as_bytes());
        fs::write(&path, &bytes).unwrap();

        let (_, state0) = scan_with_state(&path).expect("首扫应产出");
        // 半截行期间再做一次增量：半截行不 ingest、不推进，结果与全量一致。
        let (meta_inc0, state_inc0) = scan_incremental(&path, &state0, 0).expect("半行状态增量应成功");
        let (meta_full0, _) = scan_full(&path).expect("全量应产出");
        assert_eq!(meta_inc0, meta_full0);
        assert_eq!(meta_inc0["summary"], "完整问题", "半截行助手正文不应计入");
        assert_eq!(meta_inc0["messageCount"], 1);

        // 追加补全该半截行 + 另一行完整记录。
        let completion = String::from("助\"}]}}");
        bytes.extend_from_slice(completion.as_bytes());
        bytes.extend_from_slice(b"\n");
        let event = String::from(
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"agent_message\",\"message\":\"后续正文\"}}",
        );
        bytes.extend_from_slice(event.as_bytes());
        bytes.extend_from_slice(b"\n");
        fs::write(&path, &bytes).unwrap();

        let (meta_inc, _state_inc) = scan_incremental(&path, &state_inc0, 0).expect("补全后增量应成功");
        let (meta_full, _) = scan_full(&path).expect("全量应产出");
        assert_eq!(meta_inc, meta_full, "补全后增量与全量应逐字段相等");
        assert_eq!(meta_inc["summary"], "后续正文");
        assert_eq!(meta_inc["messageCount"], 2);
    }

    #[test]
    fn incremental_falls_back_on_bad_state_or_shrink() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("sessions");
        let path = write_session(
            &root,
            "rollout-fb.jsonl",
            &[
                r#"{"type":"session_meta","payload":{"id":"c-fb"}}"#,
                r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"hi"}]}}"#,
            ]
            .join("\n"),
        );
        let (_, state0) = scan_with_state(&path).unwrap();

        // 坏状态（parsed_records=0）→ 回退全量。
        let bad_state = json!({ "parsed_records": 0, "consumed_len": 0 });
        assert!(scan_incremental(&path, &bad_state, 0).is_none());

        // 反序列化失败 → 回退全量。
        assert!(scan_incremental(&path, &json!("not-an-object"), 0).is_none());

        // 文件变短 → 回退全量。
        fs::write(&path, r#"{"type":"session_meta","payload":{"id":"c-fb"}}"#).unwrap();
        assert!(scan_incremental(&path, &state0, 0).is_none());
    }

    #[test]
    fn messages_parse_custom_tool_call_array_output_namespace_and_web_search() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("sessions");
        let jsonl = [
            r#"{"type":"session_meta","payload":{"id":"c2","cwd":"/p"}}"#,
            // function_call 带 namespace；数组 output 无分隔符拼接 + input_image 抽成 ImageRef。
            r#"{"type":"response_item","payload":{"type":"function_call","call_id":"call_js","namespace":"mcp__node_repl","name":"js","arguments":"{\"code\":\"nodeRepl.write(1)\"}"}}"#,
            r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"call_js","output":[{"type":"input_text","text":"Script completed\n"},{"type":"input_text","text":"Output:\n[]"},{"type":"input_image","image_url":"data:image/png;base64,iVBORw0KGgo="}]}}"#,
            // custom_tool_call / custom_tool_call_output：input 是纯文本脚本（exec / apply_patch）。
            r#"{"type":"response_item","payload":{"type":"custom_tool_call","call_id":"call_exec","name":"exec","input":"await tools.exec_command({cmd:\"ls\"});"}}"#,
            r#"{"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"call_exec","output":"Script completed\nWall time 0.1 seconds\nOutput:\nfile1"}}"#,
            r#"{"type":"response_item","payload":{"type":"custom_tool_call","call_id":"call_patch","name":"apply_patch","input":"*** Begin Patch\n*** Update File: a.ts\n@@\n-x\n+y\n*** End Patch"}}"#,
            r#"{"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"call_patch","output":"Success. Updated the following files:\nM a.ts"}}"#,
            // web_search_call：成对下发调用与结果，failed 状态映射为错误。
            r#"{"type":"response_item","payload":{"type":"web_search_call","id":"ws_1","status":"completed","action":{"type":"search","query":"cc-switch"}}}"#,
            r#"{"type":"response_item","payload":{"type":"web_search_call","id":"ws_2","status":"failed","action":{"type":"open_page","url":"https://example.com"}}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "rollout-y.jsonl", &jsonl);
        let (messages, _) = parse_messages(&path).unwrap();
        assert_eq!(messages.len(), 8);

        let call_js = &messages[0]["blocks"][0];
        assert_eq!(call_js["namespace"], "mcp__node_repl");
        assert_eq!(call_js["name"], "js");

        let result_js = &messages[1]["blocks"][0];
        assert_eq!(result_js["text"], "Script completed\nOutput:\n[]");
        assert_eq!(result_js["images"][0]["source"]["kind"], "inline");
        assert_eq!(result_js["images"][0]["_data"], "iVBORw0KGgo=");

        let exec_call = &messages[2]["blocks"][0];
        assert_eq!(exec_call["name"], "exec");
        assert_eq!(exec_call["custom"], true);
        assert_eq!(exec_call["input"], "await tools.exec_command({cmd:\"ls\"});");
        assert_eq!(
            messages[3]["blocks"][0]["text"],
            "Script completed\nWall time 0.1 seconds\nOutput:\nfile1"
        );

        let patch_call = &messages[4]["blocks"][0];
        assert_eq!(patch_call["name"], "apply_patch");
        assert_eq!(patch_call["custom"], true);
        assert_eq!(messages[5]["blocks"][0]["text"], "Success. Updated the following files:\nM a.ts");

        let ws1 = &messages[6]["blocks"];
        assert_eq!(ws1[0]["name"], "web_search");
        assert!(ws1[0]["input"].as_str().unwrap().contains("cc-switch"));
        assert_eq!(ws1[1]["status"], "success");
        assert_eq!(ws1[1]["isError"], false);

        let ws2 = &messages[7]["blocks"];
        assert_eq!(ws2[1]["status"], "error");
        assert_eq!(ws2[1]["isError"], true);
    }

    #[test]
    fn messages_mark_injected_context_and_system_prompts_as_hidden() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("sessions");
        let jsonl = [
            r#"{"type":"session_meta","payload":{"id":"c3","cwd":"/p"}}"#,
            // developer / system → role=system + injected=true
            r#"{"type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"You are Codex, the system prompt."}]}}"#,
            // AGENTS.md 注入 → role=user + injected=true，单独成条
            r##"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"# AGENTS.md instructions\n<INSTRUCTIONS>rules</INSTRUCTIONS>"}]}}"##,
            // XML 包裹标签注入
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<recommended_plugins>foo</recommended_plugins>"}]}}"#,
            // VS Code IDE 上下文：抽最后一段 My request 作为真人提问
            r##"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"# Context from my IDE setup:\nopened file\n## My request for Codex:\n修一下登录"}]}}"##,
            // 普通提问 → 不作为 injected
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"分析钉钉群聊天记录"}]}}"#,
            // assistant 正常可见
            r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"好的"}]}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "rollout-inj.jsonl", &jsonl);
        let (messages, _) = parse_messages(&path).unwrap();

        assert_eq!(messages.len(), 6);
        assert_eq!(messages[0]["role"], "system");
        assert_eq!(messages[0]["injected"], true);

        assert_eq!(messages[1]["role"], "user");
        assert_eq!(messages[1]["injected"], true);
        assert!(messages[1]["blocks"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("# AGENTS.md"));

        assert_eq!(messages[2]["role"], "user");
        assert_eq!(messages[2]["injected"], true);

        assert_eq!(messages[3]["role"], "user");
        assert!(messages[3].get("injected").is_none());
        assert_eq!(messages[3]["blocks"][0]["text"], "修一下登录");

        assert_eq!(messages[4]["role"], "user");
        assert!(messages[4].get("injected").is_none());
        assert_eq!(messages[4]["blocks"][0]["text"], "分析钉钉群聊天记录");

        assert_eq!(messages[5]["role"], "assistant");
        assert!(messages[5].get("injected").is_none());
        assert_eq!(messages[5]["blocks"][0]["text"], "好的");
    }

    #[test]
    fn messages_keep_single_redacted_thinking_and_summary() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("sessions");
        let jsonl = [
            r#"{"type":"session_meta","payload":{"id":"c4","cwd":"/p"}}"#,
            // 加密思考：summary/content 皆空 → redacted，连续两条只留一条。
            r#"{"type":"response_item","payload":{"type":"reasoning","id":"rs1","summary":[],"encrypted_content":"gAAA"}}"#,
            r#"{"type":"response_item","payload":{"type":"reasoning","id":"rs2","summary":[],"encrypted_content":"gAAB"}}"#,
            // 有 summary：保留 summary 文本，正文来自 content（这里为空）。
            r#"{"type":"response_item","payload":{"type":"reasoning","id":"rs3","summary":[{"type":"summary_text","text":"**Inspecting README**"}],"encrypted_content":"gAAC"}}"#,
            // 工具调用打断后，又一条加密思考应重新保留。
            r#"{"type":"response_item","payload":{"type":"custom_tool_call","call_id":"c1","name":"exec","input":"x"}}"#,
            r#"{"type":"response_item","payload":{"type":"reasoning","id":"rs4","summary":[],"encrypted_content":"gAAD"}}"#,
        ]
        .join("\n");
        let path = write_session(&root, "rollout-think.jsonl", &jsonl);
        let (messages, _) = parse_messages(&path).unwrap();
        assert_eq!(messages.len(), 4);

        assert_eq!(messages[0]["role"], "assistant");
        assert_eq!(messages[0]["blocks"][0]["type"], "thinking");
        assert_eq!(messages[0]["blocks"][0]["redacted"], true);
        assert_eq!(messages[0]["blocks"][0]["text"], "");

        assert_eq!(messages[1]["blocks"][0]["summary"], "**Inspecting README**");
        assert!(messages[1]["blocks"][0].get("redacted").is_none());

        assert_eq!(messages[3]["blocks"][0]["redacted"], true);
    }

    #[test]
    fn scan_and_messages_read_compressed_zst_rollout() {
        use ruzstd::encoding::{compress_to_vec, CompressionLevel};
        let dir = tempdir().unwrap();
        let root = dir.path().join("sessions");
        let jsonl = [
            r#"{"type":"session_meta","timestamp":"2026-03-06T10:00:00Z","payload":{"id":"codex-zst-1","cwd":"/proj/zst"}}"#,
            r#"{"type":"response_item","timestamp":"2026-03-06T10:00:01Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"压缩会话标题"}]}}"#,
            r#"{"type":"response_item","timestamp":"2026-03-06T10:00:02Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"收到"}]}}"#,
        ]
        .join("\n");
        let compressed = compress_to_vec(jsonl.as_bytes(), CompressionLevel::Fastest);
        let rel = "2026/03/06/rollout-2026-03-06T10-00-00-11111111-2222-3333-4444-555555555555.jsonl.zst";
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &compressed).unwrap();

        let meta = scan_file(&path).expect("压缩 rollout 应可解析");
        assert_eq!(meta["sessionId"], "codex-zst-1");
        assert_eq!(meta["title"], "压缩会话标题");
        assert_eq!(meta["projectDir"], "/proj/zst");
        assert_eq!(
            uuid_from_filename(&path).as_deref(),
            Some("11111111-2222-3333-4444-555555555555")
        );

        let (messages, _) = parse_messages(&path).expect("压缩 rollout 详情应可读");
        assert_eq!(messages.len(), 2);

        // 压缩份不支持明文偏移增量：必须返回 None 让调用方回退全量。
        let (_, state) = scan_with_state(&path).unwrap();
        assert!(scan_incremental(&path, &state, compressed.len() as u64).is_none());
    }
}
