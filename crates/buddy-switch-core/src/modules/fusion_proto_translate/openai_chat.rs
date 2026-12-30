//! OpenAI Chat Completions 协议请求/响应编解码。
//!
//! 对照上游 Magpie：`internal/gateway/chat_messages.go`、`internal/gateway/ir.go`、
//! `internal/gateway/chat_responses_body.go`（`rcParts`/`rcTools`/`rcChoice`）。

use serde_json::{json, Value};
use super::common::{as_string_list, non_null, normalize_image_url, top_str};
use super::ir::{
    CallIR, FinishReason, MessageIR, Part, RequestIR, ResponseIR, ToolChoice, ToolSpec, TranslateError,
    UsageIR,
};

/// 解析 Chat 请求体为 IR。
pub fn decode_request(body: &Value) -> Result<RequestIR, TranslateError> {
    let obj = body.as_object().ok_or_else(|| TranslateError::new("chat body is not an object"))?;
    let mut ir = RequestIR::default();
    ir.model = top_str(obj, "model");
    ir.temperature = obj.get("temperature").and_then(|v| v.as_f64());
    ir.top_p = obj.get("top_p").and_then(|v| v.as_f64());
    if let Some(stop) = obj.get("stop") {
        ir.stop = as_string_list(stop);
    }
    // max_tokens：上游优先 `max_completion_tokens`，其次 `max_tokens`。
    ir.max_tokens = obj
        .get("max_completion_tokens")
        .and_then(|v| v.as_u64())
        .or_else(|| obj.get("max_tokens").and_then(|v| v.as_u64()));

    if let Some(effort) = obj.get("reasoning_effort").and_then(|v| v.as_str()) {
        if let Some(n) = super::effort::normalize(effort) {
            ir.effort = Some(n);
        }
    }
    ir.response_format = non_null(obj.get("response_format").cloned().unwrap_or(Value::Null));

    // 未消费的顶层字段透传。
    let consumed = [
        "model", "messages", "temperature", "top_p", "stop", "max_tokens", "max_completion_tokens",
        "reasoning_effort", "response_format", "tools", "tool_choice", "stream",
    ];
    for (k, v) in obj {
        if !consumed.contains(&k.as_str()) {
            ir.extra.insert(k.clone(), v.clone());
        }
    }

    if let Some(tools) = obj.get("tools").and_then(|v| v.as_array()) {
        for t in tools {
            if let Some(spec) = decode_tool(t) {
                ir.tools.push(spec);
            }
        }
    }
    ir.tool_choice = match obj.get("tool_choice") {
        Some(v) => decode_choice(v),
        None => ToolChoice::Auto,
    };

    if let Some(messages) = obj.get("messages").and_then(|v| v.as_array()) {
        for m in messages {
            let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            match role {
                "system" | "developer" => {
                    if let Some(text) = content_text(m.get("content")) {
                        if !text.is_empty() {
                            ir.system.push(text);
                        }
                    }
                }
                "tool" => {
                    let parts = decode_content(m.get("content"));
            ir.messages.push(MessageIR {
                        role: "tool".to_string(),
                        parts,
                        tool_call_id: m.get("tool_call_id").and_then(|v| v.as_str()).map(String::from),
                        name: None,
                        reasoning: None,
                        is_error: m.get("is_error").and_then(|v| v.as_bool()).unwrap_or(false),
                        tool_calls: Vec::new(),
                    });
                }
                "assistant" => {
                    let parts = decode_content(m.get("content"));
                    let calls = decode_calls(m.get("tool_calls"));
                    let reasoning = m.get("reasoning_content").and_then(|v| v.as_str()).map(String::from);
                    ir.messages.push(MessageIR {
                        role: "assistant".to_string(),
                        parts,
                        tool_calls: calls,
                        reasoning,
                        tool_call_id: None,
                        name: None,
                        is_error: false,
                    });
                }
                _ => {
                    let parts = decode_content(m.get("content"));
                    ir.messages.push(MessageIR::user(parts));
                }
            }
        }
    }
    Ok(ir)
}

