//! v15 R3：上游账本 2API **转发编排纯函数层**（可单测，不直接发 HTTP）。
//!
//! 职责：按 `UpstreamAdapter` 的协议 / base / 鉴权头，把进来的 OpenAI chat 请求
//! 规划成上游请求（URL / 头 / body），并把上游响应（非流式 JSON / SSE 事件）归一化回
//! OpenAI chat completion 形状。真正的 reqwest 连接 / 流式透传由宿主服务层
//! （`dedicated_port.rs` Tauri / server 双份）调用本层完成。
//!
//! # 支持协议
//! - `openai`：请求/响应原样透传（模型字段兜底）。
//! - `anthropic`：OpenAI messages → Anthropic `messages`（system 提取、content 拼接、`max_tokens` 兜底）；
//!   响应 Anthropic `content_block` → OpenAI 消息；SSE `content_block_delta` → OpenAI delta。
//! - `gemini`：OpenAI messages → Gemini `contents` / `systemInstruction`；响应 candidate parts
//!   → OpenAI 消息；SSE chunk → OpenAI delta。
//! - `mixed`：无法判定协议，规划时返回错误，不伪造可用。

use serde_json::{json, Value};
use std::collections::HashMap;

use super::upstream_providers::UpstreamAdapter;

/// 上游协议。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayProtocol {
    OpenAi,
    Anthropic,
    Gemini,
    Mixed,
}

impl RelayProtocol {
    pub fn parse(value: &str) -> Self {
        match value {
            "anthropic" => Self::Anthropic,
            "gemini" => Self::Gemini,
            "openai" => Self::OpenAi,
            _ => Self::Mixed,
        }
    }
}

/// 一次转发规划结果：上游 URL、请求头、规范化后的请求体。
#[derive(Clone, Debug, PartialEq)]
pub struct RelayRequest {
    pub url: String,
    pub headers: HashMap<String, String>,
    pub body: Value,
}

/// 归一化后的 token 用量（无 usage 时为 None，绝不外推 0）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct RelayUsage {
    pub prompt: u64,
    pub completion: u64,
    pub cached: u64,
}

/// 归一化后的非流式响应：正文 / 思考 / 工具调用 / 结束原因 / 用量。
///
/// 字段口径与网关流式翻译器（`sources::stream_convert::OpenAiStreamTranslator`）对齐：
/// `reasoning` ↔ `reasoning_content`，`tool_calls` ↔ OpenAI `choices[].message.tool_calls`
/// （`index` / `id` / `type` / `function{name,arguments}`），`finish_reason` 使用同一套
/// Anthropic / Gemini → OpenAI 映射（[`anthropic_stop_reason`] / [`gemini_finish_reason`]）。
#[derive(Clone, Debug, PartialEq, Default)]
pub struct RelayCompletion {
    pub content: String,
    pub reasoning: Option<String>,
    pub tool_calls: Vec<Value>,
    pub finish_reason: Option<&'static str>,
    pub usage: Option<RelayUsage>,
}

impl RelayCompletion {
    /// 归一化为 OpenAI `choices[0].message` 对象（空 reasoning / tool_calls 不写键）。
    pub fn openai_message(&self) -> Value {
        let mut message = serde_json::Map::new();
        message.insert("role".to_string(), Value::String("assistant".to_string()));
        message.insert(
            "content".to_string(),
            Value::String(self.content.clone()),
        );
        if let Some(reasoning) = self.reasoning.as_deref().filter(|text| !text.is_empty()) {
            message.insert(
                "reasoning_content".to_string(),
                Value::String(reasoning.to_string()),
            );
        }
        if !self.tool_calls.is_empty() {
            message.insert(
                "tool_calls".to_string(),
                Value::Array(self.tool_calls.clone()),
            );
        }
        Value::Object(message)
    }

    /// OpenAI `finish_reason`：观测到就用映射值，缺省回退 `stop`。
    pub fn finish_reason_or_stop(&self) -> &'static str {
        self.finish_reason.unwrap_or("stop")
    }
}

/// 错误分类：HTTP 状态码 + 机器可读 code（`auth` / `rate_limit` / `model_not_found` / `upstream_error`）。
pub fn classify_error(status: u16) -> (u16, &'static str) {
    match status {
        401 | 403 => (401, "auth"),
        429 => (429, "rate_limit"),
        404 => (404, "model_not_found"),
        _ => (502, "upstream_error"),
    }
}

/// SSE 事件行首：`event:` / `data:` / 注释 `:`。
fn sse_first_byte(byte: u8) -> bool {
    matches!(byte, b'e' | b'd' | b':')
}

/// 判定上游 **2xx** 是否根本不是模型 API 的应答（网页登录页 / Cloudflare 挑战页 / 空体 /
/// 非 JSON 非 SSE）。
///
/// 对齐 magpie `internal/provider/notapi.go`：这类应答若按成功透传，Agent 会拿到一个
/// 空答案并误判「模型已回答」（magpie #1012：Codex 收到 relay 的 text/html 页面，
/// 报 `stream closed before response.completed`）。这里返回原因文案；调用层按 502 失败处理。
///
/// - 非 2xx 与 204 不在这里判（host 层已按状态码分类）；
/// - 压缩体首字节看不出形状，放行交给读取层；
/// - `head` 取应答前若干字节即可（magpie 也只看开头）。
pub fn non_api_reply_reason(
    status: u16,
    content_type: Option<&str>,
    head: &[u8],
) -> Option<&'static str> {
    if !(200..300).contains(&status) || status == 204 {
        return None;
    }
    let ct = content_type.unwrap_or("").to_ascii_lowercase();
    if ct.starts_with("text/html") {
        return Some("上游返回了网页登录页/挑战页，不是模型 API 应答");
    }
    let trimmed: Vec<u8> = head.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect();
    if trimmed.is_empty() {
        return Some("上游 2xx 应答为空体，不是模型 API 应答");
    }
    let first = trimmed[0];
    if ct.contains("json") && first != b'{' && first != b'[' && !sse_first_byte(first) {
        return Some("上游应答不是 JSON，不是模型 API 应答");
    }
    // 没有 content-type 或类型宽松时，按 HTML 起始标签兜底识别网页。
    let text = String::from_utf8_lossy(&trimmed).to_ascii_lowercase();
    let html_start = text.starts_with("<!doctype")
        || text.starts_with("<html")
        || text.starts_with("<head")
        || text.starts_with("<body");
    if html_start {
        return Some("上游返回了网页，不是模型 API 应答");
    }
    None
}

