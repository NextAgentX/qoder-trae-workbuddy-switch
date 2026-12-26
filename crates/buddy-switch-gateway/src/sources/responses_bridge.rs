//! P5 协议矩阵补齐：OpenAI `responses` 上游 ↔ OpenAI `chat` 内部形状的双向桥。
//!
//! 统一入口内部把 Chat 当作枢纽协议：任意入站先转 Chat，再转上游；上游回包先归一到
//! Chat，再按入站协议整形。本模块提供 `responses` 上游缺失的两块：
//! - 请求：`chat` 请求体 → Responses API 请求体（`input` / `tools` / `max_output_tokens` / `stream`）；
//! - 响应：Responses JSON / SSE 事件流 → OpenAI `chat.completion` JSON / `chat.completion.chunk` SSE。
//!
//! 覆盖正文、thinking（reasoning summary/text）、工具调用、usage（含 cached / reasoning）、
//! finish_reason（completed / incomplete / failed）。

use std::collections::HashMap;
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::Bytes;
use futures_util::Stream;
use serde_json::{json, Map, Value};

/// Chat 请求 → Responses API 请求。
pub fn chat_to_responses_request(chat: &Value, model: &str, stream: bool) -> Value {
    let mut out = Map::new();
    out.insert("model".into(), json!(model));
    out.insert("stream".into(), json!(stream));

    let mut input: Vec<Value> = Vec::new();
    if let Some(messages) = chat.get("messages").and_then(Value::as_array) {
        for message in messages {
            let role = message
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("user");
            let content = message.get("content");
            let mapped_content = match content {
                Some(Value::String(text)) => json!(text),
                Some(Value::Array(parts)) => {
                    let arr: Vec<Value> = parts
                        .iter()
                        .map(|part| map_content_part(part, role))
                        .collect();
                    if arr.is_empty() {
                        json!("")
                    } else if arr.iter().all(|p| p.get("type") == Some(&json!("input_text"))) {
                        let joined = arr
                            .iter()
                            .filter_map(|p| p.get("text").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join("");
                        json!(joined)
                    } else {
                        Value::Array(arr)
                    }
                }
                _ => json!(""),
            };
            let item = json!({"role": role, "content": mapped_content});
            // assistant tool_calls → Responses function_call items；role==tool → function_call_output。
            if role == "assistant" {
                if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
                    // 纯 tool_calls 的 assistant 消息在 Responses input 里没有独立 message 项；
                    // 有正文时保留正文消息，再追加 function_call 项。
                    let has_text = match content {
                        Some(Value::String(text)) => !text.is_empty(),
                        Some(Value::Array(parts)) => !parts.is_empty(),
                        _ => false,
                    };
                    if has_text {
                        input.push(item);
                    }
                    for call in calls {
                        let id = call.get("id").and_then(Value::as_str).unwrap_or("call_0");
                        let name = call
                            .get("function")
                            .and_then(|f| f.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let args = call
                            .get("function")
                            .and_then(|f| f.get("arguments"))
                            .and_then(Value::as_str)
                            .unwrap_or("{}");
                        input.push(json!({
                            "type": "function_call",
                            "call_id": id,
                            "name": name,
                            "arguments": args,
                        }));
                    }
                    continue;
                }
            } else if role == "tool" {
                let call_id = message
                    .get("tool_call_id")
                    .and_then(Value::as_str)
                    .unwrap_or("call_0");
                let output = match content {
                    Some(Value::String(text)) => json!(text),
                    Some(other) => json!(other.to_string()),
                    None => json!(""),
                };
                input.push(json!({
                    "type": "function_call_output",
                    "call_id": call_id,
                    "output": output,
                }));
                continue;
            }
            input.push(item);
        }
    }
    out.insert("input".into(), Value::Array(input));

    if let Some(tools) = chat.get("tools").and_then(Value::as_array) {
        let mapped: Vec<Value> = tools
            .iter()
            .filter_map(|tool| {
                let function = tool.get("function");
                let name = function
                    .and_then(|f| f.get("name"))
                    .and_then(Value::as_str)
                    .or_else(|| tool.get("name").and_then(Value::as_str))?;
                let mut entry = Map::new();
                entry.insert("type".into(), json!("function"));
                entry.insert("name".into(), json!(name));
                if let Some(description) = function
                    .and_then(|f| f.get("description"))
                    .and_then(Value::as_str)
                {
                    entry.insert("description".into(), json!(description));
                }
                if let Some(parameters) = function.and_then(|f| f.get("parameters")) {
                    entry.insert("parameters".into(), parameters.clone());
                }
                Some(Value::Object(entry))
            })
            .collect();
        if !mapped.is_empty() {
            out.insert("tools".into(), Value::Array(mapped));
        }
    }
    if let Some(choice) = chat.get("tool_choice") {
        let mapped = match choice {
            Value::String(s) => json!(s),
            Value::Object(_) => {
                if let Some(name) = choice
                    .get("function")
                    .and_then(|f| f.get("name"))
                    .and_then(Value::as_str)
                {
                    json!({"type": "function", "name": name})
                } else {
                    choice.clone()
                }
            }
            _ => Value::Null,
        };
        if !mapped.is_null() {
            out.insert("tool_choice".into(), mapped);
        }
    }
    if let Some(max_tokens) = chat.get("max_tokens").or_else(|| chat.get("max_completion_tokens")) {
        out.insert("max_output_tokens".into(), max_tokens.clone());
    }
    for key in ["temperature", "top_p", "metadata", "user"] {
        if let Some(value) = chat.get(key) {
            out.insert(key.into(), value.clone());
        }
    }
    if let Some(reasoning) = chat.get("reasoning_effort").and_then(Value::as_str) {
        out.insert("reasoning".into(), json!({ "effort": reasoning }));
    }
    Value::Object(out)
}

fn map_content_part(part: &Value, role: &str) -> Value {
    match part.get("type").and_then(Value::as_str) {
        Some("text") | None => json!({
            "type": if role == "assistant" { "output_text" } else { "input_text" },
            "text": part.get("text").cloned().unwrap_or(json!("")),
        }),
        Some("image_url") => {
            let url = part
                .get("image_url")
                .and_then(|v| v.get("url").or(Some(v)))
                .and_then(Value::as_str)
                .unwrap_or("");
            json!({"type": "input_image", "image_url": url})
        }
        Some(other) => json!({"type": other, "data": part}),
    }
}

fn usage_from_responses_usage(usage: Option<&Value>) -> Option<Value> {
    let usage = usage?;
    let input = usage.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let output = usage.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cached = usage
        .get("input_tokens_details")
        .and_then(|d| d.get("cached_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reasoning = usage
        .get("output_tokens_details")
        .and_then(|d| d.get("reasoning_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Some(json!({
        "prompt_tokens": input,
        "completion_tokens": output,
        "total_tokens": input.saturating_add(output),
        "prompt_tokens_details": { "cached_tokens": cached },
        "completion_tokens_details": { "reasoning_tokens": reasoning },
    }))
}

/// Responses 非流式 JSON → OpenAI `chat.completion`。
pub fn responses_json_to_chat(value: &Value, model: &str) -> Value {
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut tool_calls: Vec<Value> = Vec::new();
    if let Some(output) = value.get("output").and_then(Value::as_array) {
        for item in output {
            match item.get("type").and_then(Value::as_str) {
                Some("message") => {
                    if let Some(parts) = item.get("content").and_then(Value::as_array) {
                        for part in parts {
                            if let Some(text) = part
                                .get("text")
                                .and_then(Value::as_str)
                                .or_else(|| part.get("content").and_then(Value::as_str))
                            {
                                content.push_str(text);
                            }
                        }
                    }
                }
                Some("reasoning") => {
                    for key in ["summary", "content"] {
                        if let Some(parts) = item.get(key).and_then(Value::as_array) {
                            for part in parts {
                                if let Some(text) = part.get("text").and_then(Value::as_str) {
                                    reasoning.push_str(text);
                                }
                            }
                        }
                    }
                }
                Some("function_call") => {
                    let ordinal = tool_calls.len();
                    let call_id = item
                        .get("call_id")
                        .or_else(|| item.get("id"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("call_{ordinal}"));
                    let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                    let arguments = match item.get("arguments") {
                        Some(Value::String(text)) => text.clone(),
                        Some(other) => other.to_string(),
                        None => "{}".to_string(),
                    };
                    tool_calls.push(json!({
                        "index": ordinal,
                        "id": call_id,
                        "type": "function",
                        "function": { "name": name, "arguments": arguments },
                    }));
                }
                _ => {}
            }
        }
    }
    let mut message = Map::new();
    message.insert("role".into(), json!("assistant"));
    if !content.is_empty() {
        message.insert("content".into(), json!(content));
    } else if tool_calls.is_empty() {
        message.insert("content".into(), json!(""));
    }
    if !reasoning.is_empty() {
        message.insert("reasoning_content".into(), json!(reasoning));
    }
    if !tool_calls.is_empty() {
        message.insert("tool_calls".into(), Value::Array(tool_calls));
    }
    let finish_reason = if message.get("tool_calls").is_some() {
        "tool_calls"
    } else {
        match value.get("status").and_then(Value::as_str) {
            Some("incomplete") => "length",
            Some("failed") => "content_filter",
            _ => "stop",
        }
    };
    let usage = usage_from_responses_usage(value.get("usage")).unwrap_or_else(|| {
        json!({"prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0})
    });
    json!({
        "id": value.get("id").and_then(Value::as_str).unwrap_or("chatcmpl-responses"),
        "object": "chat.completion",
        "model": value.get("model").and_then(Value::as_str).unwrap_or(model),
        "choices": [{
            "index": 0,
            "message": Value::Object(message),
            "finish_reason": finish_reason,
        }],
        "usage": usage,
    })
}

/// 一条 SSE 帧 `data: {...}\n\n`。
fn frame(value: &Value) -> String {
    format!("data: {}\n\n", serde_json::to_string(value).unwrap_or_default())
}

fn chunk(id: &str, model: &str, delta: Value, finish_reason: Option<&str>) -> String {
    frame(&json!({
        "id": id,
        "object": "chat.completion.chunk",
        "model": model,
        "choices": [{
            "index": 0,
            "delta": delta,
            "finish_reason": finish_reason,
        }],
    }))
}

/// Responses SSE 事件流 → OpenAI `chat.completion.chunk` SSE 流。
pub struct ResponsesToChatStream<S> {
    inner: Pin<Box<S>>,
    buffer: String,
    id: String,
    model: String,
    next_tool: u32,
    tool_by_item: HashMap<String, u32>,
    last_tool: u32,
    saw_tool: bool,
    done: bool,
}

impl<S> ResponsesToChatStream<S> {
    pub fn new(inner: S, model: impl Into<String>) -> Self {
        Self {
            inner: Box::pin(inner),
            buffer: String::new(),
            id: format!("chatcmpl_{}", uuid::Uuid::new_v4().simple()),
            model: model.into(),
            next_tool: 0,
            tool_by_item: HashMap::new(),
            last_tool: 0,
            saw_tool: false,
            done: false,
        }
    }
}

/// 处理一条 Responses 事件，返回要写给 Chat 客户端的 SSE 文本。
fn handle_event(
    data: &Value,
    id: &str,
    model: &str,
    next_tool: &mut u32,
    tool_by_item: &mut HashMap<String, u32>,
    last_tool: &mut u32,
    saw_tool: &mut bool,
) -> (String, bool) {
    let kind = data.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "response.output_text.delta" => {
            let delta = data.get("delta").and_then(Value::as_str).unwrap_or_default();
            if delta.is_empty() {
                (String::new(), false)
            } else {
                (chunk(id, model, json!({"content": delta}), None), false)
            }
        }
        "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
            let delta = data.get("delta").and_then(Value::as_str).unwrap_or_default();
            if delta.is_empty() {
                (String::new(), false)
            } else {
                (
                    chunk(id, model, json!({"reasoning_content": delta}), None),
                    false,
                )
            }
        }
        "response.output_item.added" => {
            let Some(item) = data.get("item") else {
                return (String::new(), false);
            };
            if item.get("type").and_then(Value::as_str) != Some("function_call") {
                return (String::new(), false);
            }
            let ordinal = *next_tool;
            *next_tool = next_tool.saturating_add(1);
            *last_tool = ordinal;
            *saw_tool = true;
            let item_id = item
                .get("id")
                .or_else(|| data.get("item_id"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if !item_id.is_empty() {
                tool_by_item.insert(item_id, ordinal);
            }
            let call_id = item
                .get("call_id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("call_{ordinal}"));
            let name = item.get("name").and_then(Value::as_str).unwrap_or("");
            (
                chunk(
                    id,
                    model,
                    json!({"tool_calls": [{
                        "index": ordinal,
                        "id": call_id,
                        "type": "function",
                        "function": {"name": name, "arguments": ""},
                    }]}),
                    None,
                ),
                false,
            )
        }
        "response.function_call_arguments.delta" => {
            let delta = data.get("delta").and_then(Value::as_str).unwrap_or_default();
            if delta.is_empty() {
                return (String::new(), false);
            }
            let ordinal = data
                .get("item_id")
                .and_then(Value::as_str)
                .and_then(|item_id| tool_by_item.get(item_id).copied())
                .unwrap_or(*last_tool);
            (
                chunk(
                    id,
                    model,
                    json!({"tool_calls": [{
                        "index": ordinal,
                        "function": {"arguments": delta},
                    }]}),
                    None,
                ),
                false,
            )
        }
        "response.completed" | "response.incomplete" | "response.failed" => {
            let response = data.get("response").cloned().unwrap_or(Value::Null);
            let status = response.get("status").and_then(Value::as_str);
            let finish = if *saw_tool
                || response
                    .get("output")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items.iter().any(|item| {
                            item.get("type").and_then(Value::as_str) == Some("function_call")
                        })
                    })
                    .unwrap_or(false)
            {
                "tool_calls"
            } else if kind == "response.failed" || status == Some("failed") {
                "content_filter"
            } else if kind == "response.incomplete" || status == Some("incomplete") {
                "length"
            } else {
                "stop"
            };
            let mut out = chunk(id, model, json!({}), Some(finish));
            if let Some(usage) = usage_from_responses_usage(response.get("usage")) {
                out.push_str(&frame(&json!({
                    "id": id,
                    "object": "chat.completion.chunk",
                    "model": model,
                    "choices": [],
                    "usage": usage,
                })));
            }
            out.push_str("data: [DONE]\n\n");
            (out, true)
        }
        _ => (String::new(), false),
    }
}

fn parse_sse_events(buffer: &mut String) -> Vec<Value> {
    let mut events = Vec::new();
    loop {
        let pos = buffer
            .find("\n\n")
            .map(|p| (p, 2))
            .or_else(|| buffer.find("\r\n\r\n").map(|p| (p, 4)));
        let Some((pos, sep)) = pos else {
            break;
        };
        let block: String = buffer.drain(..pos + sep).collect();
        let data: String = block
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("data:"))
            .map(|line| line.trim().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<Value>(&data) {
            events.push(value);
        }
    }
    events
}

impl<S, E> Stream for ResponsesToChatStream<S>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
    E: std::fmt::Debug,
{
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            if this.done {
                return Poll::Ready(None);
            }
            let events = parse_sse_events(&mut this.buffer);
            if !events.is_empty() {
                let mut out = String::new();
                let mut done = false;
                for event in events {
                    let (text, is_done) = handle_event(
                        &event,
                        &this.id,
                        &this.model,
                        &mut this.next_tool,
                        &mut this.tool_by_item,
                        &mut this.last_tool,
                        &mut this.saw_tool,
                    );
                    out.push_str(&text);
                    if is_done {
                        done = true;
                    }
                }
                if done {
                    this.done = true;
                }
                if !out.is_empty() {
                    return Poll::Ready(Some(Ok(Bytes::from(out))));
                }
                if done {
                    return Poll::Ready(None);
                }
                continue;
            }
            match Pin::new(&mut this.inner).poll_next(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => {
                    this.done = true;
                    return Poll::Ready(Some(Ok(Bytes::from_static(b"data: [DONE]\n\n"))));
                }
                Poll::Ready(Some(Err(error))) => {
                    this.done = true;
                    return Poll::Ready(Some(Err(std::io::Error::other(format!("{error:?}")))));
                }
                Poll::Ready(Some(Ok(chunk))) => {
                    this.buffer.push_str(&String::from_utf8_lossy(&chunk));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;

    #[test]
    fn chat_request_maps_messages_tools_images_and_params() {
        let chat = json!({
            "model": "gpt-x",
            "messages": [
                {"role": "system", "content": "be nice"},
                {"role": "user", "content": [
                    {"type": "text", "text": "看图"},
                    {"type": "image_url", "image_url": {"url": "https://example.com/a.png"}}
                ]},
                {"role": "assistant", "content": null, "tool_calls": [
                    {"id": "call_1", "type": "function", "function": {"name": "f", "arguments": "{\"a\":1}"}}
                ]},
                {"role": "tool", "tool_call_id": "call_1", "content": "ok"}
            ],
            "tools": [{"type": "function", "function": {"name": "f", "description": "d", "parameters": {"type": "object"}}}],
            "tool_choice": {"type": "function", "function": {"name": "f"}},
            "max_tokens": 99,
            "temperature": 0.2,
            "reasoning_effort": "high"
        });
        let req = chat_to_responses_request(&chat, "gpt-x", true);
        assert_eq!(req["model"], "gpt-x");
        assert_eq!(req["stream"], true);
        assert_eq!(req["max_output_tokens"], 99);
        assert_eq!(req["reasoning"]["effort"], "high");
        assert_eq!(req["tools"][0]["name"], "f");
        assert_eq!(req["tool_choice"], json!({"type": "function", "name": "f"}));
        let input = req["input"].as_array().unwrap();
        assert_eq!(input[0]["role"], "system");
        assert_eq!(input[1]["content"][1]["type"], "input_image");
        assert_eq!(input[2]["type"], "function_call");
        assert_eq!(input[2]["call_id"], "call_1");
        assert_eq!(input[3]["type"], "function_call_output");
    }

    #[test]
    fn responses_json_maps_text_reasoning_tools_and_usage() {
        let value = json!({
            "id": "resp_1",
            "model": "gpt-x",
            "status": "completed",
            "output": [
                {"type": "reasoning", "summary": [{"type": "summary_text", "text": "想一下"}]},
                {"type": "message", "content": [{"type": "output_text", "text": "答案"}]},
                {"type": "function_call", "id": "fc_1", "call_id": "call_1", "name": "f", "arguments": "{\"a\":1}"}
            ],
            "usage": {"input_tokens": 10, "output_tokens": 5,
                "input_tokens_details": {"cached_tokens": 3},
                "output_tokens_details": {"reasoning_tokens": 2}}
        });
        let chat = responses_json_to_chat(&value, "gpt-x");
        assert_eq!(chat["choices"][0]["message"]["content"], "答案");
        assert_eq!(chat["choices"][0]["message"]["reasoning_content"], "想一下");
        assert_eq!(chat["choices"][0]["message"]["tool_calls"][0]["function"]["name"], "f");
        assert_eq!(chat["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(chat["usage"]["prompt_tokens"], 10);
        assert_eq!(chat["usage"]["prompt_tokens_details"]["cached_tokens"], 3);
        assert_eq!(chat["usage"]["completion_tokens_details"]["reasoning_tokens"], 2);
    }

    #[tokio::test]
    async fn responses_sse_translates_text_reasoning_tool_and_usage() {
        let events = vec![
            Ok::<Bytes, std::io::Error>(Bytes::from(
                "event: response.reasoning_summary_text.delta\ndata: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"想\"}\n\n",
            )),
            Ok(Bytes::from(
                "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"答\"}\n\n",
            )),
            Ok(Bytes::from(
                "event: response.output_item.added\ndata: {\"type\":\"response.output_item.added\",\"item\":{\"type\":\"function_call\",\"id\":\"fc_1\",\"call_id\":\"call_1\",\"name\":\"f\"}}\n\n",
            )),
            Ok(Bytes::from(
                "event: response.function_call_arguments.delta\ndata: {\"type\":\"response.function_call_arguments.delta\",\"item_id\":\"fc_1\",\"delta\":\"{\\\"a\\\":1}\"}\n\n",
            )),
            Ok(Bytes::from(
                "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"usage\":{\"input_tokens\":10,\"output_tokens\":5,\"input_tokens_details\":{\"cached_tokens\":3}}}}\n\n",
            )),
        ];
        let mut out = String::new();
        let mut stream = ResponsesToChatStream::new(futures_util::stream::iter(events), "gpt-x");
        while let Some(chunk) = stream.next().await {
            out.push_str(&String::from_utf8_lossy(&chunk.unwrap()));
        }
        assert!(out.contains("\"reasoning_content\":\"想\""));
        assert!(out.contains("\"content\":\"答\""));
        assert!(out.contains("\"name\":\"f\""));
        assert!(out.contains("\"arguments\":\"{\\\"a\\\":1}\""));
        assert!(out.contains("\"finish_reason\":\"tool_calls\""));
        assert!(out.contains("\"prompt_tokens\":10"));
        assert!(out.contains("\"cached_tokens\":3"));
        assert!(out.ends_with("data: [DONE]\n\n"));
    }
}