/// 把 IR 编码为 Chat 请求体。
pub fn encode_request(ir: &RequestIR) -> Result<Value, TranslateError> {
    let mut out = serde_json::Map::new();
    if let Some(model) = &ir.model {
        out.insert("model".to_string(), json!(model));
    }
    if let Some(t) = ir.temperature {
        out.insert("temperature".to_string(), json!(t));
    }
    if let Some(t) = ir.top_p {
        out.insert("top_p".to_string(), json!(t));
    }
    if let Some(max) = ir.max_tokens {
        out.insert("max_completion_tokens".to_string(), json!(max));
    }
    if !ir.stop.is_empty() {
        out.insert("stop".to_string(), json!(ir.stop));
    }
    if let Some(effort) = &ir.effort {
        out.insert("reasoning_effort".to_string(), json!(effort));
    }
    if let Some(fmt) = &ir.response_format {
        out.insert("response_format".to_string(), fmt.clone());
    }

    let mut messages: Vec<Value> = Vec::new();
    for sys in &ir.system {
        messages.push(json!({"role": "system", "content": sys}));
    }
    for m in &ir.messages {
        messages.push(encode_chat_message(m));
    }
    out.insert("messages".to_string(), json!(messages));

    if !ir.tools.is_empty() {
        let tools: Vec<Value> = ir.tools.iter().map(encode_tool).collect::<Result<_, _>>()?;
        out.insert("tools".to_string(), json!(tools));
        out.insert("tool_choice".to_string(), encode_choice(&ir.tool_choice));
    }

    for (k, v) in &ir.extra {
        out.insert(k.clone(), v.clone());
    }
    Ok(Value::Object(out))
}

fn encode_chat_message(m: &MessageIR) -> Value {
    match m.role.as_str() {
        "tool" => {
            let content = encode_content(&m.parts);
            let mut v = serde_json::Map::new();
            v.insert("role".to_string(), json!("tool"));
            v.insert("content".to_string(), content);
            if let Some(id) = &m.tool_call_id {
                v.insert("tool_call_id".to_string(), json!(id));
            }
            if m.is_error {
                v.insert("is_error".to_string(), json!(true));
            }
            Value::Object(v)
        }
        "assistant" => {
            let mut v = serde_json::Map::new();
            let content = encode_content(&m.parts);
            v.insert("role".to_string(), json!("assistant"));
            v.insert("content".to_string(), content);
            if let Some(reasoning) = &m.reasoning {
                v.insert("reasoning_content".to_string(), json!(reasoning));
            }
            if !m.tool_calls.is_empty() {
                let calls: Vec<Value> = m.tool_calls.iter().map(encode_call).collect();
                v.insert("tool_calls".to_string(), json!(calls));
            }
            Value::Object(v)
        }
        _ => {
            let mut v = serde_json::Map::new();
            v.insert("role".to_string(), json!(m.role));
            v.insert("content".to_string(), encode_content(&m.parts));
            Value::Object(v)
        }
    }
}

fn decode_tool(raw: &Value) -> Option<ToolSpec> {
    let obj = raw.as_object()?;
    let r#type = obj.get("type").and_then(|v| v.as_str()).unwrap_or("function");
    if r#type == "custom" {
        return Some(ToolSpec {
            kind: "custom".to_string(),
            name: top_str(obj, "name").unwrap_or_default(),
            description: top_str(obj, "description"),
            parameters: None,
            strict: None,
            raw: Some(raw.clone()),
        });
    }
    if let Some(f) = obj.get("function").and_then(|v| v.as_object()) {
        let parameters = non_null(f.get("parameters").cloned().unwrap_or(Value::Null));
        Some(ToolSpec {
            kind: "function".to_string(),
            name: f.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
            description: f.get("description").and_then(|v| v.as_str()).map(String::from),
            parameters,
            strict: f.get("strict").and_then(|v| v.as_bool()),
            raw: None,
        })
    } else {
        let parameters = non_null(obj.get("parameters").cloned().unwrap_or(Value::Null));
        Some(ToolSpec {
            kind: "function".to_string(),
            name: top_str(obj, "name").unwrap_or_default(),
            description: top_str(obj, "description"),
            parameters,
            strict: obj.get("strict").and_then(|v| v.as_bool()),
            raw: None,
        })
    }
}

fn encode_tool(spec: &ToolSpec) -> Result<Value, TranslateError> {
    if spec.kind == "custom" {
        if let Some(raw) = &spec.raw {
            return Ok(raw.clone());
        }
    }
    let mut f = serde_json::Map::new();
    f.insert("name".to_string(), json!(spec.name));
    if let Some(d) = &spec.description {
        f.insert("description".to_string(), json!(d));
    }
    if let Some(p) = &spec.parameters {
        f.insert("parameters".to_string(), p.clone());
    }
    if let Some(strict) = spec.strict {
        f.insert("strict".to_string(), json!(strict));
    }
    Ok(json!({"type": "function", "function": Value::Object(f)}))
}

fn decode_calls(raw: Option<&Value>) -> Vec<CallIR> {
    let Some(arr) = raw.and_then(|v| v.as_array()) else { return Vec::new() };
    let mut out = Vec::new();
    for c in arr {
        let obj = match c.as_object() {
            Some(o) => o,
            None => continue,
        };
        let function = obj.get("function").and_then(|v| v.as_object());
        let name = function
            .and_then(|f| f.get("name").and_then(|v| v.as_str()))
            .unwrap_or_default();
        let arguments = function
            .and_then(|f| f.get("arguments").and_then(|v| v.as_str()))
            .unwrap_or_default();
        let id = obj.get("id").and_then(|v| v.as_str()).unwrap_or_default();
        out.push(CallIR { id: id.to_string(), name: name.to_string(), arguments: arguments.to_string() });
    }
    out
}