fn normalize_base(base: &str) -> String {
    base.trim_end_matches('/').to_string()
}

fn join_url(base: &str, suffix: &str) -> String {
    let base = normalize_base(base);
    if base.ends_with("/v1") {
        format!("{base}{suffix}")
    } else {
        format!("{base}/v1{suffix}")
    }
}

/// 从一条 OpenAI 消息里抽出纯文本（content 为字符串，或内容块数组拼接）。
fn message_text(message: &Value) -> String {
    match message.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| {
                part.get("text")
                    .and_then(|v| v.as_str())
                    .or_else(|| part.as_str())
            })
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

fn auth_headers(adapter: &UpstreamAdapter, token: &str) -> HashMap<String, String> {
    let mut headers = HashMap::new();
    let value = match adapter.auth_scheme.as_deref() {
        Some(scheme) => format!("{scheme} {token}"),
        None => token.to_string(),
    };
    headers.insert(adapter.auth_header.clone(), value);
    headers.insert("Content-Type".into(), "application/json".into());
    headers
}

/// 把进来的 OpenAI chat 请求规划为上游请求。
///
/// `stream` 影响 Accept 头、Anthropic body 的 `stream: true`、Gemini 动作名与 SSE 参数；
/// body 形状（含 tools / tool 结果 / 图片 / 生成参数）按协议转换。
pub fn plan_request(
    adapter: &UpstreamAdapter,
    model: &str,
    incoming: &Value,
    stream: bool,
) -> Result<RelayRequest, String> {
    let base = adapter.base_url.as_deref().ok_or_else(|| "上游 base 未配置".to_string())?;
    if model.trim().is_empty() {
        return Err("请求体缺少 model 字段".to_string());
    }
    let mut headers = auth_headers(adapter, ""); // token 由服务层填进鉴权头值
    if stream {
        headers.insert("Accept".into(), "text/event-stream".into());
    }

    let protocol = RelayProtocol::parse(adapter.protocol.as_str());
    let body = match protocol {
        RelayProtocol::OpenAi => {
            let mut body = incoming.clone();
            if let Some(obj) = body.as_object_mut() {
                obj.insert("model".into(), json!(model));
            }
            body
        }
        RelayProtocol::Anthropic => anthropic_body(incoming, model, stream),
        RelayProtocol::Gemini => gemini_body(incoming, model, stream),
        RelayProtocol::Mixed => return Err(format!("协议「{}」无法判定，未接线", adapter.protocol)),
    };

    let url = match protocol {
        RelayProtocol::OpenAi => join_url(base, "/chat/completions"),
        RelayProtocol::Anthropic => {
            // base 可能已带 `/v1`（如供应商填 `https://api.anthropic.com/v1`）⇒ 不重复补。
            let root = normalize_base(base);
            let root = if root.ends_with("/v1") {
                root
            } else {
                format!("{root}/v1")
            };
            format!("{root}/messages")
        }
        RelayProtocol::Gemini => {
            let action = if stream { "streamGenerateContent" } else { "generateContent" };
            // Gemini 的版本段是 `/v1beta`（或调用方显式给 `/v1`）；没给版本段时补 `/v1beta`。
            let root = normalize_base(base);
            let root = if root.ends_with("/v1") || root.ends_with("/v1beta") {
                root
            } else {
                format!("{root}/v1beta")
            };
            let query = if stream { "?alt=sse" } else { "" };
            format!("{root}/models/{model}:{action}{query}")
        }
        RelayProtocol::Mixed => unreachable!("body 规划已对 Mixed 返回错误"),
    };

    Ok(RelayRequest { url, headers, body })
}

fn text_block(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

fn split_data_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    if !meta.contains(";base64") {
        return None;
    }
    let mime = meta.split(';').next().unwrap_or("").trim();
    if mime.is_empty() {
        return None;
    }
    Some((mime.to_string(), data.to_string()))
}

/// 把一条 OpenAI 消息的 content 转成 Anthropic content blocks（文本 + 图片）。
fn anthropic_content_blocks(message: &Value) -> Vec<Value> {
    match message.get("content") {
        Some(Value::String(text)) => {
            if text.is_empty() {
                Vec::new()
            } else {
                vec![text_block(text)]
            }
        }
        Some(Value::Array(parts)) => {
            let mut blocks = Vec::new();
            for part in parts {
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    if !text.is_empty() {
                        blocks.push(text_block(text));
                    }
                    continue;
                }
                if let Some(text) = part.as_str() {
                    if !text.is_empty() {
                        blocks.push(text_block(text));
                    }
                    continue;
                }
                let kind = part.get("type").and_then(Value::as_str).unwrap_or("");
                if kind == "image_url" || kind == "input_image" {
                    let url = part
                        .get("image_url")
                        .and_then(|value| {
                            value
                                .as_str()
                                .or_else(|| value.get("url").and_then(Value::as_str))
                        })
                        .or_else(|| part.get("url").and_then(Value::as_str));
                    if let Some(url) = url {
                        if let Some((mime, data)) = split_data_url(url) {
                            blocks.push(json!({
                                "type": "image",
                                "source": { "type": "base64", "media_type": mime, "data": data }
                            }));
                        } else {
                            blocks.push(json!({
                                "type": "image",
                                "source": { "type": "url", "url": url }
                            }));
                        }
                    }
                }
            }
            blocks
        }
        _ => Vec::new(),
    }
}

/// OpenAI `message.tool_calls[]` → Anthropic `tool_use` blocks。
fn anthropic_tool_use_blocks(message: &Value) -> Vec<Value> {
    let Some(calls) = message.get("tool_calls").and_then(Value::as_array) else {
        return Vec::new();
    };
    calls
        .iter()
        .enumerate()
        .filter_map(|(index, call)| {
            let function = call.get("function").unwrap_or(call);
            let name = function.get("name").and_then(Value::as_str)?;
            if name.is_empty() {
                return None;
            }
            let id = call
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("call_{index}"));
            let input = function
                .get("arguments")
                .and_then(Value::as_str)
                .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}));
            Some(json!({ "type": "tool_use", "id": id, "name": name, "input": input }))
        })
        .collect()
}

fn blocks_to_anthropic_content(blocks: Vec<Value>) -> Value {
    if blocks.len() == 1 && blocks[0].get("type").and_then(Value::as_str) == Some("text") {
        return blocks[0].get("text").cloned().unwrap_or_else(|| json!(""));
    }
    Value::Array(blocks)
}

