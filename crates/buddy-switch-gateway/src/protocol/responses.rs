//! OpenAI **Responses API**（`POST /v1/responses`）协议转换。
//!
//! 与 `/v1/chat/completions`、`/v1/messages` **共用同一条中继**（选号 / 轮换 / 冷却），
//! 差别只在协议层：
//! - 入站：Responses 请求 → 上游 `chat.completions` 请求（[`to_upstream_request`]）；
//! - 出站（非流式）：上游 SSE 聚合 → Responses 对象（[`to_response_object`]）；
//! - 出站（流式）：上游 SSE → Responses 事件流（[`ResponsesSseStream`]）。
//!
//! # 支持的子集（边界写清，避免「看起来支持、实际静默降级」）
//!
//! | 字段 | 处理 |
//! |---|---|
//! | `input`（string） | → 单条 `user` 消息 |
//! | `input`（items 数组） | `message` / `function_call` / `function_call_output` 逐条翻译；`reasoning` 丢弃（上游不接受） |
//! | `instructions` | → `system` 消息 |
//! | `tools`（扁平 `{type:"function",name,description,parameters}`） | → chat `{type:"function",function:{…}}`；**内置工具**（`web_search` 等）跳过 |
//! | `tool_choice` | 字符串原样；`{type:"function",name}` → 具名；`none` 原样 |
//! | `temperature` / `top_p` / `max_output_tokens` / `parallel_tool_calls` | 直通（`max_output_tokens` → `max_tokens`） |
//!
//! **不支持**（忽略而非报错，客户端可自行降级）：`store`、`include`、`background`、
//! `stream_options`、文件/音频输入。WorkBuddy、Trae、Qoder 的 Responses 路由都由短期内存状态链处理。
//!
//! # 上游恒为流式
//!
//! `outbound::prepare_outbound_body` 会**强制** `stream: true` 并注入
//! `stream_options.include_usage`，因此本模块的出站路径统一按 SSE 处理：
//! 客户端要流式就转事件流，不要流式就聚合成对象。

use std::collections::{HashMap, HashSet, VecDeque};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use futures_util::Stream;
use serde_json::{json, Map, Value};

use super::codex_continuation::{self, Mode, Retry};
use crate::protocol::openai::{sse_event, CompletionAccumulator, ToolCallAccum};

/// 单行缓冲区上限：畸形流（永不出现 `\n`）不得让内存无界增长。超限时原样冲刷保底。
const MAX_LINE_BUFFER_BYTES: usize = 256 * 1024;

/// freeform（custom）工具的**出站降级说明**。
///
/// Qoder / WB 上游只有 chat 的 `function` 工具，没有 Responses 的 `custom` 概念。
/// Codex 等客户端把文件编辑工具声明成 `{"type":"custom","name":"apply_patch"}`，
/// 若不降级就会被静默丢弃 —— 客户端以为工具在，模型却永远调不到（「Codex 改不动文件」）。
const CUSTOM_TOOL_HINT: &str = "This is a freeform tool. Put the COMPLETE raw payload into \
the single 'input' string parameter, verbatim. Do not wrap it in JSON, do not wrap it in \
markdown code fences, do not add commentary.";

/// 一条工具声明是不是 Responses 的 `custom`（freeform）工具。
fn is_custom_tool(tool: &Value) -> bool {
    tool.get("type")
        .and_then(Value::as_str)
        .map(|kind| kind.eq_ignore_ascii_case("custom"))
        .unwrap_or(false)
}

/// 命名空间工具的名字分隔符。
///
/// OpenAI 的 function 名只允许 `[a-zA-Z0-9_-]`（且不超过 64 字符），点号会被上游拒收
/// ⇒ 用 `__ns__` 这种**不会自然出现**的串，还原时不需要额外状态。
const NAMESPACE_SEP: &str = "__ns__";

/// 命名空间工具（`type: "namespace"`）的命名空间名：优先 `namespace`，回落 `name`。
fn namespace_of(tool: &Value) -> Option<&str> {
    tool.get("namespace")
        .and_then(Value::as_str)
        .or_else(|| tool.get("name").and_then(Value::as_str))
        .filter(|value| !value.is_empty())
}

/// `namespace` + 原名 → 上游能接受的 function 名。
///
/// ⚠️ 两个已知边界（都刻意接受，不引入额外状态）：
///
/// 1. **长度**：上游对 function 名的上限是 64 字符。`mcp__<server>` + `__ns__` + 工具名
///    实测远低于上限（典型 20~35）；超长时**不做截断** —— 截断会让反向还原拿到错的工具名，
///    那比上游回一个明确的 400 更难查。
/// 2. **撞车**：若某个 namespace 或工具名本身含 `__ns__`，拼出来的名字会与另一对
///    `(namespace, name)` 相同。MCP 的服务名/工具名是 `[a-z0-9_]` 形态，实际不会出现；
///    真出现也只是「两个工具同名」，上游按同名处理，不会串到别的工具上。
fn mangle_namespaced(namespace: &str, name: &str) -> String {
    format!("{namespace}{NAMESPACE_SEP}{name}")
}

/// 把上游回传的**扁平名**还原成 `namespace` + 原名（不是命名空间工具 ⇒ 原样不动）。
///
/// ## 为什么从名字自证，而不是在三条网关里各穿一份映射
///
/// 名字里已经带着命名空间（[`NAMESPACE_SEP`] 分隔），还原不需要额外状态。而三条网关
/// （统一 / Trae / Qoder）各有一条把 `custom` 传到流的链路 —— 再加一份映射就是三处都要改，
/// 且**漏一处不报错**（本仓踩过「只 manage 不 apply」那一类）。
///
/// 代价：真有一个工具名恰好含 `__ns__` 时会被误拆。概率可忽略，且只影响这条路径。
///
/// 只在**出站**侧加两个字段：`name` 改回原名、`namespace` 补上。客户端（Codex）靠这两个
/// 字段派发 MCP 调用 —— 只给扁平名它认不出是哪个命名空间的工具（issue #142）。
fn restore_tool_identity(item: &mut Value, mangled: &str) {
    let Some((namespace, name)) = mangled.split_once(NAMESPACE_SEP) else {
        return;
    };
    if let Some(object) = item.as_object_mut() {
        object.insert("name".into(), Value::String(name.to_string()));
        object.insert("namespace".into(), Value::String(namespace.to_string()));
    }
}

/// 把 `namespace` 工具**扁平化**成上游的 function 工具，并记下名字映射。
///
/// ## 为什么必须做（issue #142）
///
/// Codex 配 MCP 时把工具声明成：
///
/// ```json
/// {"type":"namespace","namespace":"mcp__search",
///  "tools":[{"type":"function","name":"search","description":"…","parameters":{…}}]}
/// ```
///
/// 本层的 tools 过滤原先只认 `type == "function"` ⇒ **整个命名空间的工具被静默丢弃**，
/// 上游一个都看不到 ⇒ 模型永远调不到 MCP 工具。表现是「Codex 里 MCP 完全不工作」，
/// 而且**没有任何报错**（请求 200、回答正常，只是工具没了）——最难查的那一类。
///
/// 扁平化后名字里带着命名空间（`mcp__search__ns__search`），模型仍能区分同名工具；
/// 出站再按 [`NamespaceTools::names`] 还原 `namespace` + 原名，客户端才认得回来。
pub fn flatten_namespace_tools(body: &Value) -> NamespaceTools {
    let mut tools: Vec<Value> = Vec::new();
    let mut names: HashMap<String, (String, String)> = HashMap::new();
    let Some(list) = body.get("tools").and_then(Value::as_array) else {
        return NamespaceTools {
            tools,
            names: std::sync::Arc::new(names),
        };
    };
    for tool in list {
        if tool.get("type").and_then(Value::as_str) != Some("namespace") {
            continue;
        }
        let Some(namespace) = namespace_of(tool) else {
            continue;
        };
        let Some(inner) = tool.get("tools").and_then(Value::as_array) else {
            continue;
        };
        for nested in inner {
            let Some(name) = nested.get("name").and_then(Value::as_str) else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            // 命名空间里既可能有 function，也可能有 custom（freeform）——
            // 后者同样要降级，否则「命名空间里的 freeform 工具」还是会消失。
            let mut flat = if is_custom_tool(nested) {
                match downgrade_custom_tool(nested) {
                    Some(value) => value,
                    None => continue,
                }
            } else {
                json!({
                    "type": "function",
                    "function": {
                        "name": name,
                        "description": nested.get("description").cloned().unwrap_or_else(|| json!("")),
                        "parameters": nested
                            .get("parameters")
                            .cloned()
                            .unwrap_or_else(|| json!({"type": "object", "properties": {}})),
                    }
                })
            };
            let mangled = mangle_namespaced(namespace, name);
            if let Some(object) = flat.get_mut("function").and_then(Value::as_object_mut) {
                object.insert("name".into(), Value::String(mangled.clone()));
            }
            names.insert(mangled, (namespace.to_string(), name.to_string()));
            tools.push(flat);
        }
    }
    NamespaceTools {
        tools,
        names: std::sync::Arc::new(names),
    }
}

/// [`flatten_namespace_tools`] 的结果。
pub struct NamespaceTools {
    /// 已扁平化的 function 工具（名字已带命名空间）。
    pub tools: Vec<Value>,
    /// `mangled → (namespace, 原名)`；出站还原与历史项重拼共用这一份。
    pub names: std::sync::Arc<HashMap<String, (String, String)>>,
}

/// 请求里声明为 custom（freeform）的工具名集合 —— 出站降级与入站还原共用这一份。
pub fn custom_tool_names(body: &Value) -> HashSet<String> {
    let mut out: HashSet<String> = HashSet::new();
    let Some(tools) = body.get("tools").and_then(Value::as_array) else {
        return out;
    };
    for tool in tools {
        if is_custom_tool(tool) {
            if let Some(name) = tool.get("name").and_then(Value::as_str) {
                if !name.is_empty() {
                    out.insert(name.to_string());
                }
            }
            continue;
        }
        // ★ issue #142：命名空间里声明的 custom 工具也要按 freeform 还原。
        //   上游回给我们的是**扁平化后**的名字，所以登记 mangled 名。
        if tool.get("type").and_then(Value::as_str) != Some("namespace") {
            continue;
        }
        let Some(namespace) = namespace_of(tool) else {
            continue;
        };
        let Some(inner) = tool.get("tools").and_then(Value::as_array) else {
            continue;
        };
        for nested in inner {
            if !is_custom_tool(nested) {
                continue;
            }
            if let Some(name) = nested.get("name").and_then(Value::as_str) {
                if !name.is_empty() {
                    out.insert(mangle_namespaced(namespace, name));
                }
            }
        }
    }
    out
}

/// 把 `custom` 工具降级成「单 `input` 字符串参数」的 function 工具。
fn downgrade_custom_tool(tool: &Value) -> Option<Value> {
    let name = tool.get("name").and_then(Value::as_str).unwrap_or("");
    if name.is_empty() {
        return None;
    }
    let description = tool
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");
    let grammar = tool
        .get("format")
        .and_then(|format| {
            format
                .get("definition")
                .and_then(Value::as_str)
                .map(|text| format!("\n\nGrammar://n{text}"))
                .or_else(|| {
                    format
                        .get("syntax")
                        .and_then(Value::as_str)
                        .map(|text| format!("\n\nGrammar syntax: {text}"))
                })
        })
        .unwrap_or_default();
    Some(json!({
        "type": "function",
        "function": {
            "name": name,
            "description": format!("{description}\n\n{CUSTOM_TOOL_HINT}{grammar}").trim().to_string(),
            "parameters": {
                "type": "object",
                "properties": {
                    "input": {
                        "type": "string",
                        "description": "Complete raw payload for this tool, verbatim.",
                    }
                },
                "required": ["input"],
            },
        }
    }))
}

/// 从 `{"input": "..."}` 参数里取回 freeform 原文（取不到就原样返回）。
///
/// 模型有时直接给裸字符串、有时给 `{"input":{...}}`；两种都还原成字符串。
pub fn unwrap_custom_input(arguments: &str) -> String {
    match serde_json::from_str::<Value>(arguments) {
        Ok(Value::Object(map)) => match map.get("input") {
            Some(Value::String(text)) => text.clone(),
            Some(other) => other.to_string(),
            None => arguments.to_string(),
        },
        Ok(Value::String(text)) => text,
        _ => arguments.to_string(),
    }
}