fn encode_call(c: &CallIR) -> Value {
    json!({
        "id": c.id,
        "type": "function",
        "function": {"name": c.name, "arguments": c.arguments}
    })
}

fn decode_choice(v: &Value) -> ToolChoice {
    if let Some(s) = v.as_str() {
        return match s {
            "auto" => ToolChoice::Auto,
            "none" => ToolChoice::None,
            "required" | "any" => ToolChoice::Required,
            _ => ToolChoice::Raw(v.clone()),
        };
    }
    if let Some(o) = v.as_object() {
        let t = o.get("type").and_then(|x| x.as_str()).unwrap_or("");
        if t == "function" {
            if let Some(name) = o
                .get("function")
                .and_then(|f| f.as_object())
                .and_then(|f| f.get("name").and_then(|x| x.as_str()))
            {
                return ToolChoice::Tool { name: name.to_string() };
            }
        }
        return ToolChoice::Raw(v.clone());
    }
    ToolChoice::Raw(v.clone())
}

fn encode_choice(c: &ToolChoice) -> Value {
    match c {
        ToolChoice::Auto => json!("auto"),
        ToolChoice::None => json!("none"),
        ToolChoice::Required => json!("required"),
        ToolChoice::Tool { name } => {
            json!({"type": "function", "function": {"name": name}})
        }
        ToolChoice::Raw(v) => v.clone(),
    }
}

/// 提取 content 的纯文本（system/单文本块）。
fn content_text(content: Option<&Value>) -> Option<String> {
    match content {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Array(arr)) => {
            let mut b = String::new();
            for p in arr {
                if let Some(t) = p.get("text").and_then(|x| x.as_str()) {
                    b.push_str(t);
                }
            }
            Some(b)
        }
        _ => None,
    }
}

/// 解码消息 content（字符串或 part 数组）。
fn decode_content(content: Option<&Value>) -> Vec<Part> {
    let Some(content) = content else { return Vec::new() };
    match content {
        Value::String(s) => vec![Part::Text { text: s.clone() }],
        Value::Array(arr) => {
            let mut parts = Vec::new();
            for p in arr {
                let ptype = p.get("type").and_then(|v| v.as_str()).unwrap_or("");
                match ptype {
                    "text" => {
                        if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                            parts.push(Part::Text { text: t.to_string() });
                        }
                    }
                    "image_url" => {
                        let img = p.get("image_url");
                        let (url, detail) = match img {
                            Some(Value::String(u)) => (u.to_string(), None),
                            Some(Value::Object(o)) => (
                                o.get("url").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                                o.get("detail").and_then(|v| v.as_str()).map(String::from),
                            ),
                            _ => (String::new(), None),
                        };
                        if !url.is_empty() {
                            let (url, media_type) = normalize_image_url(&url, None);
                            parts.push(Part::Image { url, media_type, detail });
                        }
                    }
                    _ => {}
                }
            }
            parts
        }
        _ => Vec::new(),
    }
}

/// 编码 content：全文本则合并为字符串，否则输出 part 数组。
fn encode_content(parts: &[Part]) -> Value {
    let all_text = parts.iter().all(|p| matches!(p, Part::Text { .. }));
    if all_text {
        let text: String = parts.iter().map(|p| match p {
            Part::Text { text } => text.as_str(),
            _ => "",
        }).collect();
        json!(text)
    } else {
        let arr: Vec<Value> = parts
            .iter()
            .map(|p| match p {
                Part::Text { text } => json!({"type": "text", "text": text}),
                Part::Image { url, media_type: _, detail } => {
                    let mut img = serde_json::Map::new();
                    img.insert("url".to_string(), json!(url));
                    if let Some(d) = detail {
                        img.insert("detail".to_string(), json!(d));
                    }
                    json!({"type": "image_url", "image_url": Value::Object(img)})
                }
                Part::ToolUse { id, name, input } => json!({
                    "type": "tool_use", "id": id, "name": name, "input": input
                }),
                Part::ToolResult { tool_use_id, parts, is_error } => json!({
                    "type": "tool_result",
                    "tool_use_id": tool_use_id,
                    "content": encode_content(parts),
                    "is_error": is_error
                }),
                Part::Thinking { text, signature } => {
                    let mut v = json!({"type": "thinking", "thinking": text});
                    if let Some(sig) = signature {
                        v["signature"] = json!(sig);
                    }
                    v
                }
            })
            .collect();
        json!(arr)
    }
}