fn content_value_to_blocks(content: Option<&Value>) -> Vec<Value> {
    match content {
        Some(Value::String(text)) => vec![text_block(text)],
        Some(Value::Array(blocks)) => blocks.clone(),
        _ => Vec::new(),
    }
}

/// 追加一条 Anthropic 消息；连续同角色合并成一个 content 数组（Anthropic 要求交替角色，
/// 且多个 `tool_result` 必须放在同一 user 消息里）。
fn push_anthropic_message(messages: &mut Vec<Value>, role: &str, mut blocks: Vec<Value>) {
    if blocks.is_empty() {
        blocks.push(text_block(""));
    }
    if let Some(last) = messages.last_mut() {
        if last.get("role").and_then(Value::as_str) == Some(role) {
            let mut previous = content_value_to_blocks(last.get("content"));
            previous.extend(blocks);
            last["content"] = Value::Array(previous);
            return;
        }
    }
    let content = blocks_to_anthropic_content(blocks);
    messages.push(json!({ "role": role, "content": content }));
}

fn anthropic_tools(incoming: &Value) -> Option<Vec<Value>> {
    let tools = incoming.get("tools")?.as_array()?;
    let mapped: Vec<Value> = tools
        .iter()
        .filter_map(|tool| {
            let function = tool.get("function").unwrap_or(tool);
            let name = function.get("name").and_then(Value::as_str)?;
            if name.is_empty() {
                return None;
            }
            let schema = function
                .get("parameters")
                .or_else(|| function.get("input_schema"))
                .cloned()
                .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
            let mut out = json!({ "name": name, "input_schema": schema });
            if let Some(description) = function
                .get("description")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
            {
                out["description"] = json!(description);
            }
            Some(out)
        })
        .collect();
    (!mapped.is_empty()).then_some(mapped)
}

fn anthropic_tool_choice(choice: &Value) -> Option<Value> {
    match choice {
        Value::String(text) => match text.as_str() {
            "auto" => Some(json!({ "type": "auto" })),
            "none" => Some(json!({ "type": "none" })),
            "required" | "any" => Some(json!({ "type": "any" })),
            _ => None,
        },
        Value::Object(_) => {
            let name = choice
                .get("function")
                .and_then(|function| function.get("name"))
                .or_else(|| choice.get("name"))
                .and_then(Value::as_str)?;
            Some(json!({ "type": "tool", "name": name }))
        }
        _ => None,
    }
}