/// 把 Responses 请求体翻译成上游 `chat.completions` 请求体。
pub fn to_upstream_request(body: &Value) -> Value {
    let mut out = Map::new();

    if let Some(model) = body.get("model") {
        out.insert("model".to_string(), model.clone());
    }
    // Preserve the client-provided prefix-cache identity through protocol translation.
    if let Some(cache_key) = body.get("prompt_cache_key") {
        out.insert("prompt_cache_key".to_string(), cache_key.clone());
    }
    for key in [
        "temperature",
        "top_p",
        "presence_penalty",
        "frequency_penalty",
        "seed",
        "parallel_tool_calls",
    ] {
        if let Some(value) = body.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    if let Some(value) = body
        .get("max_output_tokens")
        .or_else(|| body.get("max_completion_tokens"))
    {
        out.insert("max_tokens".to_string(), value.clone());
    }
    // 上游由 `prepare_outbound_body` 强制流式；这里显式置 true，保持请求形状自洽
    // （也让本函数单测能断言「翻译结果一定是流式」）。
    out.insert("stream".to_string(), json!(true));

    let mut messages: Vec<Value> = Vec::new();
    if let Some(text) = body.get("instructions").and_then(Value::as_str) {
        if !text.is_empty() {
            messages.push(json!({"role": "system", "content": text}));
        }
    }
    if let Some(input) = body.get("input") {
        input_to_messages(input, &mut messages);
    }
    out.insert("messages".to_string(), Value::Array(messages));

    // tools：Responses 的**扁平** schema → chat 的 `function` 包装。
    let mut converted: Vec<Value> = Vec::new();
    if let Some(tools) = body.get("tools").and_then(Value::as_array) {
        converted = tools
            .iter()
            .filter_map(|tool| {
                match tool.get("type").and_then(Value::as_str) {
                    // `type` 缺省也按 function 处理（部分客户端省略）。
                    Some("function") | None => {
                        let name = tool.get("name").and_then(Value::as_str).unwrap_or("");
                        if name.is_empty() {
                            return None;
                        }
                        let description = tool
                            .get("description")
                            .cloned()
                            .unwrap_or_else(|| json!(""));
                        let parameters = tool
                            .get("parameters")
                            .cloned()
                            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
                        Some(json!({
                            "type": "function",
                            "function": {
                                "name": name,
                                "description": description,
                                "parameters": parameters,
                            }
                        }))
                    }
                    // ★ freeform（custom）工具：降级成单 `input` 参数的 function。
                    // 不降级的后果是「工具被静默丢弃」——Codex 的 apply_patch 就永远调不到。
                    Some("custom") => downgrade_custom_tool(tool),
                    // ★ issue #142：`namespace` 工具**不许**丢（见 [`flatten_namespace_tools`]）。
                    //   丢掉的后果是 MCP 工具整组消失，且没有任何报错。
                    Some("namespace") => None,
                    // 内置工具（web_search / file_search / computer_use …）上游不支持 ⇒ 跳过。
                    _ => None,
                }
            })
            .collect();
    }
    // 命名空间工具单独摊平后追加（它们本身不是 function，不能走上面的分支）。
    converted.extend(flatten_namespace_tools(body).tools);
    if !converted.is_empty() {
        out.insert("tools".to_string(), Value::Array(converted));
    }

    if let Some(choice) = body.get("tool_choice") {
        if let Some(text) = choice.as_str() {
            out.insert("tool_choice".to_string(), json!(text));
        } else if let Some(kind) = choice.get("type").and_then(Value::as_str) {
            match kind {
                "function" => {
                    if let Some(name) = choice.get("name").and_then(Value::as_str) {
                        out.insert(
                            "tool_choice".to_string(),
                            json!({"type": "function", "function": {"name": name}}),
                        );
                    }
                }
                "none" => {
                    out.insert("tool_choice".to_string(), json!("none"));
                }
                _ => {}
            }
        }
    }

    Value::Object(out)
}

const RESPONSE_STATE_TTL: Duration = Duration::from_secs(24 * 60 * 60);
fn max_response_state_bytes() -> usize {
    MAX_RESPONSE_SESSION_MEMORY_BYTES.saturating_sub(RESPONSE_STATE_ENTRY_OVERHEAD_BYTES)
        / RESPONSE_STATE_MEMORY_FACTOR
}
// Serialized JSON is smaller than its in-memory serde_json representation. Use a
// conservative estimate for admission and eviction so the registry has a useful
// process-level memory ceiling without retaining full allocator-specific objects.
const RESPONSE_STATE_MEMORY_FACTOR: usize = 4;
const RESPONSE_STATE_ENTRY_OVERHEAD_BYTES: usize = 1024;
const RESPONSE_STATE_VALUE_OVERHEAD_BYTES: usize = 64;
const MAX_RESPONSE_STATE_MEMORY_BYTES: usize = 128 * 1024 * 1024;
const MAX_RESPONSE_STATE_ENTRIES: usize = 1024;
const MAX_RESPONSE_SCOPE_MEMORY_BYTES: usize = 64 * 1024 * 1024;
const MAX_RESPONSE_SCOPE_ENTRIES: usize = 512;
const MAX_RESPONSE_SESSION_MEMORY_BYTES: usize = 32 * 1024 * 1024;
const MAX_RESPONSE_SESSION_ENTRIES: usize = 64;
const RESPONSE_STATE_METRICS_EVERY_INSERTS: u64 = 100;

static RESPONSE_STATE_INSERTIONS: AtomicU64 = AtomicU64::new(0);
static RESPONSE_STATE_EVICTIONS: AtomicU64 = AtomicU64::new(0);
static RESPONSE_STATE_EXPIRATIONS: AtomicU64 = AtomicU64::new(0);
static RESPONSE_STATE_REJECTIONS: AtomicU64 = AtomicU64::new(0);

struct ResponseStateEntry {
    transcript: Vec<Value>,
    estimated_memory_bytes: usize,
    updated_at: Instant,
}

type ResponseStateKey = (String, Option<String>, String);

static RESPONSE_STATES: OnceLock<Mutex<HashMap<ResponseStateKey, ResponseStateEntry>>> =
    OnceLock::new();

fn response_states() -> &'static Mutex<HashMap<ResponseStateKey, ResponseStateEntry>> {
    RESPONSE_STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn estimated_state_memory_bytes(serialized_bytes: usize, value_count: usize) -> usize {
    serialized_bytes
        .saturating_mul(RESPONSE_STATE_MEMORY_FACTOR)
        .saturating_add(value_count.saturating_mul(RESPONSE_STATE_VALUE_OVERHEAD_BYTES))
        .saturating_add(RESPONSE_STATE_ENTRY_OVERHEAD_BYTES)
}

fn state_memory_bytes(states: &HashMap<ResponseStateKey, ResponseStateEntry>) -> usize {
    states
        .values()
        .map(|entry| entry.estimated_memory_bytes)
        .sum()
}

fn scoped_state_usage(
    states: &HashMap<ResponseStateKey, ResponseStateEntry>,
    mut matches: impl FnMut(&ResponseStateKey) -> bool,
) -> (usize, usize) {
    states.iter().filter(|(key, _)| matches(key)).fold(
        (0usize, 0usize),
        |(count, bytes), (_, entry)| {
            (
                count.saturating_add(1),
                bytes.saturating_add(entry.estimated_memory_bytes),
            )
        },
    )
}

fn remove_oldest_matching(
    states: &mut HashMap<ResponseStateKey, ResponseStateEntry>,
    mut matches: impl FnMut(&ResponseStateKey) -> bool,
) -> Option<ResponseStateEntry> {
    let oldest = states
        .iter()
        .filter(|(key, _)| matches(key))
        .min_by_key(|(_, entry)| entry.updated_at)
        .map(|(key, _)| key.clone())?;
    states.remove(&oldest)
}

fn remove_expired_states(
    states: &mut HashMap<ResponseStateKey, ResponseStateEntry>,
) -> (usize, usize) {
    let mut expired_count = 0usize;
    let mut expired_bytes = 0usize;
    states.retain(|_, entry| {
        let keep = entry.updated_at.elapsed() < RESPONSE_STATE_TTL;
        if !keep {
            expired_count = expired_count.saturating_add(1);
            expired_bytes = expired_bytes.saturating_add(entry.estimated_memory_bytes);
        }
        keep
    });
    (expired_count, expired_bytes)
}

fn log_state_maintenance(
    reason: &str,
    removed_count: usize,
    removed_bytes: usize,
    states: &HashMap<ResponseStateKey, ResponseStateEntry>,
) {
    if removed_count == 0 {
        return;
    }
    let evictions = RESPONSE_STATE_EVICTIONS
        .fetch_add(removed_count as u64, Ordering::Relaxed)
        .saturating_add(removed_count as u64);
    eprintln!(
        "[gateway] Responses state maintenance: reason={reason} removed_entries={removed_count} removed_estimated_bytes={removed_bytes} remaining_entries={} remaining_estimated_bytes={} cumulative_evictions={evictions} expired_total={} rejected_total={}",
        states.len(),
        state_memory_bytes(states),
        RESPONSE_STATE_EXPIRATIONS.load(Ordering::Relaxed),
        RESPONSE_STATE_REJECTIONS.load(Ordering::Relaxed),
    );
}

fn log_expiration_summary(
    expired_count: usize,
    expired_bytes: usize,
    states: &HashMap<ResponseStateKey, ResponseStateEntry>,
) {
    if expired_count == 0 {
        return;
    }
    let expired_total = RESPONSE_STATE_EXPIRATIONS
        .fetch_add(expired_count as u64, Ordering::Relaxed)
        .saturating_add(expired_count as u64);
    eprintln!(
        "[gateway] Responses state maintenance: reason=idle_expiration removed_entries={expired_count} removed_estimated_bytes={expired_bytes} remaining_entries={} remaining_estimated_bytes={} expired_total={expired_total} cumulative_evictions={} rejected_total={}",
        states.len(),
        state_memory_bytes(states),
        RESPONSE_STATE_EVICTIONS.load(Ordering::Relaxed),
        RESPONSE_STATE_REJECTIONS.load(Ordering::Relaxed),
    );
}

fn log_state_insert_snapshot(states: &HashMap<ResponseStateKey, ResponseStateEntry>) {
    let insertions = RESPONSE_STATE_INSERTIONS.fetch_add(1, Ordering::Relaxed) + 1;
    if insertions % RESPONSE_STATE_METRICS_EVERY_INSERTS == 0 {
        eprintln!(
            "[gateway] Responses state snapshot: entries={} estimated_bytes={} insertions={insertions} cumulative_evictions={} expired_total={} rejected_total={}",
            states.len(),
            state_memory_bytes(states),
            RESPONSE_STATE_EVICTIONS.load(Ordering::Relaxed),
            RESPONSE_STATE_EXPIRATIONS.load(Ordering::Relaxed),
            RESPONSE_STATE_REJECTIONS.load(Ordering::Relaxed),
        );
    }
}

fn split_response_scope(scope: &str) -> (&str, Option<&str>) {
    scope
        .rsplit_once(":session:")
        .map_or((scope, None), |(base, fingerprint)| {
            (base, Some(fingerprint))
        })
}

fn response_scope_with_fingerprint(base: &str, fingerprint: Option<&str>) -> String {
    fingerprint.map_or_else(
        || base.to_string(),
        |fingerprint| format!("{base}:session:{fingerprint}"),
    )
}

/// Expand `previous_response_id` into the bounded transcript used for this turn.
pub fn prepare_request_with_state(
    body: &Value,
    scope: &str,
) -> Result<(Value, Vec<Value>, String), String> {
    let current_input = match body.get("input") {
        Some(Value::String(text)) => {
            vec![json!({"type": "message", "role": "user", "content": text})]
        }
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let previous_id = body
        .get("previous_response_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty());

    let (base_scope, requested_fingerprint) = split_response_scope(scope);
    let (mut transcript, effective_fingerprint) = if let Some(previous_id) = previous_id {
        let mut states = response_states()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (expired_count, expired_bytes) = remove_expired_states(&mut states);
        log_expiration_summary(expired_count, expired_bytes, &states);
        let exact_key = (
            base_scope.to_string(),
            requested_fingerprint.map(str::to_string),
            previous_id.to_string(),
        );
        let state_key = if states.contains_key(&exact_key) {
            Some(exact_key)
        } else if requested_fingerprint.is_some() {
            // If the first turn had no identity, bind its unique response chain
            // to the first stable identity supplied by a later turn.
            let unscoped_key = (base_scope.to_string(), None, previous_id.to_string());
            states.contains_key(&unscoped_key).then_some(unscoped_key)
        } else {
            // Some clients omit their session header intermittently. Continue only
            // when this response ID resolves to exactly one session in the base scope.
            let candidates: Vec<ResponseStateKey> = states
                .keys()
                .filter(|(base, _, id)| base == base_scope && id == previous_id)
                .cloned()
                .collect();
            (candidates.len() == 1).then(|| candidates[0].clone())
        };
        let (transcript, effective_fingerprint) = state_key
            .and_then(|state_key| {
                states.get_mut(&state_key).map(|entry| {
                    // Expiration and capacity eviction both use last access, not only
                    // the time the response was first written.
                    entry.updated_at = Instant::now();
                    let transcript = entry.transcript.clone();
                    let effective_fingerprint = requested_fingerprint
                        .map(str::to_string)
                        .or_else(|| state_key.1.clone());
                    (state_key, transcript, effective_fingerprint)
                })
            })
            .map(|(state_key, transcript, effective_fingerprint)| {
                let bound_key = (
                    base_scope.to_string(),
                    effective_fingerprint.clone(),
                    previous_id.to_string(),
                );
                if state_key != bound_key {
                    if let Some(entry) = states.remove(&state_key) {
                        states.insert(bound_key, entry);
                    }
                }
                (transcript, effective_fingerprint)
            })
            .ok_or_else(|| {
                eprintln!(
                    "[gateway] Responses continuation state unavailable: session_scoped={}",
                    requested_fingerprint.is_some()
                );
                format!("previous_response_id '{previous_id}' was not found or has expired")
            })?;
        (transcript, effective_fingerprint)
    } else {
        (Vec::new(), requested_fingerprint.map(str::to_string))
    };
    transcript.extend(current_input);

    let entry_limit_bytes = max_response_state_bytes();
    let (_serialized_bytes, estimated_memory_bytes) =
        estimate_response_state_memory(&transcript, entry_limit_bytes);
    if estimated_memory_bytes > MAX_RESPONSE_SESSION_MEMORY_BYTES {
        return Err(format!(
            "Expanded Responses conversation exceeds the {} MiB continuation-state session memory budget; request was not sent",
            MAX_RESPONSE_SESSION_MEMORY_BYTES / (1024 * 1024)
        ));
    }

    let mut prepared = body.clone();
    if previous_id.is_some() {
        if let Some(object) = prepared.as_object_mut() {
            object.insert("input".to_string(), Value::Array(transcript.clone()));
        }
    }
    Ok((
        prepared,
        transcript,
        response_scope_with_fingerprint(base_scope, effective_fingerprint.as_deref()),
    ))
}

fn response_state_value_count(value: &Value) -> usize {
    match value {
        Value::Array(items) => items
            .iter()
            .map(response_state_value_count)
            .fold(1usize, usize::saturating_add),
        Value::Object(object) => object
            .values()
            .map(response_state_value_count)
            .fold(1usize, usize::saturating_add),
        _ => 1,
    }
}

fn estimate_response_state_memory(
    messages: &[Value],
    serialization_limit: usize,
) -> (usize, usize) {
    let mut serialized_bytes = 0usize;
    let mut value_count = 0usize;
    for item in messages {
        let item_bytes = serde_json::to_vec(item).map_or_else(
            |_| serialization_limit.saturating_add(1),
            |bytes| bytes.len(),
        );
        serialized_bytes = serialized_bytes.saturating_add(item_bytes);
        value_count = value_count.saturating_add(response_state_value_count(item));
    }
    (
        serialized_bytes,
        estimated_state_memory_bytes(serialized_bytes, value_count),
    )
}

/// Keep response state volatile, scoped, expiring, and bounded by count and memory quotas.
pub fn remember_response_state(
    scope: &str,
    response_id: &str,
    transcript: &[Value],
    output: &[Value],
) -> Result<(), String> {
    if response_id.is_empty() {
        return Err("无法保存 Responses continuation state：响应 ID 为空".into());
    }
    let mut messages = transcript.to_vec();
    messages.extend(output.iter().cloned());
    let entry_limit_bytes = max_response_state_bytes();
    let (serialized_bytes, estimated_memory_bytes) =
        estimate_response_state_memory(&messages, entry_limit_bytes);
    if estimated_memory_bytes > MAX_RESPONSE_SESSION_MEMORY_BYTES {
        let rejected = RESPONSE_STATE_REJECTIONS.fetch_add(1, Ordering::Relaxed) + 1;
        let states = response_states()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        eprintln!(
            "[gateway] Responses state not stored: reason=entry_too_large transcript_bytes={serialized_bytes} estimated_entry_bytes={estimated_memory_bytes} entry_memory_limit_bytes={} entries={} estimated_bytes={} rejected_total={rejected}",
            MAX_RESPONSE_SESSION_MEMORY_BYTES,
            states.len(),
            state_memory_bytes(&states),
        );
        return Err(format!(
            "The upstream generation completed, but its full Responses continuation state exceeds the {} MiB per-session memory budget. No continuation state was saved; avoid automatically retrying this turn to prevent duplicate generation.",
            MAX_RESPONSE_SESSION_MEMORY_BYTES / (1024 * 1024)
        ));
    }
    let entry = ResponseStateEntry {
        transcript: messages,
        estimated_memory_bytes,
        updated_at: Instant::now(),
    };
    let mut states = response_states()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (base_scope, fingerprint) = split_response_scope(scope);
    let session_fingerprint = fingerprint.map(str::to_string);
    let key = (
        base_scope.to_string(),
        session_fingerprint.clone(),
        response_id.to_string(),
    );
    let (expired_count, expired_bytes) = remove_expired_states(&mut states);
    log_expiration_summary(expired_count, expired_bytes, &states);

    // A response ID should be unique, but replace an existing key defensively
    // without counting it as an eviction.
    states.remove(&key);

    let session_matches = |candidate: &ResponseStateKey| {
        candidate.0 == base_scope && candidate.1 == session_fingerprint
    };
    let scope_matches = |candidate: &ResponseStateKey| candidate.0 == base_scope;
    let mut removed_count = 0usize;
    let mut removed_bytes = 0usize;

    while {
        let (count, bytes) = scoped_state_usage(&states, session_matches);
        count >= MAX_RESPONSE_SESSION_ENTRIES
            || bytes.saturating_add(entry.estimated_memory_bytes)
                > MAX_RESPONSE_SESSION_MEMORY_BYTES
    } {
        let Some(removed) = remove_oldest_matching(&mut states, session_matches) else {
            break;
        };
        removed_count += 1;
        removed_bytes = removed_bytes.saturating_add(removed.estimated_memory_bytes);
    }
    if removed_count > 0 {
        log_state_maintenance("session_quota", removed_count, removed_bytes, &states);
        removed_count = 0;
        removed_bytes = 0;
    }

    while {
        let (count, bytes) = scoped_state_usage(&states, scope_matches);
        count >= MAX_RESPONSE_SCOPE_ENTRIES
            || bytes.saturating_add(entry.estimated_memory_bytes) > MAX_RESPONSE_SCOPE_MEMORY_BYTES
    } {
        let Some(removed) = remove_oldest_matching(&mut states, scope_matches) else {
            break;
        };
        removed_count += 1;
        removed_bytes = removed_bytes.saturating_add(removed.estimated_memory_bytes);
    }
    if removed_count > 0 {
        log_state_maintenance("api_key_quota", removed_count, removed_bytes, &states);
        removed_count = 0;
        removed_bytes = 0;
    }

    while states.len() >= MAX_RESPONSE_STATE_ENTRIES
        || state_memory_bytes(&states).saturating_add(entry.estimated_memory_bytes)
            > MAX_RESPONSE_STATE_MEMORY_BYTES
    {
        // Evict from the most heavily used API-key scope first. Session and scope
        // quotas above prevent a single conversation or key from monopolizing memory.
        let mut bytes_by_scope: HashMap<&str, usize> = HashMap::new();
        for (candidate, old) in states.iter() {
            let bytes = bytes_by_scope.entry(candidate.0.as_str()).or_default();
            *bytes = bytes.saturating_add(old.estimated_memory_bytes);
        }
        let Some(heaviest_scope) = bytes_by_scope
            .into_iter()
            .max_by_key(|(_, bytes)| *bytes)
            .map(|(scope, _)| scope.to_string())
        else {
            break;
        };
        let Some(removed) =
            remove_oldest_matching(&mut states, |candidate| candidate.0 == heaviest_scope)
        else {
            break;
        };
        removed_count += 1;
        removed_bytes = removed_bytes.saturating_add(removed.estimated_memory_bytes);
    }
    if removed_count > 0 {
        log_state_maintenance("global_budget", removed_count, removed_bytes, &states);
    }
    states.insert(key, entry);
    log_state_insert_snapshot(&states);
    Ok(())
}

/// Stable client session identity shared by Responses gateway adapters.
/// Blank values are ignored so whitespace cannot bind unrelated conversations together.
pub fn session_identity_of(body: &Value) -> Option<&str> {
    [
        body.get("session_id").and_then(Value::as_str),
        body.get("conversation_id").and_then(Value::as_str),
        body.get("metadata")
            .and_then(|metadata| metadata.get("session_id"))
            .and_then(Value::as_str),
        body.get("metadata")
            .and_then(|metadata| metadata.get("conversation_id"))
            .and_then(Value::as_str),
        body.get("prompt_cache_key").and_then(Value::as_str),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .find(|value| !value.is_empty())
}

/// Add a client-session fingerprint to the existing product/region/API-key scope.
///
/// The raw client identifier never becomes part of the in-memory map key. When a
/// client supplies no stable identity, retain the legacy scope for compatibility.
pub fn state_scope_for_session(scope: &str, session_identity: Option<&str>) -> String {
    match session_identity
        .map(str::trim)
        .filter(|identity| !identity.is_empty())
    {
        Some(identity) => format!(
            "{scope}:session:{}",
            crate::session_headers::request_id_for_session("responses-state", identity)
        ),
        None => scope.to_string(),
    }
}

/// 展开 Responses 的 `input`（字符串或 items 数组）到 chat `messages`。
fn input_to_messages(input: &Value, out: &mut Vec<Value>) {
    match input {
        Value::String(text) => out.push(json!({"role": "user", "content": text})),
        Value::Array(items) => {
            // ★ 并行的多个调用必须并进**同一条** assistant 消息的 `tool_calls`（issue #119）。
            // 每条 item 各自产出一条 assistant 消息，等于把「一次并行调用」拆成多轮：
            // 上游按「assistant 消息数与 tool 结果数」校验 ⇒ 回 400/11148
            // `tool calls and tool results do not match`。`merge_into` 记住可续写的那条消息的下标，
            // 遇到任何**真的产出**了新消息的 item 就清空（否则会把不同轮次合并）。
            let mut merge_into: Option<usize> = None;
            for item in items {
                match item.get("type").and_then(Value::as_str) {
                    // `type` 缺省：容忍 `{role, content}` 简写。
                    Some("message") | None => {
                        let role = item.get("role").and_then(Value::as_str).unwrap_or("user");
                        let content = parts_to_content(item.get("content"));
                        out.push(json!({"role": role, "content": content}));
                        merge_into = None;
                    }
                    Some("function_call") => {
                        let call_id = item.get("call_id").and_then(Value::as_str).unwrap_or("");
                        let name = upstream_tool_name(item);
                        let arguments = item
                            .get("arguments")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        push_tool_call(
                            out,
                            &mut merge_into,
                            json!({
                                "id": call_id,
                                "type": "function",
                                "function": {"name": name, "arguments": arguments},
                            }),
                        );
                    }
                    // ★ freeform 调用的历史项：还原成 chat 的 function 调用 + `{"input": …}`
                    // 参数（与出站降级的形状对得上，多轮 Codex 才不会断）。
                    Some("custom_tool_call") => {
                        let call_id = item.get("call_id").and_then(Value::as_str).unwrap_or("");
                        let name = upstream_tool_name(item);
                        let input = item
                            .get("input")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        push_tool_call(
                            out,
                            &mut merge_into,
                            json!({
                                "id": call_id,
                                "type": "function",
                                "function": {
                                    "name": name,
                                    "arguments": json!({"input": input}).to_string(),
                                },
                            }),
                        );
                    }
                    Some("custom_tool_call_output") | Some("function_call_output") => {
                        let call_id = item.get("call_id").and_then(Value::as_str).unwrap_or("");
                        let content = match item.get("output") {
                            Some(Value::String(text)) => text.clone(),
                            Some(other) => other.to_string(),
                            None => String::new(),
                        };
                        out.push(json!({
                            "role": "tool",
                            "tool_call_id": call_id,
                            "content": content,
                        }));
                        merge_into = None;
                    }
                    // `reasoning` 是**出站**产物；上游不接受 reasoning 作为输入 ⇒ 丢弃。
                    // 丢弃不打断合并：调用之间穿插 reasoning 是 Codex 的常态形状。
                    //
                    // ★ `compaction`：客户端压缩后的**加密摘要**（`encrypted_content`，
                    //   OpenAI 侧签发，本网关与 WB 上游都解不开）。丢弃是唯一正确选择——
                    //   当正文保留只会把 base64 当历史塞进 prompt。代价要说清：压缩点之前
                    //   的前情对模型不可见（2026-11-09 在 Codex 会话 rollout 里确认这类
                    //   item 真实存在且每轮回传）。别把它「修」成透传。
                    Some("compaction") => {}
                    // ★ `additional_tools`：developer 角色的**增量工具声明**（压缩后重新
                    //   声明工具用）。工具清单由请求体顶层 `tools` 全量下发，历史里这份是
                    //   补丁 ⇒ 丢弃不会缺工具（[`additional_tools_items_are_dropped_safely`]）。
                    Some("additional_tools") => {}
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

/// 历史项里的工具名 → 上游函数名：**带 `namespace` 的必须拼回去**。
///
/// 出站时我们把 `namespace` 工具摊平成 `ns__ns__name` 发给上游，而客户端回传的历史项
/// 是**原名 + `namespace` 字段**（因为我们出站时还原过）。不拼回去的话，下一轮发给上游的
/// `tool_calls[].function.name` 与工具清单对不上 —— 有的上游直接 400，有的把它当成未知
/// 函数（多轮 Codex 就此断掉）。
fn upstream_tool_name(item: &Value) -> String {
    let name = item.get("name").and_then(Value::as_str).unwrap_or("");
    match item.get("namespace").and_then(Value::as_str) {
        Some(namespace) if !namespace.is_empty() => mangle_namespaced(namespace, name),
        _ => name.to_string(),
    }
}

/// 追加一条 tool call：上一段仍是「只有 tool_calls 的 assistant」就续写，否则另起一条。
///
/// 判据刻意收窄成「上一条消息 `content` 为 `null` 且已有 `tool_calls`」——
/// 带正文的 assistant 消息不参与合并，避免把上一轮的收尾文本与这一轮的调用并成一条。
fn push_tool_call(out: &mut Vec<Value>, merge_into: &mut Option<usize>, call: Value) {
    if let Some(index) = *merge_into {
        if let Some(array) = out
            .get_mut(index)
            .and_then(|message| message.get_mut("tool_calls"))
            .and_then(Value::as_array_mut)
        {
            array.push(call);
            return;
        }
    }
    out.push(json!({
        "role": "assistant",
        "content": Value::Null,
        "tool_calls": [call],
    }));
    *merge_into = Some(out.len().saturating_sub(1));
}

/// 把 Responses 的 content（字符串 / parts 数组）转成 chat content。
///
/// 纯文本 parts 合并成一个字符串（与上游文本协议一致）；出现图片时退化为
/// chat 的多模态数组（`[{type:"text"},{type:"image_url"}]`）。
fn parts_to_content(content: Option<&Value>) -> Value {
    match content {
        None | Some(Value::Null) => json!(""),
        Some(Value::String(text)) => json!(text),
        Some(Value::Array(parts)) => {
            let mut has_image = false;
            let mut text = String::new();
            let mut multimodal: Vec<Value> = Vec::new();
            for part in parts {
                match part.get("type").and_then(Value::as_str) {
                    Some("input_text") | Some("output_text") | Some("text") | None => {
                        if let Some(part_text) = part.get("text").and_then(Value::as_str) {
                            text.push_str(part_text);
                            multimodal.push(json!({"type": "text", "text": part_text}));
                        }
                    }
                    Some("input_image") => {
                        // `image_url` 既可能是字符串，也可能是 `{url}` 对象；
                        // 两种都要认，否则图片被整条丢弃。
                        let url = part
                            .get("image_url")
                            .and_then(|value| {
                                value
                                    .get("url")
                                    .and_then(Value::as_str)
                                    .or_else(|| value.as_str())
                            })
                            .map(str::to_string);
                        if let Some(url) = url {
                            has_image = true;
                            multimodal
                                .push(json!({"type": "image_url", "image_url": {"url": url}}));
                        }
                    }
                    _ => {}
                }
            }
            if has_image {
                Value::Array(multimodal)
            } else {
                json!(text)
            }
        }
        Some(other) => other.clone(),
    }
}

/// 非流式出口的**唯一**形状构造入参。
///
/// 两条上游的聚合产物形状不同（WB 的 [`CompletionAccumulator`]、Qoder 的
/// `qoder::sse::AggregatedChat`），但 Responses 对象的形状**只能有一份** ——
/// 各自拼一遍必然漂移（改一处另一处静默给旧形状）。
#[derive(Debug, Clone, Copy)]
pub struct ResponsesParts<'a> {
    pub content: &'a str,
    pub reasoning: &'a str,
    /// chat 形态的工具调用：`{id, type, function:{name, arguments}}`。
    pub tool_calls: &'a [Value],
    pub model: Option<&'a str>,
    pub created_at: Option<i64>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// 本次请求里声明为 **custom（freeform）** 的工具名 —— 命中的调用要还原成
    /// `custom_tool_call`，而不是 `function_call`。
    pub custom: &'a HashSet<String>,
    /// 上游原始 usage 统计，用于提取缓存命中及思考细节。
    pub raw_usage: Option<&'a Value>,
}

/// 由聚合结果构造 Responses 对象（非流式出口）。
pub fn to_response_object(
    accumulator: &CompletionAccumulator,
    fallback_model: &str,
    custom: &HashSet<String>,
) -> Value {
    let tool_calls: Vec<Value> = accumulator
        .tool_calls
        .iter()
        .map(|call| {
            json!({
                "id": call.id,
                "type": "function",
                "function": {"name": call.name, "arguments": call.arguments},
            })
        })
        .collect();
    to_response_object_from(
        &ResponsesParts {
            content: &accumulator.content,
            reasoning: &accumulator.reasoning,
            tool_calls: &tool_calls,
            model: accumulator.model.as_deref(),
            created_at: accumulator.created,
            input_tokens: accumulator.prompt_tokens.unwrap_or(0),
            output_tokens: accumulator.completion_tokens.unwrap_or(0),
            custom,
            raw_usage: accumulator.raw_usage.as_ref(),
        },
        fallback_model,
    )
}

/// 构造符合 Responses 协议规范的 `usage` 结构。
///
/// 保留 `input_tokens`、`output_tokens`、`total_tokens`，
/// 并从上游原始 `usage` 中提取并映射 `input_tokens_details.cached_tokens`
/// 与 `output_tokens_details.reasoning_tokens`。
pub(crate) fn build_responses_usage(
    raw_usage: Option<&Value>,
    input_tokens: u64,
    output_tokens: u64,
) -> Value {
    let mut cached_tokens: Option<u64> = None;
    let mut reasoning_tokens: Option<u64> = None;

    if let Some(raw) = raw_usage {
        // 1. 尝试从 prompt_tokens_details 提取 cached_tokens
        if let Some(details) = raw.get("prompt_tokens_details").and_then(Value::as_object) {
            if let Some(cached) = details.get("cached_tokens").and_then(Value::as_u64) {
                cached_tokens = Some(cached);
            }
        }
        // 若 prompt_tokens_details 未包含或为 0，回退尝试 prompt_cache_hit_tokens / cache_read_input_tokens / cached_tokens
        // Presence and value are separate here: an explicitly reported zero is
        // a measured miss, while a missing cache field means the upstream did
        // not observe cache state for this request.
        if cached_tokens.is_none() || cached_tokens == Some(0) {
            if let Some(hit) = raw.get("prompt_cache_hit_tokens").and_then(Value::as_u64) {
                cached_tokens = Some(hit);
            } else if let Some(hit) = raw.get("cache_read_input_tokens").and_then(Value::as_u64) {
                cached_tokens = Some(hit);
            } else if let Some(hit) = raw.get("cached_tokens").and_then(Value::as_u64) {
                cached_tokens = Some(hit);
            }
        }

        // 2. 尝试从 completion_tokens_details 提取 reasoning_tokens
        if let Some(details) = raw
            .get("completion_tokens_details")
            .and_then(Value::as_object)
        {
            if let Some(reasoning) = details.get("reasoning_tokens").and_then(Value::as_u64) {
                reasoning_tokens = Some(reasoning);
            }
        }
        // 若 completion_tokens_details 未包含或为 0，回退尝试 completion_thinking_tokens
        if reasoning_tokens.is_none() || reasoning_tokens == Some(0) {
            if let Some(reasoning) = raw
                .get("completion_thinking_tokens")
                .and_then(Value::as_u64)
            {
                if reasoning > 0 {
                    reasoning_tokens = Some(reasoning);
                }
            }
        }
    }

    let mut input_details = serde_json::Map::new();
    // Codex 侧对 `input_tokens_details.cached_tokens` 是**严格 i64 解析**：缺键会让整条
    // `response.completed` 被客户端丢弃。因此这里**永远写整数**：上游明确报了就透传，
    // 未知 / None 一律兜底 `0`。「未知缓存」的三态语义仍由账本日志（`cacheState` /
    // 日志里的 `cachedTokens: null`）承担，不在 Responses usage 里表达。
    let cached = cached_tokens.unwrap_or(0);
    input_details.insert("cached_tokens".to_string(), json!(cached));

    let mut output_details = serde_json::Map::new();
    output_details.insert(
        "reasoning_tokens".to_string(),
        json!(reasoning_tokens.unwrap_or(0)),
    );

    // 若上游存在 prompt_tokens_details，透传其它扩展字段
    if let Some(raw) = raw_usage {
        if let Some(ptd) = raw.get("prompt_tokens_details").and_then(Value::as_object) {
            for (key, val) in ptd {
                if key != "cached_tokens" {
                    input_details.insert(key.clone(), val.clone());
                }
            }
        }
        if let Some(ctd) = raw
            .get("completion_tokens_details")
            .and_then(Value::as_object)
        {
            for (key, val) in ctd {
                if key != "reasoning_tokens" {
                    output_details.insert(key.clone(), val.clone());
                }
            }
        }
    }

    json!({
        "input_tokens": input_tokens,
        "output_tokens": output_tokens,
        "total_tokens": input_tokens + output_tokens,
        "input_tokens_details": Value::Object(input_details),
        "output_tokens_details": Value::Object(output_details),
    })
}

/// 由**部件**构造 Responses 对象（非流式出口的唯一形状实现，两条上游共用）。
pub fn to_response_object_from(parts: &ResponsesParts<'_>, fallback_model: &str) -> Value {
    let model = parts.model.unwrap_or(fallback_model).to_string();
    let created_at = parts
        .created_at
        .unwrap_or_else(|| chrono::Utc::now().timestamp());

    let mut output: Vec<Value> = Vec::new();
    if !parts.reasoning.is_empty() {
        output.push(json!({
            "id": new_id("rs"),
            "type": "reasoning",
            "summary": [{"type": "summary_text", "text": parts.reasoning}],
        }));
    }
    // 无工具调用时恒输出 message（哪怕是空串），与官方「至少一个 message item」的形状一致。
    if !parts.content.is_empty() || parts.tool_calls.is_empty() {
        output.push(json!({
            "id": new_id("msg"),
            "type": "message",
            "status": "completed",
            "role": "assistant",
            "content": [{"type": "output_text", "text": parts.content, "annotations": []}],
        }));
    }
    for tool_call in parts.tool_calls {
        let call_id = tool_call
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let function = tool_call.get("function");
        let name = function
            .and_then(|function| function.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let arguments = function
            .and_then(|function| function.get("arguments"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if parts.custom.contains(name) {
            // freeform 调用：把 `{"input": …}` 拆回原始 payload。
            output.push(json!({
                "id": new_id("fc"),
                "type": "custom_tool_call",
                "status": "completed",
                "call_id": call_id,
                "name": name,
                "input": unwrap_custom_input(arguments),
            }));
            continue;
        }
        output.push(json!({
            "id": new_id("fc"),
            "type": "function_call",
            "status": "completed",
            "call_id": call_id,
            "name": name,
            "arguments": arguments,
        }));
    }

    let input_tokens = parts.input_tokens;
    let output_tokens = parts.output_tokens;
    json!({
        "id": new_id("resp"),
        "object": "response",
        "created_at": created_at,
        "status": "completed",
        "model": model,
        "output": output,
        // 官方非流式对象带 `output_text` 便捷字段；流式末帧没有它（见 `finish` 的注解）。
        "output_text": parts.content,
        "parallel_tool_calls": true,
        "tools": [],
        "usage": build_responses_usage(parts.raw_usage, input_tokens, output_tokens),
    })
}

/// 生成带前缀的随机 id（`resp_` / `msg_` / `rs_` / `fc_`）。
fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::new_v4().simple())
}

/// 上游 `chat.completions` SSE → **Responses 事件流**。
///
/// 事件编排（与官方一致的最小集）：
/// `response.created` → `response.in_progress` →（按需）`response.output_item.added`
/// / `response.content_part.added` / `response.output_text.delta` … →
/// 收尾 `…done` 事件 → `response.completed`。
///
/// ⚠️ Responses 的流**不以 `data: [DONE]` 结尾**（与 chat completions 不同），
/// 因此本包装**不补** `[DONE]`，`response.completed` 即流终止信号。
pub struct ResponsesSseStream<S> {
    inner: Pin<Box<S>>,
    buffer: Vec<u8>,
    pending: VecDeque<Bytes>,
    finished: bool,
    started: bool,
    seq: i64,
    response_id: String,
    model: String,
    created_at: i64,
    message_id: String,
    reasoning_id: String,
    message_open: bool,
    reasoning_open: bool,
    tool_open: Vec<bool>,
    text: String,
    reasoning: String,
    tool_calls: Vec<ToolCallAccum>,
    usage: Option<Value>,
    /// 声明为 custom（freeform）的工具名：这些调用要按 `custom_tool_call` 事件输出。
    custom: std::sync::Arc<HashSet<String>>,
    /// 请求 transcript + scope，用于只在正常完成时保存 `previous_response_id` 状态。
    state_chain: Option<(String, Vec<Value>)>,
    failed: bool,
    /// ★ issue #129：账号故障自动切换的失败信号（`None` = 开关关闭 / 未接入）。
    failover: Option<ResponsesFailover>,
    codex: Mode,
    retry: Option<Retry>,
    retrying: bool,
    finish_reason: Option<String>,
    saw_done: bool,
    invalid_frame: bool,
}

/// Responses 出口的失败信号 + 对外文案所需的上下文。
struct ResponsesFailover {
    signal: std::sync::Arc<crate::failover::StreamFailure>,
    /// 命中账号的展示名（写进对外文案）。
    account: String,
}

impl<S> ResponsesSseStream<S> {
    /// `custom` 来自**原始** Responses 请求体（[`custom_tool_names`]），
    /// 与出站降级共用同一份集合 ⇒ 声明了 custom 的调用一定会被还原成 custom 事件。
    pub fn new(inner: S, model: String, custom: std::sync::Arc<HashSet<String>>) -> Self {
        Self {
            inner: Box::pin(inner),
            buffer: Vec::new(),
            pending: VecDeque::new(),
            finished: false,
            started: false,
            seq: 0,
            response_id: new_id("resp"),
            model,
            created_at: chrono::Utc::now().timestamp(),
            message_id: new_id("msg"),
            reasoning_id: new_id("rs"),
            message_open: false,
            reasoning_open: false,
            tool_open: Vec::new(),
            text: String::new(),
            reasoning: String::new(),
            tool_calls: Vec::new(),
            usage: None,
            custom,
            state_chain: None,
            failed: false,
            failover: None,
            codex: Mode::Off,
            retry: None,
            retrying: false,
            finish_reason: None,
            saw_done: false,
            invalid_frame: false,
        }
    }

    pub(crate) fn with_codex(mut self, mode: Mode, retry: Option<Retry>) -> Self {
        self.codex = mode;
        if mode.can_retry() {
            self.retry = retry;
        }
        self
    }

    fn message_item(&self) -> Value {
        let mut item = json!({
            "id": self.message_id, "type":"message","status":"completed","role":"assistant",
            "content":[{"type":"output_text","text":self.text,"annotations":[]}],
        });
        if self.codex != Mode::Off && !self.tool_calls.is_empty() {
            item["phase"] = json!("commentary");
        } else if self.codex != Mode::Off && self.finish_reason.as_deref() == Some("stop") {
            item["phase"] = json!("final_answer");
        }
        item
    }

    fn close_upstream(&mut self) {
        if self.codex != Mode::Off {
            if self.fail_on_break() {
                return;
            }
            let reason = self.finish_reason.as_deref();
            if self.invalid_frame
                || !self.buffer.iter().all(u8::is_ascii_whitespace)
                || (!self.saw_done && reason.is_none())
                || (reason == Some("tool_calls") && self.tool_calls.is_empty())
            {
                self.fail(
                    &crate::pool::UpstreamEvent::Server,
                    "incomplete upstream stream",
                );
                return;
            }
            if matches!(reason, Some("length" | "content_filter")) {
                let limit = reason == Some("length");
                self.ensure_started();
                let mut response = self.response_skeleton("incomplete");
                response["incomplete_details"] =
                    json!({"reason":if limit{"max_output_tokens"}else{"content_filter"}});
                response["output"] = if self.message_open {
                    let mut partial = self.message_item();
                    partial["status"] = json!("incomplete");
                    json!([partial])
                } else {
                    json!([])
                };
                response["usage"] = build_responses_usage(
                    self.usage.as_ref(),
                    self.usage
                        .as_ref()
                        .and_then(|u| u["prompt_tokens"].as_u64())
                        .unwrap_or(0),
                    self.usage
                        .as_ref()
                        .and_then(|u| u["completion_tokens"].as_u64())
                        .unwrap_or(0),
                );
                self.push_event(
                    "response.incomplete",
                    json!({"type":"response.incomplete","response":response}),
                );
                self.finished = true;
                return;
            }
            if self.retry.is_some()
                && self.saw_done
                && reason == Some("stop")
                && self.tool_calls.is_empty()
                && codex_continuation::progress(&self.text, self.codex)
            {
                self.retrying = true;
                return;
            }
        }
        self.finish();
        self.finished = true;
    }

    fn complete_retry(&mut self, result: Option<CompletionAccumulator>) {
        let outcome = match result {
            None => "failed",
            Some(acc) => {
                if let Some(extra) = acc.raw_usage.filter(Value::is_object) {
                    let usage = self.usage.get_or_insert_with(|| json!({}));
                    // 两次请求可能采用不同的缓存/推理用量字段，先按原有规则归一化。
                    let first = build_responses_usage(Some(usage), 0, 0);
                    let second = build_responses_usage(Some(&extra), 0, 0);
                    for (raw, mapped, key) in [
                        (
                            "prompt_tokens_details",
                            "input_tokens_details",
                            "cached_tokens",
                        ),
                        (
                            "completion_tokens_details",
                            "output_tokens_details",
                            "reasoning_tokens",
                        ),
                    ] {
                        let total = first[mapped][key]
                            .as_u64()
                            .unwrap_or(0)
                            .saturating_add(second[mapped][key].as_u64().unwrap_or(0));
                        if total > 0 {
                            if !usage[raw].is_object() {
                                usage[raw] = json!({});
                            }
                            usage[raw][key] = json!(total);
                        }
                    }
                    for key in ["prompt_tokens", "completion_tokens"] {
                        usage[key] = json!(usage[key]
                            .as_u64()
                            .unwrap_or(0)
                            .saturating_add(extra[key].as_u64().unwrap_or(0)));
                    }
                }
                if acc.tool_calls.is_empty() {
                    "no_valid_call"
                } else {
                    // 复用原来的增量转换，确保 namespace、custom、done 和续接状态完全一致。
                    for (index, c) in acc.tool_calls.into_iter().enumerate() {
                        self.handle_payload(&json!({"choices":[{"delta":{"tool_calls":[{
                            "index":index,"id":c.id,"type":"function","function":{"name":c.name,"arguments":c.arguments}
                        }]}}]}).to_string());
                    }
                    "recovered"
                }
            }
        };
        buddy_switch_core::modules::runtime_log::info(
            "codex-continuation",
            format!("outcome={outcome} calls={}", self.tool_calls.len()),
        );
        self.finish();
        self.finished = true;
    }

    pub fn with_state_chain(mut self, scope: String, transcript: Vec<Value>) -> Self {
        self.state_chain = Some((scope, transcript));
        self
    }

    /// ★ issue #129：接入失败信号（`None` = 保持原行为）。
    pub fn with_failover(
        mut self,
        signal: Option<std::sync::Arc<crate::failover::StreamFailure>>,
        account: impl Into<String>,
    ) -> Self {
        self.failover = signal.map(|signal| ResponsesFailover {
            signal,
            account: account.into(),
        });
        self
    }

    /// 事件序号：官方从 0 起严格递增。
    fn next_seq(&mut self) -> i64 {
        let seq = self.seq;
        self.seq += 1;
        seq
    }

    /// 组装 `response` 对象的**公共骨架**（`output` / `usage` 由调用方补）。
    fn response_skeleton(&self, status: &str) -> Value {
        json!({
            "id": self.response_id,
            "object": "response",
            "created_at": self.created_at,
            "status": status,
            "model": self.model,
            "parallel_tool_calls": true,
            "tools": [],
        })
    }

    fn push_event(&mut self, event: &str, mut data: Value) {
        let seq = self.next_seq();
        if let Some(object) = data.as_object_mut() {
            object.insert("sequence_number".to_string(), json!(seq));
        }
        self.pending.push_back(sse_event(event, &data));
    }

    /// 首次产出前补 `response.created` + `response.in_progress`。
    fn ensure_started(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        let created = self.response_skeleton("in_progress");
        self.push_event(
            "response.created",
            json!({"type": "response.created", "response": created}),
        );
        let in_progress = self.response_skeleton("in_progress");
        self.push_event(
            "response.in_progress",
            json!({"type": "response.in_progress", "response": in_progress}),
        );
    }

    fn open_reasoning(&mut self) {
        if self.reasoning_open {
            return;
        }
        self.reasoning_open = true;
        let id = self.reasoning_id.clone();
        self.push_event(
            "response.output_item.added",
            json!({
                "type": "response.output_item.added",
                "output_index": 0,
                "item": {"id": id, "type": "reasoning", "summary": []},
            }),
        );
        let id = self.reasoning_id.clone();
        self.push_event(
            "response.reasoning_summary_part.added",
            json!({
                "type": "response.reasoning_summary_part.added",
                "item_id": id,
                "output_index": 0,
                "summary_index": 0,
                "part": {"type": "summary_text", "text": ""},
            }),
        );
    }

    fn open_message(&mut self) {
        if self.message_open {
            return;
        }
        self.message_open = true;
        let id = self.message_id.clone();
        self.push_event(
            "response.output_item.added",
            json!({
                "type": "response.output_item.added",
                "output_index": 1,
                "item": {
                    "id": id,
                    "type": "message",
                    "status": "in_progress",
                    "role": "assistant",
                    "content": [],
                },
            }),
        );
        let id = self.message_id.clone();
        self.push_event(
            "response.content_part.added",
            json!({
                "type": "response.content_part.added",
                "item_id": id,
                "output_index": 1,
                "content_index": 0,
                "part": {"type": "output_text", "text": "", "annotations": []},
            }),
        );
    }

    fn open_tool(&mut self, index: usize) {
        while self.tool_open.len() <= index {
            self.tool_open.push(false);
        }
        if self.tool_open[index] {
            return;
        }
        self.tool_open[index] = true;
        let item = &self.tool_calls[index];
        let item_id = if item.id.is_empty() {
            new_id("fc")
        } else {
            item.id.clone()
        };
        let name = item.name.clone();
        let custom = self.custom.contains(&name);
        let output_index = 2 + index;
        let mut item = if custom {
            // freeform 工具：官方事件的 item 形状是 `custom_tool_call` + `input`。
            json!({
                "id": item_id,
                "type": "custom_tool_call",
                "status": "in_progress",
                "call_id": item.id,
                "name": name,
                "input": "",
            })
        } else {
            json!({
                "id": item_id,
                "type": "function_call",
                "status": "in_progress",
                "call_id": item.id,
                "name": name,
                "arguments": "",
            })
        };
        // ★ issue #142：命名空间工具要还原成「原名 + namespace」再交给客户端。
        restore_tool_identity(&mut item, &name);
        self.push_event(
            "response.output_item.added",
            json!({
                "type": "response.output_item.added",
                "output_index": output_index,
                "item": item,
            }),
        );
    }

    /// 吞入一个上游 SSE `data:` 负载，产出 0..n 个 Responses 事件。
    fn handle_payload(&mut self, payload: &str) {
        if payload == "[DONE]" {
            self.saw_done = true;
            return;
        }
        if payload.is_empty() {
            return;
        }
        let Ok(chunk) = serde_json::from_str::<Value>(payload) else {
            self.invalid_frame = true;
            return;
        };
        if let Some(usage) = chunk.get("usage").filter(|u| u.is_object()) {
            self.usage = Some(usage.clone());
        }
        // 上游中途报错（Qoder 的 `event:error` 帧、WB 的 `{"error":{…}}` 分片）——
        // **必须转成 Responses 的 `error` 事件**：否则本层只看到「没有 choices」，
        // 静默走完 `response.completed` ⇒ 客户端拿到「200 + 空回答」，故障隐身。
        //
        // ★ issue #129：对外形状走 `failover::client_error`（含等价 HTTP 状态码）。
        //   上游私有码（`6004` / `12153`）客户端一个都归不了类 ⇒ `PI_AI_ERROR`（终态），
        //   而流中途的账号故障本可以靠「换号 + 重跑」救回来。
        if let Some(error) = chunk.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| error.to_string());
            let status = match error.get("code") {
                Some(Value::Number(number)) => number.as_u64().unwrap_or(502).min(u16::MAX as u64),
                Some(Value::String(text)) => text.parse::<u64>().unwrap_or(502),
                _ => 502,
            } as u16;
            // 把上游给的码折成内部事件，好让对外形状与其他两条协议**同一口径**。
            let event = crate::pool::classify_event(status, &message);
            self.fail(&event, &message);
            return;
        }
        let Some(choice) = chunk
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|choices| choices.first())
        else {
            return;
        };
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish_reason = Some(reason.to_owned());
        }
        let Some(delta) = choice.get("delta") else {
            return;
        };

        if let Some(reasoning) = delta.get("reasoning_content").and_then(Value::as_str) {
            if !reasoning.is_empty() {
                self.ensure_started();
                self.open_reasoning();
                self.reasoning.push_str(reasoning);
                let id = self.reasoning_id.clone();
                self.push_event(
                    "response.reasoning_summary_text.delta",
                    json!({
                        "type": "response.reasoning_summary_text.delta",
                        "item_id": id,
                        "output_index": 0,
                        "summary_index": 0,
                        "delta": reasoning,
                    }),
                );
            }
        }

        if let Some(content) = delta.get("content").and_then(Value::as_str) {
            if !content.is_empty() {
                self.ensure_started();
                self.open_message();
                self.text.push_str(content);
                let id = self.message_id.clone();
                self.push_event(
                    "response.output_text.delta",
                    json!({
                        "type": "response.output_text.delta",
                        "item_id": id,
                        "output_index": 1,
                        "content_index": 0,
                        "delta": content,
                    }),
                );
            }
        }

        if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for tool_call in tool_calls {
                let index = tool_call
                    .get("index")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0) as usize;
                while self.tool_calls.len() <= index {
                    self.tool_calls.push(ToolCallAccum::default());
                }
                let slot = &mut self.tool_calls[index];
                if let Some(id) = tool_call.get("id").and_then(Value::as_str) {
                    if !id.is_empty() {
                        slot.id = id.to_string();
                    }
                }
                let mut argument_delta = String::new();
                if let Some(function) = tool_call.get("function") {
                    if let Some(name) = function.get("name").and_then(Value::as_str) {
                        if !name.is_empty() {
                            slot.name.push_str(name);
                        }
                    }
                    if let Some(arguments) = function.get("arguments").and_then(Value::as_str) {
                        slot.arguments.push_str(arguments);
                        argument_delta = arguments.to_string();
                    }
                }
                self.ensure_started();
                self.open_tool(index);
                if !argument_delta.is_empty() {
                    let item_id = self.tool_calls[index].id.clone();
                    let custom = self.custom.contains(&self.tool_calls[index].name);
                    /* ★ freeform 的增量**刻意不发**：上游给的是 `{"input":"…"}` 的 JSON 片段，
                    而 `custom_tool_call_input.delta` 的语义是**原文片段**。把 JSON 片段当原文
                    发出去，按规范累加 delta 的客户端会拼出一坨 `{"input":"…"}`（协议违约）。
                    原文只在 `.done` / `output_item.done` 里给（Codex 正是读那里）。
                    （参考实现发的是 JSON 片段，实测 Codex 能用，但对别的客户端是隐患。） */
                    if !custom {
                        self.push_event(
                            "response.function_call_arguments.delta",
                            json!({
                                "type": "response.function_call_arguments.delta",
                                "item_id": item_id,
                                "output_index": 2 + index,
                                "delta": argument_delta,
                            }),
                        );
                    }
                }
            }
        }
    }

    /// ★ issue #129：把一次流内失败转成 Responses 的 `error` 事件并**终止**本轮。
    ///
    /// **不补** `response.completed`：客户端见到 `error` 即终止，再补一个「正常结束」
    /// 会把失败重新伪装成成功（正是本 issue 要修的形态）。
    fn fail(&mut self, event: &crate::pool::UpstreamEvent, _detail: &str) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.failed = true;
        self.ensure_started();
        let account = self
            .failover
            .as_ref()
            .map(|tail| tail.account.as_str())
            .unwrap_or("");
        let error = crate::failover::client_error(event, account, &self.model);
        self.pending
            .push_back(crate::failover::responses_error_event(&error));
    }

    /// ★ issue #129：断流收尾。返回 `true` 表示已按失败处理（发了 `error` 事件），
    /// 调用方**不要**再 `finish()`；`false` 表示开关关闭 / 无失败记录 ⇒ 走原路径。
    fn fail_on_break(&mut self) -> bool {
        let Some(tail) = self.failover.as_ref() else {
            return false;
        };
        if !tail.signal.is_enabled() {
            return false;
        }
        let Some(failure) = tail.signal.peek() else {
            return false;
        };
        self.fail(&failure.event, &failure.detail);
        true
    }

    /// 收尾：关闭所有已开 item，再发 `response.completed`。
    fn finish(&mut self) {
        if !self.started {
            // 上游一个增量都没给（例如直接报错）：仍给出完整的 created/completed 骨架，
            // 避免下游拿到「零事件」的空流而挂起。
            self.ensure_started();
        }
        if self.reasoning_open {
            let text = self.reasoning.clone();
            let id = self.reasoning_id.clone();
            self.push_event(
                "response.reasoning_summary_text.done",
                json!({
                    "type": "response.reasoning_summary_text.done",
                    "item_id": id,
                    "output_index": 0,
                    "summary_index": 0,
                    "text": text,
                }),
            );
            let id = self.reasoning_id.clone();
            self.push_event(
                "response.reasoning_summary_part.done",
                json!({
                    "type": "response.reasoning_summary_part.done",
                    "item_id": id,
                    "output_index": 0,
                    "summary_index": 0,
                    "part": {"type": "summary_text", "text": self.reasoning},
                }),
            );
            let id = self.reasoning_id.clone();
            self.push_event(
                "response.output_item.done",
                json!({
                    "type": "response.output_item.done",
                    "output_index": 0,
                    "item": {
                        "id": id,
                        "type": "reasoning",
                        "summary": [{"type": "summary_text", "text": self.reasoning}],
                    },
                }),
            );
        }
        if self.message_open {
            let id = self.message_id.clone();
            self.push_event(
                "response.output_text.done",
                json!({
                    "type": "response.output_text.done",
                    "item_id": id,
                    "output_index": 1,
                    "content_index": 0,
                    "text": self.text,
                }),
            );
            let id = self.message_id.clone();
            self.push_event(
                "response.content_part.done",
                json!({
                    "type": "response.content_part.done",
                    "item_id": id,
                    "output_index": 1,
                    "content_index": 0,
                    "part": {"type": "output_text", "text": self.text, "annotations": []},
                }),
            );
            self.push_event(
                "response.output_item.done",
                json!({
                    "type": "response.output_item.done",
                    "output_index": 1,
                    "item": self.message_item(),
                }),
            );
        }
        for index in 0..self.tool_calls.len() {
            if !self.tool_open.get(index).copied().unwrap_or(false) {
                continue;
            }
            let item = &self.tool_calls[index];
            let item_id = if item.id.is_empty() {
                new_id("fc")
            } else {
                item.id.clone()
            };
            let arguments = item.arguments.clone();
            let custom = self.custom.contains(&item.name);
            if custom {
                // freeform：`.done` 给**拆好的原文**（`{"input": …}` → 原文），
                // 客户端据此拿到 apply_patch 的完整补丁文本。
                self.push_event(
                    "response.custom_tool_call_input.done",
                    json!({
                        "type": "response.custom_tool_call_input.done",
                        "item_id": item_id,
                        "output_index": 2 + index,
                        "input": unwrap_custom_input(&arguments),
                    }),
                );
            } else {
                self.push_event(
                    "response.function_call_arguments.done",
                    json!({
                        "type": "response.function_call_arguments.done",
                        "item_id": item_id,
                        "output_index": 2 + index,
                        "arguments": arguments,
                    }),
                );
            }
            let item_id = self.tool_calls[index].id.clone();
            let name = self.tool_calls[index].name.clone();
            let arguments = self.tool_calls[index].arguments.clone();
            let mut done_item = if custom {
                json!({
                    "id": item_id,
                    "type": "custom_tool_call",
                    "status": "completed",
                    "call_id": self.tool_calls[index].id,
                    "name": name,
                    "input": unwrap_custom_input(&arguments),
                })
            } else {
                json!({
                    "id": item_id,
                    "type": "function_call",
                    "status": "completed",
                    "call_id": self.tool_calls[index].id,
                    "name": name,
                    "arguments": arguments,
                })
            };
            restore_tool_identity(&mut done_item, &name);
            self.push_event(
                "response.output_item.done",
                json!({
                    "type": "response.output_item.done",
                    "output_index": 2 + index,
                    "item": done_item,
                }),
            );
        }

        let input_tokens = self
            .usage
            .as_ref()
            .and_then(|usage| usage.get("prompt_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let output_tokens = self
            .usage
            .as_ref()
            .and_then(|usage| usage.get("completion_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);

        let mut output: Vec<Value> = Vec::new();
        if self.reasoning_open {
            output.push(json!({
                "id": self.reasoning_id,
                "type": "reasoning",
                "summary": [{"type": "summary_text", "text": self.reasoning}],
            }));
        }
        if self.message_open {
            output.push(self.message_item());
        }
        for index in 0..self.tool_calls.len() {
            if !self.tool_open.get(index).copied().unwrap_or(false) {
                continue;
            }
            let item = &self.tool_calls[index];
            let mut value = if self.custom.contains(&item.name) {
                json!({
                    "id": item.id,
                    "type": "custom_tool_call",
                    "status": "completed",
                    "call_id": item.id,
                    "name": item.name,
                    "input": unwrap_custom_input(&item.arguments),
                })
            } else {
                json!({
                    "id": item.id,
                    "type": "function_call",
                    "status": "completed",
                    "call_id": item.id,
                    "name": item.name,
                    "arguments": item.arguments,
                })
            };
            // ★ issue #142：`response.completed` 的 output 与 added/done 必须**同一形状**。
            restore_tool_identity(&mut value, &item.name);
            output.push(value);
        }

        let mut response = self.response_skeleton("completed");
        if let Some(object) = response.as_object_mut() {
            object.insert("output".to_string(), Value::Array(output));
            object.insert(
                "usage".to_string(),
                build_responses_usage(self.usage.as_ref(), input_tokens, output_tokens),
            );
        }
        if !self.failed {
            if let Some((scope, transcript)) = self.state_chain.as_ref() {
                let output = response
                    .get("output")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                if let Err(message) =
                    remember_response_state(scope, &self.response_id, transcript, output)
                {
                    // The upstream generation is already complete. Losing a
                    // continuation cache must not erase the answer that was
                    // streamed and consumed by the client. Keep the response
                    // completed and expose the lost continuation as a warning.
                    eprintln!(
                        "[gateway] Responses continuation state not stored for {}: {}",
                        self.response_id, message
                    );
                    if message.contains("upstream generation completed") {
                        if let Some(object) = response.as_object_mut() {
                            object.insert(
                                "x_buddy_switch_continuation_warning".to_string(),
                                Value::String(message),
                            );
                        }
                    }
                }
            }
        }
        self.push_event(
            "response.completed",
            json!({"type": "response.completed", "response": response}),
        );
    }

    /// 按行切分上游字节并处理完整的 SSE 行。
    fn ingest(&mut self, chunk: &[u8]) {
        self.buffer.extend_from_slice(chunk);
        while let Some(position) = self.buffer.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=position).collect();
            let text = String::from_utf8_lossy(&line);
            let trimmed = text.trim_end_matches(['\r', '\n']);
            if let Some(rest) = trimmed.strip_prefix("data:") {
                let payload = rest.trim();
                if !payload.is_empty() {
                    /* ★ issue #129：每帧先判错误信封（`{"code":6004,…}` 这种没有
                    `error` 字段的形态，`handle_payload` 的旧分支看不见）⇒ 从前它落到
                    「没有 choices ⇒ 丢弃」，最后 `finish()` 补 `response.completed`
                    = 把失败伪装成正常结束。 */
                    if let Some(found) = crate::protocol::error_sniffer::sniff_payload(payload) {
                        self.fail(&found.event, &found.message);
                        continue;
                    }
                    self.handle_payload(payload);
                }
            }
        }
        if self.buffer.len() > MAX_LINE_BUFFER_BYTES {
            self.invalid_frame = true;
            self.buffer.clear();
        }
    }
}

impl<S, E> Stream for ResponsesSseStream<S>
where
    S: Stream<Item = Result<Bytes, E>>,
    E: std::fmt::Debug,
{
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            if let Some(chunk) = this.pending.pop_front() {
                return Poll::Ready(Some(Ok(chunk)));
            }
            if this.finished {
                return Poll::Ready(None);
            }
            if this.retrying {
                if let Some(retry) = this.retry.as_mut() {
                    let result = std::task::ready!(retry.as_mut().poll(cx));
                    this.retry = None;
                    this.complete_retry(result);
                    continue;
                }
            }
            match this.inner.as_mut().poll_next(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => {
                    this.close_upstream();
                    // 回到循环顶部逐条发完 `pending`（`finish` 会一次产出多条事件，
                    // 只 pop 一条就把其余丢掉了）。
                    continue;
                }
                Poll::Ready(Some(Err(error))) => {
                    eprintln!("[gateway] Responses 上游 SSE 流中途异常: {error:?}");
                    this.failed = true;
                    /* ★ issue #129 §3.3：断流是**账号级失败**，不是「模型说完了」。
                    开关开启时发 `error` 事件（可重试）而不是 `finish()` 补
                    `response.completed`。 */
                    if !this.fail_on_break() {
                        if this.codex != Mode::Off {
                            this.fail(&crate::pool::UpstreamEvent::Server, "upstream disconnected");
                        } else {
                            this.finish();
                        }
                    }
                    this.finished = true;
                    continue;
                }
                Poll::Ready(Some(Ok(chunk))) => this.ingest(&chunk),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;

    fn chunk(text: &str) -> Result<Bytes, std::io::Error> {
        Ok(Bytes::from(text.to_string()))
    }

    /// 没有 freeform 工具的常规用例。
    fn empty_custom() -> std::sync::Arc<HashSet<String>> {
        std::sync::Arc::new(HashSet::new())
    }

    async fn collect_events<S>(stream: S) -> Vec<Value>
    where
        S: Stream<Item = Result<Bytes, std::io::Error>> + Unpin,
    {
        let chunks: Vec<Result<Bytes, std::io::Error>> = stream.collect().await;
        let mut bytes = Vec::new();
        for chunk in chunks {
            bytes.extend_from_slice(&chunk.unwrap());
        }
        let text = String::from_utf8(bytes).unwrap();
        text.split("\n\n")
            .filter(|block| !block.trim().is_empty())
            .filter_map(|block| {
                block
                    .lines()
                    .find_map(|line| line.strip_prefix("data: "))
                    .and_then(|payload| serde_json::from_str::<Value>(payload).ok())
            })
            .collect()
    }

    fn event_types(events: &[Value]) -> Vec<String> {
        events
            .iter()
            .filter_map(|event| event.get("type").and_then(Value::as_str))
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn previous_response_id_restores_transcript_only_within_its_scope() {
        let scope = format!("state-chain-test:{}", uuid::Uuid::new_v4());
        let response_id = new_id("resp");
        let prior_input = json!({"type": "message", "role": "user", "content": "first"});
        let prior_output = json!({
            "id": new_id("msg"),
            "type": "message",
            "status": "completed",
            "role": "assistant",
            "content": [{"type": "output_text", "text": "answer"}],
        });
        remember_response_state(
            &scope,
            &response_id,
            std::slice::from_ref(&prior_input),
            std::slice::from_ref(&prior_output),
        )
        .expect("small response state should fit in the configured budget");

        let (prepared, transcript, _) = prepare_request_with_state(
            &json!({"previous_response_id": response_id, "input": "next"}),
            &scope,
        )
        .expect("same scope must resume the response");
        assert_eq!(prepared["input"][0], prior_input);
        assert_eq!(prepared["input"][1], prior_output);
        assert_eq!(prepared["input"][2]["content"], "next");
        assert_eq!(transcript, prepared["input"].as_array().unwrap().clone());

        let other_scope = format!("state-chain-other:{}", uuid::Uuid::new_v4());
        assert!(prepare_request_with_state(
            &json!({"previous_response_id": response_id, "input": "must not leak"}),
            &other_scope,
        )
        .is_err());
    }

    #[test]
    fn response_state_identity_is_inherited_when_a_continuation_omits_identity() {
        let base_scope = format!("state-chain-identity:{}", uuid::Uuid::new_v4());
        let scoped = state_scope_for_session(&base_scope, Some("agent-session-a"));
        let response_id = new_id("resp");
        let input = json!({"type": "message", "role": "user", "content": "first"});
        let output = json!({"type": "message", "role": "assistant", "content": []});
        remember_response_state(
            &scoped,
            &response_id,
            std::slice::from_ref(&input),
            std::slice::from_ref(&output),
        )
        .expect("small response state should fit in the configured budget");

        let (_, _, continued_scope) = prepare_request_with_state(
            &json!({"previous_response_id": response_id, "input": "next"}),
            &base_scope,
        )
        .expect("an ID-less continuation should inherit its unique stored session scope");
        assert_eq!(continued_scope, scoped);
    }

    #[test]
    fn response_state_rejects_a_different_session_and_binds_an_unscoped_chain() {
        let base_scope = format!("state-chain-binding:{}", uuid::Uuid::new_v4());
        let response_id = new_id("resp");
        let input = json!({"type": "message", "role": "user", "content": "first"});
        let output = json!({"type": "message", "role": "assistant", "content": []});
        remember_response_state(
            &base_scope,
            &response_id,
            std::slice::from_ref(&input),
            std::slice::from_ref(&output),
        )
        .expect("small response state should fit in the configured budget");

        let session_a = state_scope_for_session(&base_scope, Some("agent-session-a"));
        let (_, _, bound_scope) = prepare_request_with_state(
            &json!({"previous_response_id": response_id, "input": "next"}),
            &session_a,
        )
        .expect("the first stable session identity should bind an unscoped chain");
        assert_eq!(bound_scope, session_a);

        let session_b = state_scope_for_session(&base_scope, Some("agent-session-b"));
        assert!(prepare_request_with_state(
            &json!({"previous_response_id": response_id, "input": "must not leak"}),
            &session_b,
        )
        .is_err());
    }

    #[tokio::test]
    async fn completed_stream_persists_state_but_broken_stream_does_not() {
        let scope = format!("state-chain-stream:{}", uuid::Uuid::new_v4());
        let transcript = vec![json!({"type": "message", "role": "user", "content": "hi"})];
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(vec![
                chunk("data: {\"choices\":[{\"delta\":{\"content\":\"hello\"},\"finish_reason\":\"stop\"}] }\n\n"),
                chunk("data: [DONE]\n\n"),
            ]),
            "m".to_string(),
            empty_custom(),
        )
        .with_state_chain(scope.clone(), transcript);
        let events = collect_events(stream).await;
        let response_id = events
            .iter()
            .find(|event| event["type"] == "response.completed")
            .and_then(|event| event["response"]["id"].as_str())
            .expect("completed response must include its id")
            .to_string();
        assert!(prepare_request_with_state(
            &json!({"previous_response_id": response_id, "input": "next"}),
            &scope,
        )
        .is_ok());

        let broken_scope = format!("state-chain-broken:{}", uuid::Uuid::new_v4());
        let broken_chunks: Vec<Result<Bytes, std::io::Error>> =
            vec![Err(std::io::Error::other("connection reset"))];
        let broken_stream = ResponsesSseStream::new(
            futures_util::stream::iter(broken_chunks),
            "m".to_string(),
            empty_custom(),
        )
        .with_state_chain(broken_scope.clone(), vec![]);
        let broken_id = broken_stream.response_id.clone();
        let _ = collect_events(broken_stream).await;
        assert!(prepare_request_with_state(
            &json!({"previous_response_id": broken_id, "input": "next"}),
            &broken_scope,
        )
        .is_err());
    }

    #[tokio::test]
    async fn completed_stream_keeps_generated_text_when_state_cannot_be_stored() {
        let scope = format!("state-chain-too-large:{}", uuid::Uuid::new_v4());
        let transcript = vec![json!({
            "type": "message",
            "role": "user",
            "content": "x".repeat(MAX_RESPONSE_SESSION_MEMORY_BYTES / RESPONSE_STATE_MEMORY_FACTOR + 1024)
        })];
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(vec![
                chunk("data: {\"choices\":[{\"delta\":{\"content\":\"generated answer\"},\"finish_reason\":\"stop\"}] }\n\n"),
                chunk("data: [DONE]\n\n"),
            ]),
            "m".to_string(),
            empty_custom(),
        )
        .with_state_chain(scope, transcript);
        let events = collect_events(stream).await;
        let completed = events
            .iter()
            .find(|event| event["type"] == "response.completed")
            .expect("an already generated answer must still complete");
        assert_eq!(
            completed["response"]["output"][0]["content"][0]["text"],
            "generated answer"
        );
        assert!(completed["response"]["x_buddy_switch_continuation_warning"]
            .as_str()
            .is_some_and(|message| message.contains("No continuation state was saved")));
        assert!(
            !events.iter().any(|event| event["type"] == "error"),
            "continuation cache failure must not replace an already completed model answer"
        );
    }
    #[test]
    fn upstream_request_translates_input_and_instructions() {
        let body = json!({
            "model": "glm-5.2",
            "instructions": "You are terse.",
            "input": "hi",
            "max_output_tokens": 128,
            "temperature": 0.3,
        });
        let upstream = to_upstream_request(&body);
        assert_eq!(upstream["model"], "glm-5.2");
        assert_eq!(upstream["max_tokens"], 128);
        assert_eq!(upstream["temperature"], 0.3);
        assert_eq!(upstream["stream"], json!(true), "上游恒为流式");
        assert_eq!(upstream["messages"][0]["role"], "system");
        assert_eq!(upstream["messages"][0]["content"], "You are terse.");
        assert_eq!(upstream["messages"][1]["role"], "user");
        assert_eq!(upstream["messages"][1]["content"], "hi");
    }

    #[test]
    fn upstream_request_translates_items_tools_and_tool_choice() {
        let body = json!({
            "model": "m",
            "input": [
                {"type": "message", "role": "user", "content": [
                    {"type": "input_text", "text": "part one "},
                    {"type": "input_text", "text": "part two"}
                ]},
                {"type": "function_call", "call_id": "call_1", "name": "get_weather", "arguments": "{\"city\":\"SF\"}"},
                {"type": "function_call_output", "call_id": "call_1", "output": "sunny"},
                {"type": "reasoning", "summary": []}
            ],
            "tools": [
                {"type": "function", "name": "get_weather", "description": "d", "parameters": {"type": "object"}},
                {"type": "web_search"}
            ],
            "tool_choice": {"type": "function", "name": "get_weather"},
        });
        let upstream = to_upstream_request(&body);
        // 纯文本 parts 合并成字符串
        assert_eq!(upstream["messages"][0]["content"], "part one part two");
        // function_call → assistant.tool_calls
        assert_eq!(upstream["messages"][1]["role"], "assistant");
        assert_eq!(
            upstream["messages"][1]["tool_calls"][0]["function"]["name"],
            "get_weather"
        );
        // function_call_output → tool 消息
        assert_eq!(upstream["messages"][2]["role"], "tool");
        assert_eq!(upstream["messages"][2]["tool_call_id"], "call_1");
        assert_eq!(upstream["messages"][2]["content"], "sunny");
        // reasoning item 被丢弃（上游不接受）
        assert_eq!(upstream["messages"].as_array().unwrap().len(), 3);
        // 内置工具被跳过，只剩 function
        assert_eq!(upstream["tools"].as_array().unwrap().len(), 1);
        assert_eq!(upstream["tools"][0]["function"]["name"], "get_weather");
        assert_eq!(upstream["tool_choice"]["function"]["name"], "get_weather");
    }

    /// Codex 会把 `compaction`（加密摘要）与 `additional_tools`（增量工具声明）回传到
    /// `input` 里。两者都必须**被丢弃且不产生消息**：
    ///
    /// - `compaction.encrypted_content` 是 base64 密文，漏进正文等于把几万字符当历史
    ///   发给上游（白烧上下文窗口，且模型读到一堆乱码）；
    /// - `additional_tools` 只是 `tools` 顶层的补丁，变成消息会破坏 role 序列。
    #[test]
    fn compaction_and_additional_tools_items_are_dropped_safely() {
        let body = json!({
            "model": "m",
            "input": [
                {
                    "type": "additional_tools",
                    "role": "developer",
                    "tools": [{"type": "function", "name": "exec"}]
                },
                {"type": "message", "role": "user", "content": "hi"},
                {"type": "compaction", "id": "cmp_1", "encrypted_content": "gAAAAABsecret"},
                {"type": "message", "role": "assistant", "content": "ok"}
            ]
        });
        let upstream = to_upstream_request(&body);
        let messages = upstream["messages"].as_array().unwrap();
        assert_eq!(
            messages.len(),
            2,
            "只有两条真消息：加密摘要与增量工具都不该变成消息"
        );
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[1]["role"], "assistant");
        let flattened = serde_json::to_string(messages).unwrap();
        assert!(
            !flattened.contains("gAAAAABsecret"),
            "加密摘要**不得**进入上游正文：{flattened}"
        );
    }

    /// issue #119：并行的多个 `function_call` 若各自产出一条 assistant 消息，上游按
    /// 「tool calls ↔ tool results 对不上」回 400/11148。必须并进同一条消息。
    #[test]
    fn parallel_function_calls_share_one_assistant_message() {
        let body = json!({
            "model": "m",
            "input": [
                {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "go"}]},
                {"type": "reasoning", "summary": []},
                {"type": "function_call", "call_id": "c0", "name": "exec_command", "arguments": "{\"cmd\":\"ls\"}"},
                // 调用之间穿插 reasoning 不打断合并（Codex 的常态形状）
                {"type": "reasoning", "summary": []},
                {"type": "function_call", "call_id": "c1", "name": "exec_command", "arguments": "{\"cmd\":\"pwd\"}"},
                {"type": "function_call_output", "call_id": "c0", "output": "ok"},
                {"type": "function_call_output", "call_id": "c1", "output": "ok"}
            ]
        });
        let upstream = to_upstream_request(&body);
        let messages = upstream["messages"].as_array().unwrap();
        assert_eq!(
            messages.len(),
            4,
            "user + 一条 assistant + 两条 tool: {messages:?}"
        );
        assert_eq!(messages[1]["role"], "assistant");
        let calls = messages[1]["tool_calls"].as_array().unwrap();
        assert_eq!(
            calls.len(),
            2,
            "并行调用必须在同一条 assistant 消息里: {calls:?}"
        );
        assert_eq!(calls[0]["id"], "c0");
        assert_eq!(calls[1]["id"], "c1");
        assert_eq!(messages[2]["tool_call_id"], "c0");
        assert_eq!(messages[3]["tool_call_id"], "c1");
    }

    /// 反向守卫：调用 → 结果 → 再调用（第二轮）**不得**被并进上一轮的 assistant 消息。
    #[test]
    fn tool_calls_after_tool_result_start_a_new_assistant_message() {
        let body = json!({
            "model": "m",
            "input": [
                {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "go"}]},
                {"type": "function_call", "call_id": "c0", "name": "f", "arguments": "{}"},
                {"type": "function_call_output", "call_id": "c0", "output": "ok"},
                {"type": "function_call", "call_id": "c1", "name": "f", "arguments": "{}"},
                {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "done"}]},
                {"type": "function_call", "call_id": "c2", "name": "f", "arguments": "{}"}
            ]
        });
        let upstream = to_upstream_request(&body);
        let messages = upstream["messages"].as_array().unwrap();
        // user / assistant(c0) / tool / assistant(c1) / assistant(text) / assistant(c2)
        assert_eq!(messages.len(), 6, "{messages:?}");
        assert_eq!(messages[1]["tool_calls"].as_array().unwrap().len(), 1);
        assert_eq!(messages[3]["tool_calls"].as_array().unwrap().len(), 1);
        // 带正文的 assistant 消息不参与合并
        assert_eq!(messages[4]["content"], "done");
        assert!(
            messages[4].get("tool_calls").is_none(),
            "文本消息不得被塞 tool_calls"
        );
        assert_eq!(messages[5]["tool_calls"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn upstream_request_maps_image_parts_to_multimodal() {
        let body = json!({
            "model": "m",
            "input": [{"type": "message", "role": "user", "content": [
                {"type": "input_text", "text": "look"},
                {"type": "input_image", "image_url": "https://example.com/a.png"}
            ]}],
        });
        let upstream = to_upstream_request(&body);
        let content = &upstream["messages"][0]["content"];
        assert!(content.is_array(), "含图片时必须走多模态数组: {content}");
        assert_eq!(content[1]["type"], "image_url");
        assert_eq!(content[1]["image_url"]["url"], "https://example.com/a.png");
    }

    #[test]
    fn response_object_from_accumulator_has_expected_shape() {
        let sse = concat!(
            "data: {\"id\":\"c1\",\"model\":\"m\",\"created\":7,\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"lo\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}\n\n",
            "data: [DONE]\n\n",
        );
        let accumulator = CompletionAccumulator::from_sse(sse);
        let response = to_response_object(&accumulator, "fallback", &HashSet::new());
        assert_eq!(response["object"], "response");
        assert_eq!(response["status"], "completed");
        assert_eq!(response["model"], "m");
        assert_eq!(response["created_at"], 7);
        assert_eq!(response["output_text"], "Hello");
        assert_eq!(response["output"][0]["type"], "message");
        assert_eq!(response["output"][0]["content"][0]["text"], "Hello");
        assert_eq!(response["usage"]["input_tokens"], 3);
        assert_eq!(response["usage"]["output_tokens"], 2);
        assert_eq!(response["usage"]["total_tokens"], 5);
        assert!(
            response["id"].as_str().unwrap().starts_with("resp_"),
            "id 需带 resp_ 前缀"
        );
    }

    #[test]
    fn response_object_includes_function_calls() {
        let sse = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"f\",\"arguments\":\"{}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n";
        let accumulator = CompletionAccumulator::from_sse(sse);
        let response = to_response_object(&accumulator, "m", &HashSet::new());
        assert_eq!(response["output"][0]["type"], "function_call");
        assert_eq!(response["output"][0]["call_id"], "call_1");
        assert_eq!(response["output"][0]["name"], "f");
        // 无正文时不产生空 message item
        assert!(
            response["output"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["type"] != "message"),
            "有工具调用且无正文时不应输出空 message: {}",
            response["output"]
        );
    }

    #[tokio::test]
    async fn stream_emits_full_event_sequence_for_text() {
        let input = vec![
            chunk("data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n"),
            chunk("data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n"),
            chunk(
                "data: {\"choices\":[{\"delta\":{\"content\":\"lo\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}\n\n",
            ),
            chunk("data: [DONE]\n\n"),
        ];
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(input),
            "m".to_string(),
            empty_custom(),
        );
        let events = collect_events(stream).await;
        let types = event_types(&events);

        assert_eq!(types[0], "response.created");
        assert_eq!(types[1], "response.in_progress");
        assert!(types.contains(&"response.output_item.added".to_string()));
        assert!(types.contains(&"response.content_part.added".to_string()));
        assert!(types.contains(&"response.output_text.delta".to_string()));
        assert!(types.contains(&"response.output_text.done".to_string()));
        assert_eq!(*types.last().unwrap(), "response.completed");

        // 序号从 0 起严格递增（下游按序号归并）
        let seqs: Vec<i64> = events
            .iter()
            .map(|event| event["sequence_number"].as_i64().unwrap())
            .collect();
        assert_eq!(seqs, (0..seqs.len() as i64).collect::<Vec<_>>());

        // 文本增量正确
        let deltas: Vec<String> = events
            .iter()
            .filter(|event| event["type"] == "response.output_text.delta")
            .map(|event| event["delta"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(deltas, vec!["Hel", "lo"]);

        // 最终 completed 携带完整文本与用量
        let completed = events.last().unwrap();
        assert_eq!(completed["response"]["status"], "completed");
        assert_eq!(completed["response"]["output_text"], Value::Null);
        assert_eq!(
            completed["response"]["output"][0]["content"][0]["text"],
            "Hello"
        );
        assert_eq!(completed["response"]["usage"]["total_tokens"], 5);
    }

    #[tokio::test]
    async fn stream_does_not_emit_done_marker() {
        let input = vec![
            chunk("data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n"),
            chunk("data: [DONE]\n\n"),
        ];
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(input),
            "m".to_string(),
            empty_custom(),
        );
        let chunks: Vec<Result<Bytes, std::io::Error>> = stream.collect().await;
        let text: String = chunks
            .iter()
            .map(|chunk| String::from_utf8_lossy(chunk.as_ref().unwrap()).to_string())
            .collect();
        assert!(
            !text.contains("[DONE]"),
            "Responses 流不应补 [DONE]（与 chat completions 不同）"
        );
    }

    #[tokio::test]
    async fn stream_splits_reasoning_and_text_items() {
        let input = vec![
            chunk("data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"think\"}}]}\n\n"),
            chunk("data: {\"choices\":[{\"delta\":{\"content\":\"answer\"}}]}\n\n"),
            chunk("data: [DONE]\n\n"),
        ];
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(input),
            "m".to_string(),
            empty_custom(),
        );
        let events = collect_events(stream).await;
        let types = event_types(&events);
        assert!(types.contains(&"response.reasoning_summary_text.delta".to_string()));
        assert!(types.contains(&"response.output_text.delta".to_string()));

        let completed = events.last().unwrap();
        let output = completed["response"]["output"].as_array().unwrap();
        assert_eq!(output[0]["type"], "reasoning");
        assert_eq!(output[0]["summary"][0]["text"], "think");
        assert_eq!(output[1]["type"], "message");
        assert_eq!(output[1]["content"][0]["text"], "answer");
    }

    #[tokio::test]
    async fn stream_with_no_content_still_completes() {
        let input: Vec<Result<Bytes, std::io::Error>> = vec![];
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(input),
            "m".to_string(),
            empty_custom(),
        );
        let events = collect_events(stream).await;
        let types = event_types(&events);
        assert_eq!(types.first().unwrap(), "response.created");
        assert_eq!(types.last().unwrap(), "response.completed");
    }

    /// ★★ issue #129：开关开启 + 上游**断流** ⇒ `error` 事件，且**不补**
    /// `response.completed`（后者会把失败重新伪装成「正常结束」）。
    #[tokio::test]
    async fn broken_stream_with_failover_emits_error_instead_of_completed() {
        let signal = crate::failover::StreamFailure::new(true);
        signal.record(crate::pool::UpstreamEvent::Server, "上游连接中断");
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(vec![
                chunk("data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n"),
                Err(std::io::Error::other("connection reset")),
            ]),
            "m".to_string(),
            empty_custom(),
        )
        .with_failover(Some(signal), "一号");
        let events = collect_events(stream).await;
        let error = events
            .iter()
            .find(|event| event["type"] == "error")
            .expect("必须有 error 事件");
        assert!(
            error["message"].as_str().unwrap().contains("HTTP 502"),
            "{error}"
        );
        assert!(
            !events
                .iter()
                .any(|event| event["type"] == "response.completed"),
            "失败时不得补「正常结束」：{events:?}"
        );
    }

    /// 开关**关闭**时断流仍走原路径（补 `response.completed`，字节与改造前一致）。
    #[tokio::test]
    async fn broken_stream_without_failover_still_completes() {
        let signal = crate::failover::StreamFailure::new(false);
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(vec![
                chunk("data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n"),
                Err(std::io::Error::other("connection reset")),
            ]),
            "m".to_string(),
            empty_custom(),
        )
        .with_failover(Some(signal), "一号");
        let events = collect_events(stream).await;
        assert!(
            events
                .iter()
                .any(|event| event["type"] == "response.completed"),
            "关闭时必须保持改造前行为：{events:?}"
        );
        assert!(!events.iter().any(|event| event["type"] == "error"));
    }

    /// 上游中途报错帧 ⇒ **`error` 事件**（不能静默成「200 + 空回答」，issue #64）。
    ///
    /// 可证伪：去掉 `handle_payload` 里那段 `chunk.get("error")` ⇒ 本用例一条断言都拿不到。
    #[tokio::test]
    async fn stream_surfaces_upstream_error_frame_as_error_event() {
        let input = vec![
            chunk(
                "data: {\"error\":{\"message\":\"上游错误（HTTP 429）：rate limited\",\"type\":\"upstream_error\",\"code\":429}}\n\n",
            ),
            chunk("data: [DONE]\n\n"),
        ];
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(input),
            "m".to_string(),
            empty_custom(),
        );
        let events = collect_events(stream).await;
        let error = events
            .iter()
            .find(|event| event["type"] == "error")
            .expect("必须有 error 事件");
        assert!(
            error["message"].as_str().unwrap().contains("429"),
            "{error}"
        );
        // `code` 必须是字符串（OpenAI schema；Qoder 给的是数字 429）。
        assert_eq!(error["code"], "429");
    }

    #[tokio::test]
    async fn stream_handles_payload_split_across_chunks() {
        let input = vec![
            chunk("data: {\"choices\":[{\"delta\":{\"content\":\"a"),
            chunk("b\"}}]}\n\n"),
            chunk("data: [DONE]\n\n"),
        ];
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(input),
            "m".to_string(),
            empty_custom(),
        );
        let events = collect_events(stream).await;
        let completed = events.last().unwrap();
        assert_eq!(
            completed["response"]["output"][0]["content"][0]["text"], "ab",
            "跨 chunk 切分的 JSON 必须正确拼回"
        );
    }
    // ---------------------------------------------------------------------
    // ★ issue #142：命名空间（MCP）工具
    // ---------------------------------------------------------------------

    /// 出站：`type: "namespace"` 的工具**不许被静默丢弃**。
    ///
    /// 可证伪：把 `to_upstream_request` 里那句 `converted.extend(flatten_namespace_tools(…))`
    /// 删掉 ⇒ `tools` 只剩 1 条（普通 function），本用例红。这正是 #142 的原始症状：
    /// Codex 里 MCP 工具整组消失，请求 200、回答正常，**没有任何报错**。
    #[test]
    fn namespace_tools_are_flattened_instead_of_dropped() {
        let body = json!({
            "model": "m",
            "input": "hi",
            "tools": [
                {"type": "function", "name": "plain", "description": "", "parameters": {"type": "object"}},
                {"type": "namespace", "name": "mcp__search", "namespace": "mcp__search", "tools": [
                    {"type": "function", "name": "search", "description": "d", "parameters": {"type": "object"}},
                    {"type": "custom", "name": "apply", "description": "e"}
                ]}
            ]
        });
        let upstream = to_upstream_request(&body);
        let tools = upstream["tools"].as_array().expect("必须有工具");
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .collect();
        assert_eq!(tools.len(), 3, "1 个普通 + 2 个命名空间内工具: {names:?}");
        assert!(names.contains(&"plain"));
        assert!(
            names.contains(&"mcp__search__ns__search"),
            "命名空间内的 function 必须扁平化保留: {names:?}"
        );
        assert!(
            names.contains(&"mcp__search__ns__apply"),
            "命名空间内的 freeform 也要降级保留: {names:?}"
        );
        // freeform 降级后的形状：单 `input` 参数。
        let apply = tools
            .iter()
            .find(|tool| tool["function"]["name"] == "mcp__search__ns__apply")
            .unwrap();
        assert_eq!(
            apply["function"]["parameters"]["required"],
            json!(["input"])
        );
    }

    /// 入站历史项：带 `namespace` 的调用必须**拼回扁平名**，否则下一轮上游对不上工具清单。
    #[test]
    fn namespaced_history_items_are_remangled() {
        let body = json!({
            "model": "m",
            "input": [
                {"type": "function_call", "call_id": "c1", "name": "search",
                 "namespace": "mcp__search", "arguments": "{}"},
                {"type": "custom_tool_call", "call_id": "c2", "name": "apply",
                 "namespace": "mcp__search", "input": "x"}
            ]
        });
        let upstream = to_upstream_request(&body);
        let calls = upstream["messages"][0]["tool_calls"]
            .as_array()
            .expect("两条调用并进同一条 assistant 消息");
        assert_eq!(calls[0]["function"]["name"], "mcp__search__ns__search");
        assert_eq!(calls[1]["function"]["name"], "mcp__search__ns__apply");
    }

    /// 命名空间里声明的 custom 工具也要进 freeform 集合（否则出站按 `function_call` 发）。
    #[test]
    fn custom_tool_names_include_namespaced_freeform() {
        let body = json!({"tools": [
            {"type": "custom", "name": "top"},
            {"type": "namespace", "namespace": "ns", "tools": [
                {"type": "custom", "name": "inner"}
            ]}
        ]});
        let names = custom_tool_names(&body);
        assert!(names.contains("top"));
        assert!(names.contains("ns__ns__inner"), "{names:?}");
    }

    /// 出站事件：`added` / `done` / `response.completed` 三处都要还原 `name` + `namespace`。
    ///
    /// 可证伪：把 `restore_tool_identity` 的调用删掉 ⇒ 三处断言全红（客户端只会看到
    /// `mcp__search__ns__search`，认不出是哪个命名空间的工具）。
    #[tokio::test]
    async fn stream_restores_namespace_and_original_name() {
        let input = vec![
            chunk(
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"mcp__search__ns__search\",\"arguments\":\"{}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
            ),
            chunk("data: [DONE]\n\n"),
        ];
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(input),
            "m".to_string(),
            empty_custom(),
        );
        let events = collect_events(stream).await;

        let added = events
            .iter()
            .find(|event| event["type"] == "response.output_item.added")
            .expect("要有 output_item.added");
        assert_eq!(added["item"]["name"], "search");
        assert_eq!(added["item"]["namespace"], "mcp__search");

        let done = events
            .iter()
            .find(|event| event["type"] == "response.output_item.done")
            .expect("要有 output_item.done");
        assert_eq!(done["item"]["name"], "search");
        assert_eq!(done["item"]["namespace"], "mcp__search");

        let completed = events.last().expect("要有收尾事件");
        assert_eq!(completed["type"], "response.completed");
        assert_eq!(completed["response"]["output"][0]["name"], "search");
        assert_eq!(
            completed["response"]["output"][0]["namespace"], "mcp__search",
            "response.completed 的 output 必须与 added/done 同一形状"
        );
    }

    // ---------------------------------------------------------------------
    // freeform（custom）工具：Codex 的 `apply_patch` 走这条路
    // ---------------------------------------------------------------------

    /// 出站：`custom` 降级成单 `input` 参数的 function；内置工具（web_search）仍被丢弃。
    ///
    /// 可证伪：删掉 `Some("custom") => downgrade_custom_tool(tool)` ⇒ 工具整条消失，
    /// 模型永远调不到 apply_patch（「Codex 改不动文件」）。
    #[test]
    fn upstream_request_downgrades_custom_tools() {
        let body = json!({
            "model": "m",
            "input": "fix it",
            "tools": [
                {"type": "custom", "name": "apply_patch", "description": "apply a patch",
                 "format": {"type": "grammar", "syntax": "lark", "definition": "start: patch"}},
                {"type": "function", "name": "shell", "description": "run",
                 "parameters": {"type": "object", "properties": {"command": {"type": "string"}}}},
                {"type": "web_search"},
            ],
        });
        let upstream = to_upstream_request(&body);
        let tools = upstream["tools"].as_array().expect("必须有工具");
        assert_eq!(tools.len(), 2, "web_search 必须被跳过: {tools:?}");
        let patch = &tools[0];
        assert_eq!(patch["type"], "function");
        assert_eq!(patch["function"]["name"], "apply_patch");
        // freeform 提示 + 语法都要进 description（模型才知道把原文塞进 input）
        let description = patch["function"]["description"].as_str().unwrap();
        assert!(description.contains("freeform"), "{description}");
        assert!(description.contains("start: patch"), "{description}");
        // 单 `input` 字符串参数、必填
        assert_eq!(patch["function"]["parameters"]["required"][0], "input");
        assert_eq!(
            patch["function"]["parameters"]["properties"]["input"]["type"],
            "string"
        );
        // 普通 function 工具不受影响
        assert_eq!(tools[1]["function"]["name"], "shell");

        // custom 名字集合与降级同源
        let names = custom_tool_names(&body);
        assert!(names.contains("apply_patch"));
        assert!(!names.contains("shell"));
    }

    /// 入站历史：`custom_tool_call` / `custom_tool_call_output` 必须还原成 chat 形状，
    /// 否则 Codex 多轮对话会在第二次请求时丢掉"我刚调过 apply_patch"。
    #[test]
    fn upstream_request_translates_custom_tool_history() {
        let body = json!({
            "model": "m",
            "input": [
                {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "fix"}]},
                {"type": "custom_tool_call", "call_id": "call_1", "name": "apply_patch", "input": "*** Begin Patch"},
                {"type": "custom_tool_call_output", "call_id": "call_1", "output": "done"},
            ],
        });
        let upstream = to_upstream_request(&body);
        let messages = upstream["messages"].as_array().unwrap();
        let assistant = messages
            .iter()
            .find(|message| message["role"] == "assistant")
            .expect("必须还原成 assistant 调用");
        assert_eq!(assistant["tool_calls"][0]["id"], "call_1");
        assert_eq!(
            assistant["tool_calls"][0]["function"]["name"],
            "apply_patch"
        );
        let arguments = assistant["tool_calls"][0]["function"]["arguments"]
            .as_str()
            .unwrap();
        assert_eq!(unwrap_custom_input(arguments), "*** Begin Patch");
        let tool = messages
            .iter()
            .find(|message| message["role"] == "tool")
            .expect("必须有 tool 结果");
        assert_eq!(tool["tool_call_id"], "call_1");
        assert_eq!(tool["content"], "done");
    }

    /// 非流式出站：custom 调用还原成 `custom_tool_call`，`input` 是**拆好的原文**。
    #[test]
    fn response_object_restores_custom_tool_calls() {
        let sse = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"apply_patch\",\"arguments\":\"{\\\"input\\\":\\\"*** Begin Patch\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n";
        let accumulator = CompletionAccumulator::from_sse(sse);
        let custom: HashSet<String> = ["apply_patch".to_string()].into_iter().collect();
        let response = to_response_object(&accumulator, "m", &custom);
        let item = &response["output"][0];
        assert_eq!(item["type"], "custom_tool_call");
        assert_eq!(item["name"], "apply_patch");
        assert_eq!(item["input"], "*** Begin Patch", "{item}");

        // 未声明为 custom 的同名调用仍走 function_call（集合是唯一判据）
        let response = to_response_object(&accumulator, "m", &HashSet::new());
        assert_eq!(response["output"][0]["type"], "function_call");
    }

    /// 流式出站：custom 调用发 `custom_tool_call_input.done`，item 类型是 `custom_tool_call`。
    #[tokio::test]
    async fn stream_emits_custom_tool_call_events() {
        let input = vec![
            chunk(
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"apply_patch\",\"arguments\":\"{\\\"input\\\":\\\"*** Begin Patch\\\"}\"}}]}}]}\n\n",
            ),
            chunk("data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n"),
            chunk("data: [DONE]\n\n"),
        ];
        let custom = std::sync::Arc::new(
            ["apply_patch".to_string()]
                .into_iter()
                .collect::<HashSet<String>>(),
        );
        let stream =
            ResponsesSseStream::new(futures_util::stream::iter(input), "m".to_string(), custom);
        let events = collect_events(stream).await;
        let types = event_types(&events);
        assert!(
            types.contains(&"response.custom_tool_call_input.done".to_string()),
            "缺 custom 收尾事件（原文只在这里给）: {types:?}"
        );
        assert!(
            !types.contains(&"response.custom_tool_call_input.delta".to_string()),
            "custom 不得发 delta（上游是 JSON 片段，按规范会被拼进原文）: {types:?}"
        );
        assert!(
            !types.contains(&"response.function_call_arguments.delta".to_string()),
            "custom 调用不得发 function 增量: {types:?}"
        );
        let done = events
            .iter()
            .find(|event| event["type"] == "response.custom_tool_call_input.done")
            .unwrap();
        assert_eq!(done["input"], "*** Begin Patch");
        let completed = events.last().unwrap();
        let item = &completed["response"]["output"][0];
        assert_eq!(item["type"], "custom_tool_call");
        assert_eq!(item["input"], "*** Begin Patch");
    }

    /// `unwrap_custom_input`：字符串 / `{"input": …}` / 裸 JSON 三种形态都要能取回原文。
    #[test]
    fn unwrap_custom_input_handles_all_shapes() {
        assert_eq!(unwrap_custom_input("{\"input\":\"raw\"}"), "raw");
        assert_eq!(unwrap_custom_input("\"bare\""), "bare");
        assert_eq!(unwrap_custom_input("not json"), "not json");
        assert_eq!(unwrap_custom_input("{\"input\":{\"a\":1}}"), "{\"a\":1}");
    }

    /// 验证 Responses usage 能正确映射上游标准缓存命中及思考 token。
    #[test]
    fn build_responses_usage_maps_cache_hit_and_reasoning_details() {
        let raw = json!({
            "prompt_tokens": 1500,
            "completion_tokens": 200,
            "total_tokens": 1700,
            "prompt_tokens_details": {
                "cached_tokens": 1200
            },
            "completion_tokens_details": {
                "reasoning_tokens": 80
            }
        });
        let usage = build_responses_usage(Some(&raw), 1500, 200);
        assert_eq!(usage["input_tokens"], 1500);
        assert_eq!(usage["output_tokens"], 200);
        assert_eq!(usage["total_tokens"], 1700);
        assert_eq!(usage["input_tokens_details"]["cached_tokens"], 1200);
        assert_eq!(usage["output_tokens_details"]["reasoning_tokens"], 80);
    }

    /// P1-2：`cached_tokens` **永远是整数**——未知（`null` / 缺字段）兜底 0，
    /// 明确观测到的 0 也保持 0。「未知」三态由账本日志承担，不在 Responses usage 表达。
    #[test]
    fn build_responses_usage_always_emits_integer_cached_tokens() {
        let unknown = build_responses_usage(
            Some(&json!({
                "prompt_tokens": 200,
                "completion_tokens": 2,
                "total_tokens": 202,
                "prompt_tokens_details": {
                    "cached_tokens": null
                }
            })),
            200,
            2,
        );
        assert_eq!(
            unknown["input_tokens_details"]["cached_tokens"], 0,
            "未知缓存必须兜底成整数 0（Codex 严格 i64 解析不接受缺键）"
        );

        let measured_zero = build_responses_usage(
            Some(&json!({
                "prompt_tokens": 200,
                "completion_tokens": 2,
                "total_tokens": 202,
                "cache_read_input_tokens": 0
            })),
            200,
            2,
        );
        assert_eq!(
            measured_zero["input_tokens_details"]["cached_tokens"], 0,
            "an explicit observed zero must remain zero"
        );

        // 完全没有 usage 原始对象时也必须给 0，而不是缺键。
        let no_raw = build_responses_usage(None, 10, 3);
        assert_eq!(no_raw["input_tokens_details"]["cached_tokens"], 0);
    }

    /// P1-2：Codex 侧用**不可选** `cached_tokens: i64` 严格反序列化 usage：
    /// 未知缓存产出 0 时必须解析成功；上游明确报非 0 时原样透传。
    #[test]
    fn build_responses_usage_strict_codex_cached_tokens_integer() {
        #[derive(serde::Deserialize)]
        struct StrictInputDetails {
            cached_tokens: i64,
        }

        #[derive(serde::Deserialize)]
        struct StrictUsage {
            input_tokens: i64,
            input_tokens_details: StrictInputDetails,
            output_tokens: i64,
            total_tokens: i64,
        }

        // ① 上游未观测缓存（null）⇒ 网关兜底 0，严格结构体解析成功且值为 0。
        let unknown = build_responses_usage(
            Some(&json!({
                "prompt_tokens": 200,
                "completion_tokens": 2,
                "total_tokens": 202,
                "prompt_tokens_details": { "cached_tokens": null }
            })),
            200,
            2,
        );
        let parsed_unknown: StrictUsage =
            serde_json::from_value(unknown).expect("Codex 严格 i64 结构体必须能解析兜底 0");
        assert_eq!(parsed_unknown.input_tokens, 200);
        assert_eq!(parsed_unknown.output_tokens, 2);
        assert_eq!(parsed_unknown.total_tokens, 202);
        assert_eq!(parsed_unknown.input_tokens_details.cached_tokens, 0);

        // ② 上游明确报非 0 ⇒ 透传原值，不被兜底覆盖。
        let hit = build_responses_usage(
            Some(&json!({
                "prompt_tokens": 1500,
                "completion_tokens": 200,
                "total_tokens": 1700,
                "prompt_tokens_details": { "cached_tokens": 1200 }
            })),
            1500,
            200,
        );
        let parsed_hit: StrictUsage =
            serde_json::from_value(hit).expect("Codex 严格 i64 结构体必须能解析命中值");
        assert_eq!(parsed_hit.input_tokens, 1500);
        assert_eq!(parsed_hit.output_tokens, 200);
        assert_eq!(parsed_hit.total_tokens, 1700);
        assert_eq!(parsed_hit.input_tokens_details.cached_tokens, 1200);
    }

    #[test]
    fn build_responses_usage_falls_back_to_vendor_cache_and_thinking_fields() {
        let raw = json!({
            "prompt_tokens": 2000,
            "completion_tokens": 150,
            "total_tokens": 2150,
            "prompt_cache_hit_tokens": 1800,
            "completion_thinking_tokens": 60,
        });
        let usage = build_responses_usage(Some(&raw), 2000, 150);
        assert_eq!(usage["input_tokens_details"]["cached_tokens"], 1800);
        assert_eq!(usage["output_tokens_details"]["reasoning_tokens"], 60);
    }

    /// 验证流式终帧的 response.completed 事件能够正确携带缓存详情。
    #[tokio::test]
    async fn stream_emits_cache_details_in_terminal_response() {
        let input = vec![
            chunk("data: {\"id\":\"c1\",\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}\n\n"),
            chunk(
                "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":10,\"prompt_tokens_details\":{\"cached_tokens\":800},\"completion_tokens_details\":{\"reasoning_tokens\":5}}}\n\n",
            ),
        ];
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(input),
            "deepseek-v4.1-flash".to_string(),
            empty_custom(),
        );
        let events = collect_events(stream).await;
        let completed = events.last().expect("must have response.completed");
        assert_eq!(completed["type"], "response.completed");
        let usage = &completed["response"]["usage"];
        assert_eq!(usage["input_tokens"], 1000);
        assert_eq!(usage["output_tokens"], 10);
        assert_eq!(usage["input_tokens_details"]["cached_tokens"], 800);
        assert_eq!(usage["output_tokens_details"]["reasoning_tokens"], 5);
    }

    /// 回归（P1-2）：上游把未观测缓存写成 `null` 时，`response.completed.usage` 仍须满足
    /// Codex 的严格整数反序列化（`cached_tokens: i64` 不可选），否则整条已完成响应会被
    /// 客户端丢弃。网关在 Responses usage 里恒给整数 0 兜底。
    #[tokio::test]
    async fn stream_completed_usage_strict_codex_parses_zero_cached_tokens() {
        #[derive(serde::Deserialize)]
        struct StrictInputDetails {
            cached_tokens: i64,
            #[serde(default)]
            cache_write_tokens: i64,
        }

        #[derive(serde::Deserialize)]
        struct StrictOutputDetails {
            reasoning_tokens: i64,
        }

        #[derive(serde::Deserialize)]
        struct StrictUsage {
            input_tokens: i64,
            input_tokens_details: Option<StrictInputDetails>,
            output_tokens: i64,
            output_tokens_details: Option<StrictOutputDetails>,
            total_tokens: i64,
        }

        let input = vec![
            chunk("data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}\n\n"),
            chunk(
                "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":15,\"completion_tokens\":71,\"total_tokens\":86,\"prompt_tokens_details\":{\"cached_tokens\":null}}}\n\n",
            ),
        ];
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter(input),
            "deepseek-v4.1-flash".to_string(),
            empty_custom(),
        );
        let events = collect_events(stream).await;
        let completed = events.last().expect("must have response.completed");
        let usage = completed["response"]["usage"].clone();

        let parsed: StrictUsage =
            serde_json::from_value(usage).expect("Codex-compatible completed usage");
        assert_eq!(parsed.input_tokens, 15);
        assert_eq!(parsed.output_tokens, 71);
        assert_eq!(parsed.total_tokens, 86);
        let input_details = parsed.input_tokens_details.unwrap();
        assert_eq!(
            input_details.cached_tokens, 0,
            "未知缓存必须兜底成整数 0，满足 Codex 严格 i64 解析"
        );
        assert_eq!(input_details.cache_write_tokens, 0);
        let output_details = parsed.output_tokens_details.unwrap();
        assert_eq!(output_details.reasoning_tokens, 0);
    }
}