/// 解析 Chat 非流式响应。
pub fn decode_response(body: &Value) -> Result<ResponseIR, TranslateError> {
    let choice = body
        .get("choices")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .ok_or_else(|| TranslateError::new("chat response has no choices"))?;
    let msg = choice.get("message").unwrap_or(choice);
    let parts = decode_content(Some(msg.get("content").unwrap_or(&Value::Null)));
    let tool_calls = decode_calls(msg.get("tool_calls"));
    let thinking_text = msg.get("reasoning_content").and_then(|v| v.as_str()).map(String::from);
    let finish = match choice.get("finish_reason").and_then(|v| v.as_str()) {
        Some(s) => FinishReason::from_openai(s),
        None => FinishReason::Stop,
    };

    let usage = decode_usage(body.get("usage"));
    Ok(ResponseIR {
        id: body.get("id").and_then(|v| v.as_str()).map(String::from),
        model: body.get("model").and_then(|v| v.as_str()).map(String::from),
        text: Part::text_of(&parts),
        parts,
        tool_calls,
        thinking_text,
        finish,
        stop_sequence: None,
        usage,
    })
}

/// 编码 Chat 非流式响应。
pub fn encode_response(ir: &ResponseIR) -> Result<Value, TranslateError> {
    let mut message = serde_json::Map::new();
    message.insert("content".to_string(), encode_content(&ir.parts));
    if let Some(think) = &ir.thinking_text {
        message.insert("reasoning_content".to_string(), json!(think));
    }
    if !ir.tool_calls.is_empty() {
        let calls: Vec<Value> = ir.tool_calls.iter().map(encode_call).collect();
        message.insert("tool_calls".to_string(), json!(calls));
    }
    let choice = json!({
        "index": 0,
        "message": Value::Object(message),
        "finish_reason": ir.finish.to_openai(),
    });
    let mut out = serde_json::Map::new();
    if let Some(id) = &ir.id {
        out.insert("id".to_string(), json!(id));
    }
    if let Some(model) = &ir.model {
        out.insert("model".to_string(), json!(model));
    }
    out.insert("object".to_string(), json!("chat.completion"));
    out.insert("choices".to_string(), json!([choice]));
    let usage = encode_usage(&ir.usage);
    if let Some(u) = usage {
        out.insert("usage".to_string(), u);
    }
    Ok(Value::Object(out))
}

fn decode_usage(raw: Option<&Value>) -> UsageIR {
    let Some(u) = raw.and_then(|v| v.as_object()) else { return UsageIR::default() };
    let cached = u
        .get("prompt_tokens_details")
        .and_then(|v| v.as_object())
        .and_then(|d| d.get("cached_tokens"))
        .and_then(|v| v.as_u64());
    let reasoning = u
        .get("completion_tokens_details")
        .and_then(|v| v.as_object())
        .and_then(|d| d.get("reasoning_tokens"))
        .and_then(|v| v.as_u64());
    UsageIR {
        prompt_tokens: u.get("prompt_tokens").and_then(|v| v.as_u64()),
        completion_tokens: u.get("completion_tokens").and_then(|v| v.as_u64()),
        total_tokens: u.get("total_tokens").and_then(|v| v.as_u64()),
        cached_tokens: cached,
        cache_read: cached,
        cache_creation: None,
        reasoning_tokens: reasoning,
    }
}

pub(crate) fn encode_usage(u: &UsageIR) -> Option<Value> {
    if u.prompt_tokens.is_none() && u.completion_tokens.is_none() && u.total_tokens.is_none() {
        return None;
    }
    let mut out = serde_json::Map::new();
    if let Some(p) = u.prompt_tokens {
        out.insert("prompt_tokens".to_string(), json!(p));
    }
    if let Some(c) = u.completion_tokens {
        out.insert("completion_tokens".to_string(), json!(c));
    }
    if let Some(t) = u.total_tokens {
        out.insert("total_tokens".to_string(), json!(t));
    }
    let cached = u.cached_tokens.or(u.cache_read);
    if cached.is_some() {
        let mut details = serde_json::Map::new();
        if let Some(c) = cached {
            details.insert("cached_tokens".to_string(), json!(c));
        }
        out.insert("prompt_tokens_details".to_string(), Value::Object(details));
    }
    if u.reasoning_tokens.is_some() {
        let mut details = serde_json::Map::new();
        if let Some(r) = u.reasoning_tokens {
            details.insert("reasoning_tokens".to_string(), json!(r));
        }
        out.insert("completion_tokens_details".to_string(), Value::Object(details));
    }
    Some(Value::Object(out))
}