/// OpenAI messages → Anthropic `messages`（system 单列；支持文本 / 图片 / tools / tool 结果）。
fn anthropic_body(incoming: &Value, model: &str, stream: bool) -> Value {
    let mut system_parts: Vec<String> = Vec::new();
    let mut messages: Vec<Value> = Vec::new();
    if let Some(list) = incoming.get("messages").and_then(Value::as_array) {
        for message in list {
            let role = message.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            if role == "system" {
                let text = message_text(message);
                if !text.is_empty() {
                    system_parts.push(text);
                }
                continue;
            }
            match role {
                "assistant" => {
                    let mut blocks = anthropic_content_blocks(message);
                    blocks.extend(anthropic_tool_use_blocks(message));
                    // OpenAI 的 reasoning_content 没有 Anthropic thinking signature，不能原样回传。
                    push_anthropic_message(&mut messages, "assistant", blocks);
                }
                "tool" => {
                    let tool_use_id = message
                        .get("tool_call_id")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let text = message_text(message);
                    let block = json!({
                        "type": "tool_result",
                        "tool_use_id": tool_use_id,
                        "content": text,
                    });
                    push_anthropic_message(&mut messages, "user", vec![block]);
                }
                _ => {
                    let blocks = anthropic_content_blocks(message);
                    push_anthropic_message(&mut messages, "user", blocks);
                }
            }
        }
    }
    let max_tokens = incoming
        .get("max_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(4096);
    let mut body = json!({
        "model": model,
        "max_tokens": max_tokens,
        "messages": messages,
    });
    if stream {
        body["stream"] = json!(true);
    }
    if !system_parts.is_empty() {
        body["system"] = json!(system_parts.join("\n\n"));
    }
    for key in ["temperature", "top_p"] {
        if let Some(value) = incoming.get(key).filter(|value| value.is_number()) {
            body[key] = value.clone();
        }
    }
    match incoming.get("stop") {
        Some(Value::String(stop)) => {
            body["stop_sequences"] = json!([stop]);
        }
        Some(Value::Array(stops)) => {
            body["stop_sequences"] = Value::Array(stops.clone());
        }
        _ => {}
    }
    if let Some(tools) = anthropic_tools(incoming) {
        body["tools"] = json!(tools);
    }
    if let Some(choice) = incoming.get("tool_choice").and_then(anthropic_tool_choice) {
        body["tool_choice"] = choice;
    }
    body
}

fn gemini_image_part(part: &Value) -> Option<Value> {
    let kind = part.get("type").and_then(Value::as_str).unwrap_or("");
    if kind != "image_url" && kind != "input_image" {
        return None;
    }
    let url = part
        .get("image_url")
        .and_then(|value| {
            value
                .as_str()
                .or_else(|| value.get("url").and_then(Value::as_str))
        })
        .or_else(|| part.get("url").and_then(Value::as_str))?;
    if let Some((mime, data)) = split_data_url(url) {
        return Some(json!({ "inlineData": { "mimeType": mime, "data": data } }));
    }
    let mime = part
        .get("mime_type")
        .and_then(Value::as_str)
        .unwrap_or("image/jpeg");
    Some(json!({ "fileData": { "mimeType": mime, "fileUri": url } }))
}

fn gemini_content_parts(message: &Value) -> Vec<Value> {
    match message.get("content") {
        Some(Value::String(text)) => vec![json!({ "text": text })],
        Some(Value::Array(parts)) => {
            let mut out = Vec::new();
            for part in parts {
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    out.push(json!({ "text": text }));
                    continue;
                }
                if let Some(text) = part.as_str() {
                    out.push(json!({ "text": text }));
                    continue;
                }
                if let Some(image) = gemini_image_part(part) {
                    out.push(image);
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// OpenAI `message.tool_calls[]` → Gemini `functionCall` parts。
fn gemini_function_call_parts(message: &Value) -> Vec<Value> {
    let Some(calls) = message.get("tool_calls").and_then(Value::as_array) else {
        return Vec::new();
    };
    calls
        .iter()
        .filter_map(|call| {
            let function = call.get("function").unwrap_or(call);
            let name = function.get("name").and_then(Value::as_str)?;
            if name.is_empty() {
                return None;
            }
            let args = function
                .get("arguments")
                .and_then(Value::as_str)
                .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}));
            Some(json!({ "functionCall": { "name": name, "args": args } }))
        })
        .collect()
}

fn push_gemini_content(contents: &mut Vec<Value>, role: &str, mut parts: Vec<Value>) {
    if parts.is_empty() {
        parts.push(json!({ "text": "" }));
    }
    if let Some(last) = contents.last_mut() {
        if last.get("role").and_then(Value::as_str) == Some(role) {
            if let Some(existing) = last.get_mut("parts").and_then(Value::as_array_mut) {
                existing.extend(parts);
                return;
            }
        }
    }
    contents.push(json!({ "role": role, "parts": parts }));
}

fn gemini_tools(incoming: &Value) -> Option<Vec<Value>> {
    let tools = incoming.get("tools")?.as_array()?;
    let declarations: Vec<Value> = tools
        .iter()
        .filter_map(|tool| {
            let function = tool.get("function").unwrap_or(tool);
            let name = function.get("name").and_then(Value::as_str)?;
            if name.is_empty() {
                return None;
            }
            let mut declaration = json!({ "name": name });
            if let Some(description) = function
                .get("description")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
            {
                declaration["description"] = json!(description);
            }
            if let Some(parameters) = function.get("parameters") {
                declaration["parameters"] = parameters.clone();
            }
            Some(declaration)
        })
        .collect();
    (!declarations.is_empty()).then_some(vec![json!({ "functionDeclarations": declarations })])
}

fn gemini_tool_config(choice: &Value) -> Option<Value> {
    let config = match choice {
        Value::String(text) => match text.as_str() {
            "auto" => json!({ "mode": "AUTO" }),
            "none" => json!({ "mode": "NONE" }),
            "required" | "any" => json!({ "mode": "ANY" }),
            _ => return None,
        },
        Value::Object(_) => {
            let name = choice
                .get("function")
                .and_then(|function| function.get("name"))
                .or_else(|| choice.get("name"))
                .and_then(Value::as_str)?;
            json!({ "mode": "ANY", "allowedFunctionNames": [name] })
        }
        _ => return None,
    };
    Some(json!({ "functionCallingConfig": config }))
}

/// OpenAI messages → Gemini `contents` / `systemInstruction`（支持文本 / 图片 / tools / tool 结果）。
fn gemini_body(incoming: &Value, model: &str, _stream: bool) -> Value {
    let mut system_parts: Vec<String> = Vec::new();
    let mut contents: Vec<Value> = Vec::new();
    let mut tool_names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Some(list) = incoming.get("messages").and_then(Value::as_array) {
        for message in list {
            if message.get("role").and_then(Value::as_str) != Some("assistant") {
                continue;
            }
            for (index, call) in message
                .get("tool_calls")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .enumerate()
            {
                let name = call
                    .get("function")
                    .and_then(|function| function.get("name"))
                    .and_then(Value::as_str);
                if let Some(name) = name {
                    let id = call
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("call_{index}"));
                    tool_names.insert(id, name.to_string());
                }
            }
        }
        for message in list {
            let role = message.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            if role == "system" {
                let text = message_text(message);
                if !text.is_empty() {
                    system_parts.push(text);
                }
                continue;
            }
            match role {
                "assistant" => {
                    let mut parts = gemini_content_parts(message);
                    parts.extend(gemini_function_call_parts(message));
                    push_gemini_content(&mut contents, "model", parts);
                }
                "tool" => {
                    let tool_call_id = message
                        .get("tool_call_id")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let name = tool_names
                        .get(tool_call_id)
                        .cloned()
                        .unwrap_or_else(|| tool_call_id.to_string());
                    let text = message_text(message);
                    let response = serde_json::from_str::<Value>(&text)
                        .ok()
                        .filter(Value::is_object)
                        .unwrap_or_else(|| json!({ "result": text }));
                    push_gemini_content(
                        &mut contents,
                        "user",
                        vec![json!({
                            "functionResponse": { "name": name, "response": response }
                        })],
                    );
                }
                _ => {
                    let parts = gemini_content_parts(message);
                    push_gemini_content(&mut contents, "user", parts);
                }
            }
        }
    }
    let mut body = json!({ "model": model, "contents": contents });
    if !system_parts.is_empty() {
        body["systemInstruction"] = json!({ "parts": [{ "text": system_parts.join("\n\n") }] });
    }
    if let Some(tools) = gemini_tools(incoming) {
        body["tools"] = json!(tools);
    }
    if let Some(config) = incoming.get("tool_choice").and_then(gemini_tool_config) {
        body["toolConfig"] = config;
    }
    let mut generation = serde_json::Map::new();
    if let Some(value) = incoming.get("temperature").filter(|value| value.is_number()) {
        generation.insert("temperature".into(), value.clone());
    }
    if let Some(value) = incoming.get("top_p").filter(|value| value.is_number()) {
        generation.insert("topP".into(), value.clone());
    }
    if let Some(value) = incoming
        .get("max_tokens")
        .or_else(|| incoming.get("max_completion_tokens"))
        .filter(|value| value.is_u64())
    {
        generation.insert("maxOutputTokens".into(), value.clone());
    }
    match incoming.get("stop") {
        Some(Value::String(stop)) => {
            generation.insert("stopSequences".into(), json!([stop]));
        }
        Some(Value::Array(stops)) => {
            generation.insert("stopSequences".into(), Value::Array(stops.clone()));
        }
        _ => {}
    }
    if !generation.is_empty() {
        body["generationConfig"] = Value::Object(generation);
    }
    body
}

fn usage_from(
    prompt: Option<u64>,
    completion: Option<u64>,
    cached: Option<u64>,
) -> Option<RelayUsage> {
    let prompt = prompt.unwrap_or(0);
    let completion = completion.unwrap_or(0);
    if prompt == 0 && completion == 0 {
        return None;
    }
    Some(RelayUsage {
        prompt,
        completion,
        cached: cached.unwrap_or(0),
    })
}

/// Anthropic `stop_reason` → OpenAI `finish_reason`（与流式翻译器共用同一映射）。
pub fn anthropic_stop_reason(stop_reason: &str) -> &'static str {
    match stop_reason {
        "tool_use" => "tool_calls",
        "max_tokens" => "length",
        "refusal" => "content_filter",
        _ => "stop",
    }
}

/// Gemini `finishReason` → OpenAI `finish_reason`（与流式翻译器共用同一映射）。
pub fn gemini_finish_reason(reason: &str) -> &'static str {
    match reason {
        "MAX_TOKENS" => "length",
        "SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII" => "content_filter",
        _ => "stop",
    }
}

fn openai_finish_reason(raw: &str) -> &'static str {
    match raw {
        "length" | "max_tokens" => "length",
        "tool_calls" | "function_call" => "tool_calls",
        "content_filter" => "content_filter",
        _ => "stop",
    }
}

fn anthropic_tool_call(index: u32, id: Option<&str>, name: &str, arguments: String) -> Value {
    json!({
        "index": index,
        "id": id.map(str::to_string).unwrap_or_else(|| format!("call_{index}")),
        "type": "function",
        "function": { "name": name, "arguments": arguments },
    })
}

/// 归一化非流式上游响应为 OpenAI 消息字段（正文 / 思考 / 工具调用 / 结束原因）+ 用量。
pub fn normalize_non_stream(protocol: RelayProtocol, value: &Value) -> RelayCompletion {
    match protocol {
        RelayProtocol::OpenAi => {
            let choice = value
                .get("choices")
                .and_then(|c| c.as_array())
                .and_then(|arr| arr.first());
            let message = choice.and_then(|c| c.get("message"));
            let content = message
                .and_then(|m| m.get("content"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let reasoning = message
                .and_then(|m| {
                    m.get("reasoning_content")
                        .or_else(|| m.get("reasoning"))
                        .and_then(Value::as_str)
                })
                .filter(|text| !text.is_empty())
                .map(str::to_string);
            let tool_calls = message
                .and_then(|m| m.get("tool_calls"))
                .and_then(Value::as_array)
                .map(|calls| {
                    calls
                        .iter()
                        .enumerate()
                        .map(|(idx, call)| {
                            let id = call.get("id").and_then(Value::as_str);
                            let name = call
                                .get("function")
                                .and_then(|f| f.get("name"))
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            let arguments = call
                                .get("function")
                                .and_then(|f| f.get("arguments"))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            anthropic_tool_call(
                                call.get("index")
                                    .and_then(Value::as_u64)
                                    .and_then(|v| u32::try_from(v).ok())
                                    .unwrap_or(idx as u32),
                                id,
                                name,
                                arguments,
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let finish_reason = choice
                .and_then(|c| c.get("finish_reason"))
                .and_then(Value::as_str)
                .map(openai_finish_reason);
            let usage = value.get("usage");
            let usage = usage_from(
                usage.and_then(|u| {
                    u.get("prompt_tokens")
                        .or_else(|| u.get("input_tokens"))
                        .and_then(|v| v.as_u64())
                }),
                usage.and_then(|u| {
                    u.get("completion_tokens")
                        .or_else(|| u.get("output_tokens"))
                        .and_then(|v| v.as_u64())
                }),
                usage.and_then(|u| {
                    u.get("prompt_tokens_details")
                        .and_then(|d| d.get("cached_tokens"))
                        .or_else(|| {
                            u.get("input_tokens_details")
                                .and_then(|d| d.get("cached_tokens"))
                        })
                        .and_then(|v| v.as_u64())
                }),
            );
            RelayCompletion {
                content,
                reasoning,
                tool_calls,
                finish_reason,
                usage,
            }
        }
        RelayProtocol::Anthropic => {
            let mut content = String::new();
            let mut reasoning = String::new();
            let mut tool_calls: Vec<Value> = Vec::new();
            if let Some(blocks) = value.get("content").and_then(Value::as_array) {
                for block in blocks {
                    match block.get("type").and_then(Value::as_str) {
                        Some("thinking") => {
                            if let Some(text) = block.get("thinking").and_then(Value::as_str) {
                                reasoning.push_str(text);
                            }
                        }
                        Some("tool_use") => {
                            let ordinal = tool_calls.len() as u32;
                            let id = block.get("id").and_then(Value::as_str);
                            let name = block
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            let input = block.get("input").cloned().unwrap_or_else(|| json!({}));
                            let arguments = serde_json::to_string(&input)
                                .unwrap_or_else(|_| "{}".to_string());
                            tool_calls.push(anthropic_tool_call(
                                ordinal, id, name, arguments,
                            ));
                        }
                        _ => {
                            if let Some(text) = block.get("text").and_then(Value::as_str) {
                                content.push_str(text);
                            }
                        }
                    }
                }
            }
            let usage = value.get("usage");
            let usage = usage_from(
                usage.and_then(|u| u.get("input_tokens").and_then(|v| v.as_u64())),
                usage.and_then(|u| u.get("output_tokens").and_then(|v| v.as_u64())),
                usage.and_then(|u| u.get("cache_read_input_tokens").and_then(|v| v.as_u64())),
            );
            let finish_reason = value
                .get("stop_reason")
                .and_then(Value::as_str)
                .map(anthropic_stop_reason);
            RelayCompletion {
                content,
                reasoning: (!reasoning.is_empty()).then_some(reasoning),
                tool_calls,
                finish_reason,
                usage,
            }
        }
        RelayProtocol::Gemini => {
            let candidate = value
                .get("candidates")
                .and_then(|c| c.as_array())
                .and_then(|arr| arr.first());
            let mut content = String::new();
            let mut reasoning = String::new();
            let mut tool_calls: Vec<Value> = Vec::new();
            if let Some(parts) = candidate
                .and_then(|c| c.get("content"))
                .and_then(|c| c.get("parts"))
                .and_then(Value::as_array)
            {
                for part in parts {
                    if let Some(call) = part.get("functionCall") {
                        let ordinal = tool_calls.len() as u32;
                        let name = call
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let args = call.get("args").cloned().unwrap_or_else(|| json!({}));
                        let arguments = serde_json::to_string(&args)
                            .unwrap_or_else(|_| "{}".to_string());
                        tool_calls.push(anthropic_tool_call(ordinal, None, name, arguments));
                        continue;
                    }
                    let Some(text) = part.get("text").and_then(Value::as_str) else {
                        continue;
                    };
                    if text.is_empty() {
                        continue;
                    }
                    if part
                        .get("thought")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        reasoning.push_str(text);
                    } else {
                        content.push_str(text);
                    }
                }
            }
            let finish_reason = candidate
                .and_then(|c| c.get("finishReason"))
                .and_then(Value::as_str)
                .map(gemini_finish_reason);
            let usage = value.get("usageMetadata");
            let usage = usage_from(
                usage.and_then(|u| u.get("promptTokenCount").and_then(|v| v.as_u64())),
                usage.and_then(|u| u.get("candidatesTokenCount").and_then(|v| v.as_u64())),
                usage.and_then(|u| u.get("cachedContentTokenCount").and_then(|v| v.as_u64())),
            );
            RelayCompletion {
                content,
                reasoning: (!reasoning.is_empty()).then_some(reasoning),
                tool_calls,
                finish_reason,
                usage,
            }
        }
        RelayProtocol::Mixed => RelayCompletion::default(),
    }
}
/// OpenAI SSE 事件（`data: {...}`）里的增量文本。
pub fn openai_delta_text(data: &Value) -> Option<String> {
    data.get("choices")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("delta"))
        .and_then(|d| d.get("content"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

/// Anthropic SSE 事件增量文本：`content_block_delta` → `delta.text`。
/// `event_type` 为上游 SSE 的 `event:` 字段；返回 None 表示该事件无可转发文本。
pub fn anthropic_delta_text(event_type: &str, data: &Value) -> Option<String> {
    if event_type != "content_block_delta" {
        return None;
    }
    data.get("delta")
        .and_then(|d| d.get("text"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

/// Gemini SSE chunk 增量文本：`candidates[0].content.parts[].text`。
pub fn gemini_delta_text(data: &Value) -> Option<String> {
    data.get("candidates")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.as_array())
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(|v| v.as_str()))
                .collect::<Vec<_>>()
                .join("")
        })
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn adapter(protocol: &str, base: &str) -> UpstreamAdapter {
        UpstreamAdapter {
            protocol: protocol.to_string(),
            base_url: Some(base.to_string()),
            auth_header: "Authorization".to_string(),
            auth_scheme: Some("Bearer".to_string()),
            models: Vec::new(),
        }
    }

    #[test]
    fn openai_passthrough_keeps_body_and_url() {
        let req = plan_request(
            &adapter("openai", "https://api.example.com/v1"),
            "m1",
            &json!({ "model": "old", "messages": [{ "role": "user", "content": "hi" }] }),
            false,
        )
        .expect("plan");
        assert_eq!(req.url, "https://api.example.com/v1/chat/completions");
        assert_eq!(req.body["model"], json!("m1"));
        assert_eq!(req.body["messages"][0]["content"], json!("hi"));
    }

    #[test]
    fn anthropic_body_extracts_system_and_messages() {
        let req = plan_request(
            &adapter("anthropic", "https://api.z.ai/api/anthropic"),
            "glm-4.6",
            &json!({
                "messages": [
                    { "role": "system", "content": "be brief" },
                    { "role": "user", "content": "hello" }
                ]
            }),
            false,
        )
        .expect("plan");
        assert_eq!(req.url, "https://api.z.ai/api/anthropic/v1/messages");
        assert_eq!(req.body["system"], json!("be brief"));
        assert_eq!(req.body["messages"][0]["role"], json!("user"));
        assert_eq!(req.body["messages"][0]["content"], json!("hello"));
        assert_eq!(req.body["max_tokens"], json!(4096));
    }

    #[test]
    fn gemini_body_builds_contents_and_system_instruction() {
        let req = plan_request(
            &adapter("gemini", "https://generativelanguage.googleapis.com/v1beta"),
            "gemini-2.5-pro",
            &json!({
                "messages": [
                    { "role": "system", "content": "answer in code" },
                    { "role": "user", "content": "write a fn" }
                ]
            }),
            true,
        )
        .expect("plan");
        assert_eq!(
            req.url,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse"
        );
        assert_eq!(req.body["contents"][0]["role"], json!("user"));
        assert_eq!(req.body["systemInstruction"]["parts"][0]["text"], json!("answer in code"));
    }

    #[test]
    fn anthropic_stream_flag_tools_tool_results_and_images() {
        let req = plan_request(
            &adapter("anthropic", "https://api.anthropic.com"),
            "claude-x",
            &json!({
                "stream": true,
                "max_tokens": 123,
                "temperature": 0.2,
                "stop": "END",
                "tools": [{
                    "type": "function",
                    "function": {
                        "name": "lookup",
                        "description": "查表",
                        "parameters": { "type": "object", "properties": { "q": { "type": "string" } } }
                    }
                }],
                "tool_choice": { "type": "function", "function": { "name": "lookup" } },
                "messages": [
                    { "role": "user", "content": [
                        { "type": "text", "text": "看图" },
                        { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAAA" } }
                    ] },
                    { "role": "assistant", "content": null, "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": { "name": "lookup", "arguments": "{\"q\":1}" }
                    }] },
                    { "role": "tool", "tool_call_id": "call_1", "content": "42" }
                ]
            }),
            true,
        )
        .expect("plan");
        assert_eq!(req.body["stream"], json!(true));
        assert_eq!(req.body["max_tokens"], json!(123));
        assert_eq!(req.body["temperature"], json!(0.2));
        assert_eq!(req.body["stop_sequences"], json!(["END"]));
        assert_eq!(req.body["tools"][0]["name"], json!("lookup"));
        assert_eq!(req.body["tools"][0]["description"], json!("查表"));
        assert_eq!(
            req.body["tools"][0]["input_schema"]["properties"]["q"]["type"],
            json!("string")
        );
        assert_eq!(req.body["tool_choice"], json!({ "type": "tool", "name": "lookup" }));

        let user = &req.body["messages"][0]["content"];
        assert_eq!(user[0]["text"], json!("看图"));
        assert_eq!(user[1]["source"]["type"], json!("base64"));
        assert_eq!(user[1]["source"]["media_type"], json!("image/png"));
        assert_eq!(user[1]["source"]["data"], json!("AAAA"));

        let assistant = &req.body["messages"][1]["content"];
        assert_eq!(assistant[0]["type"], json!("tool_use"));
        assert_eq!(assistant[0]["id"], json!("call_1"));
        assert_eq!(assistant[0]["name"], json!("lookup"));
        assert_eq!(assistant[0]["input"], json!({ "q": 1 }));

        let tool_result = &req.body["messages"][2]["content"][0];
        assert_eq!(req.body["messages"][2]["role"], json!("user"));
        assert_eq!(tool_result["type"], json!("tool_result"));
        assert_eq!(tool_result["tool_use_id"], json!("call_1"));
        assert_eq!(tool_result["content"], json!("42"));
        assert_eq!(req.body["messages"].as_array().map(Vec::len), Some(3));
    }

    #[test]
    fn gemini_tools_tool_results_images_and_generation_config() {
        let req = plan_request(
            &adapter("gemini", "https://generativelanguage.googleapis.com/v1beta"),
            "gemini-2.5-pro",
            &json!({
                "stream": true,
                "temperature": 0.5,
                "top_p": 0.9,
                "max_tokens": 77,
                "stop": ["END"],
                "tools": [{
                    "type": "function",
                    "function": {
                        "name": "lookup",
                        "description": "查表",
                        "parameters": { "type": "object", "properties": { "q": { "type": "string" } } }
                    }
                }],
                "tool_choice": "auto",
                "messages": [
                    { "role": "user", "content": [
                        { "type": "text", "text": "看图" },
                        { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAAA" } }
                    ] },
                    { "role": "assistant", "content": null, "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": { "name": "lookup", "arguments": "{\"q\":1}" }
                    }] },
                    { "role": "tool", "tool_call_id": "call_1", "content": "{\"ok\":true}" }
                ]
            }),
            true,
        )
        .expect("plan");
        assert!(req.url.ends_with(":streamGenerateContent?alt=sse"), "{}", req.url);
        assert_eq!(
            req.body["tools"][0]["functionDeclarations"][0]["name"],
            json!("lookup")
        );
        assert_eq!(
            req.body["tools"][0]["functionDeclarations"][0]["parameters"]["properties"]["q"]["type"],
            json!("string")
        );
        assert_eq!(req.body["toolConfig"]["functionCallingConfig"]["mode"], json!("AUTO"));
        assert_eq!(req.body["generationConfig"]["temperature"], json!(0.5));
        assert_eq!(req.body["generationConfig"]["topP"], json!(0.9));
        assert_eq!(req.body["generationConfig"]["maxOutputTokens"], json!(77));
        assert_eq!(req.body["generationConfig"]["stopSequences"], json!(["END"]));

        let user_parts = &req.body["contents"][0]["parts"];
        assert_eq!(user_parts[0]["text"], json!("看图"));
        assert_eq!(user_parts[1]["inlineData"]["mimeType"], json!("image/png"));
        assert_eq!(user_parts[1]["inlineData"]["data"], json!("AAAA"));

        let model_parts = &req.body["contents"][1]["parts"];
        assert_eq!(req.body["contents"][1]["role"], json!("model"));
        assert_eq!(model_parts[0]["functionCall"]["name"], json!("lookup"));
        assert_eq!(model_parts[0]["functionCall"]["args"], json!({ "q": 1 }));

        let tool_parts = &req.body["contents"][2]["parts"];
        assert_eq!(req.body["contents"][2]["role"], json!("user"));
        assert_eq!(tool_parts[0]["functionResponse"]["name"], json!("lookup"));
        assert_eq!(tool_parts[0]["functionResponse"]["response"], json!({ "ok": true }));
    }

    #[test]
    fn urls_do_not_duplicate_v1_and_gemini_defaults_to_v1beta() {
        // 供应商 / 上游填了带 `/v1` 的 base：不再拼成 `/v1/v1/messages`。
        let req = plan_request(
            &adapter("anthropic", "https://api.anthropic.com/v1"),
            "claude-x",
            &json!({ "messages": [{ "role": "user", "content": "hi" }] }),
            false,
        )
        .expect("plan");
        assert_eq!(req.url, "https://api.anthropic.com/v1/messages");

        // Gemini base 没给版本段：补 `/v1beta`，而不是生成无版本的 URL。
        let req = plan_request(
            &adapter("gemini", "https://generativelanguage.googleapis.com"),
            "gemini-2.5-pro",
            &json!({ "messages": [{ "role": "user", "content": "hi" }] }),
            false,
        )
        .expect("plan");
        assert_eq!(
            req.url,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:generateContent"
        );
    }

    #[test]
    fn mixed_protocol_is_rejected() {
        let err = plan_request(
            &adapter("mixed", "https://api.example.com"),
            "m1",
            &json!({ "messages": [] }),
            false,
        )
        .expect_err("mixed 应报错");
        assert!(err.contains("无法判定"));
    }

    #[test]
    fn normalize_openai_non_stream_reads_content_and_usage() {
        let value = json!({
            "choices": [{ "message": { "role": "assistant", "content": "hi" } }],
            "usage": { "prompt_tokens": 100, "completion_tokens": 50, "prompt_tokens_details": { "cached_tokens": 20 } }
        });
        let out = normalize_non_stream(RelayProtocol::OpenAi, &value);
        assert_eq!(out.content, "hi");
        let usage = out.usage.expect("usage");
        assert_eq!(usage.prompt, 100);
        assert_eq!(usage.completion, 50);
        assert_eq!(usage.cached, 20);
    }

    #[test]
    fn normalize_anthropic_non_stream_converts_blocks() {
        let value = json!({
            "content": [{ "type": "text", "text": "part1" }, { "type": "text", "text": "part2" }],
            "usage": { "input_tokens": 12, "output_tokens": 8, "cache_read_input_tokens": 3 }
        });
        let out = normalize_non_stream(RelayProtocol::Anthropic, &value);
        assert_eq!(out.content, "part1part2");
        let usage = out.usage.expect("usage");
        assert_eq!(usage.prompt, 12);
        assert_eq!(usage.completion, 8);
        assert_eq!(usage.cached, 3);
    }

    #[test]
    fn normalize_gemini_non_stream_converts_parts() {
        let value = json!({
            "candidates": [{ "content": { "parts": [{ "text": "a" }, { "text": "b" }] } }],
            "usageMetadata": { "promptTokenCount": 7, "candidatesTokenCount": 4, "cachedContentTokenCount": 1 }
        });
        let out = normalize_non_stream(RelayProtocol::Gemini, &value);
        assert_eq!(out.content, "ab");
        let usage = out.usage.expect("usage");
        assert_eq!(usage.prompt, 7);
        assert_eq!(usage.completion, 4);
        assert_eq!(usage.cached, 1);
    }

    #[test]
    fn normalize_anthropic_non_stream_carries_thinking_tool_use_and_finish_reason() {
        let value = json!({
            "content": [
                { "type": "thinking", "thinking": "先查天气" },
                { "type": "text", "text": "好的" },
                { "type": "tool_use", "id": "toolu_9", "name": "lookup", "input": { "q": 1 } }
            ],
            "stop_reason": "tool_use",
            "usage": { "input_tokens": 10, "output_tokens": 20, "cache_read_input_tokens": 4 }
        });
        let out = normalize_non_stream(RelayProtocol::Anthropic, &value);
        assert_eq!(out.content, "好的");
        assert_eq!(out.reasoning.as_deref(), Some("先查天气"));
        assert_eq!(out.finish_reason, Some("tool_calls"));
        assert_eq!(out.tool_calls.len(), 1);
        assert_eq!(out.tool_calls[0]["id"], "toolu_9");
        assert_eq!(out.tool_calls[0]["type"], "function");
        assert_eq!(out.tool_calls[0]["function"]["name"], "lookup");
        assert_eq!(out.tool_calls[0]["function"]["arguments"], "{\"q\":1}");
        let usage = out.usage.expect("usage");
        assert_eq!((usage.prompt, usage.completion, usage.cached), (10, 20, 4));

        let message = out.openai_message();
        assert_eq!(message["reasoning_content"], "先查天气");
        assert_eq!(message["tool_calls"][0]["function"]["name"], "lookup");
    }

    #[test]
    fn normalize_gemini_non_stream_carries_thought_function_call_and_finish_reason() {
        let value = json!({
            "candidates": [{
                "content": { "parts": [
                    { "text": "先想想", "thought": true },
                    { "text": "答" },
                    { "functionCall": { "name": "f", "args": { "k": 1 } } }
                ] },
                "finishReason": "MAX_TOKENS"
            }],
            "usageMetadata": { "promptTokenCount": 7, "candidatesTokenCount": 9, "cachedContentTokenCount": 2 }
        });
        let out = normalize_non_stream(RelayProtocol::Gemini, &value);
        assert_eq!(out.content, "答");
        assert_eq!(out.reasoning.as_deref(), Some("先想想"));
        assert_eq!(out.finish_reason, Some("length"));
        assert_eq!(out.tool_calls.len(), 1);
        assert_eq!(out.tool_calls[0]["index"], 0);
        assert_eq!(out.tool_calls[0]["function"]["name"], "f");
        assert_eq!(out.tool_calls[0]["function"]["arguments"], "{\"k\":1}");
        let usage = out.usage.expect("usage");
        assert_eq!((usage.prompt, usage.completion, usage.cached), (7, 9, 2));
    }

    #[test]
    fn normalize_openai_non_stream_carries_reasoning_tool_calls_and_finish_reason() {
        let value = json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "hi",
                    "reasoning_content": "想",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": { "name": "f", "arguments": "{}" }
                    }]
                },
                "finish_reason": "tool_calls"
            }],
            "usage": { "prompt_tokens": 3, "completion_tokens": 2 }
        });
        let out = normalize_non_stream(RelayProtocol::OpenAi, &value);
        assert_eq!(out.content, "hi");
        assert_eq!(out.reasoning.as_deref(), Some("想"));
        assert_eq!(out.finish_reason, Some("tool_calls"));
        assert_eq!(out.tool_calls[0]["id"], "call_1");
        assert_eq!(out.openai_message()["tool_calls"][0]["function"]["name"], "f");
    }

    #[test]
    fn finish_reason_mappings_are_shared_with_stream_translator() {
        for (raw, expected) in [
            ("tool_use", "tool_calls"),
            ("max_tokens", "length"),
            ("refusal", "content_filter"),
            ("end_turn", "stop"),
        ] {
            assert_eq!(anthropic_stop_reason(raw), expected, "{raw}");
        }
        for (raw, expected) in [
            ("STOP", "stop"),
            ("MAX_TOKENS", "length"),
            ("SAFETY", "content_filter"),
            ("OTHER", "stop"),
        ] {
            assert_eq!(gemini_finish_reason(raw), expected, "{raw}");
        }
    }
    #[test]
    fn sse_deltas_extract_by_protocol() {
        let openai = json!({ "choices": [{ "delta": { "content": "o" } }] });
        assert_eq!(openai_delta_text(&openai).as_deref(), Some("o"));

        let anthropic = json!({ "delta": { "text": "a" } });
        assert_eq!(anthropic_delta_text("content_block_delta", &anthropic).as_deref(), Some("a"));
        assert!(anthropic_delta_text("message_stop", &anthropic).is_none());

        let gemini = json!({ "candidates": [{ "content": { "parts": [{ "text": "g" }] } }] });
        assert_eq!(gemini_delta_text(&gemini).as_deref(), Some("g"));
    }

    #[test]
    fn classify_error_maps_auth_rate_limit_model_not_found() {
        assert_eq!(classify_error(401), (401, "auth"));
        assert_eq!(classify_error(403), (401, "auth"));
        assert_eq!(classify_error(429), (429, "rate_limit"));
        assert_eq!(classify_error(404), (404, "model_not_found"));
        assert_eq!(classify_error(500), (502, "upstream_error"));
    }

    #[test]
    fn missing_base_and_empty_model_are_errors() {
        let no_base = UpstreamAdapter {
            protocol: "openai".into(),
            base_url: None,
            auth_header: "Authorization".into(),
            auth_scheme: Some("Bearer".into()),
            models: Vec::new(),
        };
        assert!(plan_request(&no_base, "m1", &json!({}), false).is_err());
        assert!(plan_request(&adapter("openai", "https://x"), "", &json!({}), false).is_err());
    }

    #[test]
    fn non_api_reply_flags_html_empty_and_non_json_2xx() {
        // text/html 登录页 / 挑战页 ⇒ 非 API。
        assert!(non_api_reply_reason(
            200,
            Some("text/html; charset=utf-8"),
            b"<html><body>sign in</body></html>",
        )
        .is_some());
        // 空体 ⇒ 非 API。
        assert!(non_api_reply_reason(200, Some("application/json"), b"   ").is_some());
        // JSON 类型但首字节是 HTML 标签 ⇒ 非 API。
        assert!(non_api_reply_reason(200, Some("application/json"), b"<!doctype html>").is_some());
        // 204 / 非 2xx 不在本分类器范围（host 层按状态码处理）。
        assert!(non_api_reply_reason(204, Some("application/json"), b"{}").is_none());
        assert!(non_api_reply_reason(401, Some("text/html"), b"<html>").is_none());
    }

    #[test]
    fn non_api_reply_accepts_real_json_and_sse() {
        assert!(non_api_reply_reason(200, Some("application/json"), b"{\"id\":\"m1\"}").is_none());
        assert!(non_api_reply_reason(200, Some("application/json"), b"[{\"id\":\"m1\"}]").is_none());
        // SSE 起手（data: / event: / 注释冒号）即便类型写 json 也放行。
        assert!(non_api_reply_reason(200, Some("application/json"), b"data: {}\n\n").is_none());
        assert!(non_api_reply_reason(200, None, b"{\n  \"id\": \"m1\"}").is_none());
    }
}
