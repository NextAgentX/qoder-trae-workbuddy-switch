//! Anthropic Messages 协议请求/响应编解码。
//!
//! 对照上游 Magpie：`internal/gateway/anthropic.go`、`anthropic_shapes.go`、
//! `textcalls_anthropic.go`、`internal/gateway/maxoutput.go`（`defaultMaxTokens = 16384`）。

use serde_json::{json, Value};
use super::common::{as_string_list, non_null, parse_data_url, top_str};
use super::ir::{
    CallIR, FinishReason, MessageIR, Part, RequestIR, ResponseIR, ThinkingIR, ToolChoice, ToolSpec,
    TranslateError, UsageIR,
};

/// 上游缺省 `max_tokens`（`maxoutput.go: defaultMaxTokens`）。
pub const DEFAULT_MAX_TOKENS: u64 = 16384;

/// 解析 Anthropic 请求体为 IR。
pub fn decode_request(body: &Value) -> Result<RequestIR, TranslateError> {
    let obj = body.as_object().ok_or_else(|| TranslateError::new("anthropic body is not an object"))?;
    let mut ir = RequestIR::default();
    ir.model = top_str(obj, "model");
    ir.max_tokens = obj.get("max_tokens").and_then(|v| v.as_u64());
    ir.temperature = obj.get("temperature").and_then(|v| v.as_f64());
    ir.top_p = obj.get("top_p").and_then(|v| v.as_f64());
    if let Some(stop) = obj.get("stop_sequences") {
        ir.stop = as_string_list(stop);
    }

    // system：字符串或 text blocks 数组。
    if let Some(sys) = obj.get("system") {
        match sys {
            Value::String(s) => {
                if !s.trim().is_empty() {
                    ir.system.push(s.clone());
                }
            }
            Value::Array(arr) => {
                for b in arr {
                    if let Some(t) = b.get("text").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            ir.system.push(t.to_string());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // thinking：开启状态与预算。
    if let Some(thinking) = obj.get("thinking").and_then(|v| v.as_object()) {
        let ttype = thinking.get("type").and_then(|v| v.as_str()).unwrap_or("enabled");
        let budget = thinking.get("budget_tokens").and_then(|v| v.as_u64());
        if ttype == "disabled" {
            ir.thinking = Some(ThinkingIR { enabled: false, budget_tokens: None });
        } else {
            ir.thinking = Some(ThinkingIR { enabled: true, budget_tokens: budget });
            if let Some(b) = budget {
                ir.effort = Some(super::effort::effort_of_budget(b).to_string());
            }
        }
    }

    let consumed = [
        "model", "max_tokens", "temperature", "top_p", "stop_sequences", "system", "messages",
        "tools", "tool_choice", "thinking", "stream", "metadata",
    ];
    for (k, v) in obj {
        if !consumed.contains(&k.as_str()) {
            ir.extra.insert(k.clone(), v.clone());
        }
    }

    if let Some(tools) = obj.get("tools").and_then(|v| v.as_array()) {
        for t in tools {
            if let Some(o) = t.as_object() {
                let parameters = non_null(o.get("input_schema").cloned().unwrap_or(Value::Null));
                ir.tools.push(ToolSpec {
                    kind: "function".to_string(),
                    name: o.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                    description: o.get("description").and_then(|v| v.as_str()).map(String::from),
                    parameters,
                    strict: None,
                    raw: None,
                });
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
            let parts = decode_blocks(m.get("content"));
            match role {
                "assistant" => ir.messages.push(MessageIR::assistant(parts, Vec::new())),
                "tool" => {
                    ir.messages.push(MessageIR {
                        role: "tool".to_string(),
                        parts,
                        tool_call_id: None,
                        name: None,
                        reasoning: None,
                        is_error: false,
                        tool_calls: Vec::new(),
                    });
                }
                _ => ir.messages.push(MessageIR::user(parts)),
            }
        }
    }
    Ok(ir)
}

/// 把 IR 编码为 Anthropic 请求体。
pub fn encode_request(ir: &RequestIR) -> Result<Value, TranslateError> {
    let mut out = serde_json::Map::new();
    if let Some(model) = &ir.model {
        out.insert("model".to_string(), json!(model));
    }
    out.insert("max_tokens".to_string(), json!(ir.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS)));
    if let Some(t) = ir.temperature {
        out.insert("temperature".to_string(), json!(t));
    }
    if let Some(t) = ir.top_p {
        out.insert("top_p".to_string(), json!(t));
    }
    if !ir.stop.is_empty() {
        out.insert("stop_sequences".to_string(), json!(ir.stop));
    }
    if !ir.system.is_empty() {
        out.insert("system".to_string(), json!(ir.system.join("\n\n")));
    }

    // thinking：开启时写 budget_tokens（按 effort 预算表）。显式关闭则不开启。
    let explicit_disabled = ir.thinking.as_ref().map(|t| !t.enabled).unwrap_or(false);
    let think_enabled = !explicit_disabled
        && (ir.thinking.as_ref().map(|t| t.enabled).unwrap_or(false) || ir.effort.is_some());
    if think_enabled {
        let budget = ir
            .thinking
            .as_ref()
            .and_then(|t| t.budget_tokens)
            .unwrap_or_else(|| {
                super::effort::budget_of(ir.effort.as_deref().unwrap_or("medium"))
            });
        out.insert(
            "thinking".to_string(),
            json!({"type": "enabled", "budget_tokens": budget}),
        );
    }

    if !ir.tools.is_empty() {
        let tools: Vec<Value> = ir
            .tools
            .iter()
            .map(|s| {
                let mut o = serde_json::Map::new();
                o.insert("name".to_string(), json!(s.name));
                if let Some(d) = &s.description {
                    o.insert("description".to_string(), json!(d));
                }
                if let Some(p) = &s.parameters {
                    o.insert("input_schema".to_string(), p.clone());
                }
                Value::Object(o)
            })
            .collect();
        out.insert("tools".to_string(), json!(tools));
        out.insert("tool_choice".to_string(), encode_choice(&ir.tool_choice));
    }

    let messages = encode_messages(&ir.messages);
    out.insert("messages".to_string(), json!(messages));

    for (k, v) in &ir.extra {
        out.insert(k.clone(), v.clone());
    }
    Ok(Value::Object(out))
}

/// 编码消息：连续的 tool 结果合并进同一个 user 消息的 tool_result 块（保持角色交替）。
fn encode_messages(messages: &[MessageIR]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut i = 0;
    while i < messages.len() {
        let m = &messages[i];
        if m.role == "tool" {
            let mut results: Vec<Value> = Vec::new();
            while i < messages.len() && messages[i].role == "tool" {
                for p in &messages[i].parts {
                    if let Part::ToolResult { tool_use_id, parts, is_error } = p {
                        results.push(json!({
                            "type": "tool_result",
                            "tool_use_id": tool_use_id,
                            "content": encode_content_blocks(parts),
                            "is_error": is_error
                        }));
                    } else {
                        results.push(json!({
                            "type": "tool_result",
                            "tool_use_id": messages[i].tool_call_id.clone().unwrap_or_default(),
                            "content": encode_content_blocks(&[p.clone()]),
                            "is_error": messages[i].is_error
                        }));
                    }
                }
                i += 1;
            }
            out.push(json!({"role": "user", "content": Value::Array(results)}));
        } else {
            let blocks = encode_assistant_or_user(m);
            out.push(json!({"role": m.role, "content": Value::Array(blocks)}));
            i += 1;
        }
    }
    out
}

fn encode_assistant_or_user(m: &MessageIR) -> Vec<Value> {
    let mut blocks: Vec<Value> = Vec::new();
    if m.role == "assistant" {
        if let Some(think) = &m.reasoning {
            blocks.push(json!({"type": "thinking", "thinking": think}));
        }
        for c in &m.tool_calls {
            blocks.push(json!({
                "type": "tool_use",
                "id": c.id,
                "name": c.name,
                "input": parse_args(&c.arguments)
            }));
        }
    }
    for p in &m.parts {
        match p {
            Part::Text { text } => blocks.push(json!({"type": "text", "text": text})),
            Part::Image { url, media_type, detail: _ } => {
                blocks.push(image_block(url, media_type));
            }
            Part::ToolUse { id, name, input } => blocks.push(json!({
                "type": "tool_use", "id": id, "name": name, "input": input
            })),
            Part::ToolResult { tool_use_id, parts, is_error } => blocks.push(json!({
                "type": "tool_result",
                "tool_use_id": tool_use_id,
                "content": encode_content_blocks(parts),
                "is_error": is_error
            })),
            Part::Thinking { text, signature } => {
                let mut b = json!({"type": "thinking", "thinking": text});
                if let Some(sig) = signature {
                    b["signature"] = json!(sig);
                }
                blocks.push(b);
            }
        }
    }
    blocks
}

fn image_block(url: &str, media_type: &Option<String>) -> Value {
    if let Some((mime, data)) = parse_data_url(url) {
        json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": mime.or_else(|| media_type.clone()).unwrap_or_else(|| "application/octet-stream".to_string()),
                "data": data
            }
        })
    } else {
        json!({"type": "image", "source": {"type": "url", "url": url}})
    }
}

fn encode_content_blocks(parts: &[Part]) -> Value {
    if parts.len() == 1 {
        match &parts[0] {
            Part::Text { text } => return json!(text),
            _ => {}
        }
    }
    Value::Array(
        parts
            .iter()
            .map(|p| match p {
                Part::Text { text } => json!({"type": "text", "text": text}),
                Part::Image { url, media_type, detail: _ } => image_block(url, media_type),
                Part::ToolUse { id, name, input } => {
                    json!({"type": "tool_use", "id": id, "name": name, "input": input})
                }
                Part::ToolResult { tool_use_id, parts, is_error } => json!({
                    "type": "tool_result",
                    "tool_use_id": tool_use_id,
                    "content": encode_content_blocks(parts),
                    "is_error": is_error
                }),
                Part::Thinking { text, signature } => {
                    let mut b = json!({"type": "thinking", "thinking": text});
                    if let Some(sig) = signature {
                        b["signature"] = json!(sig);
                    }
                    b
                }
            })
            .collect(),
    )
}

fn decode_blocks(content: Option<&Value>) -> Vec<Part> {
    let Some(content) = content else { return Vec::new() };
    match content {
        Value::String(s) => vec![Part::Text { text: s.clone() }],
        Value::Array(arr) => {
            let mut parts = Vec::new();
            for b in arr {
                let btype = b.get("type").and_then(|v| v.as_str()).unwrap_or("");
                match btype {
                    "text" => {
                        if let Some(t) = b.get("text").and_then(|v| v.as_str()) {
                            parts.push(Part::Text { text: t.to_string() });
                        }
                    }
                    "image" => {
                        if let Some(src) = b.get("source").and_then(|v| v.as_object()) {
                            let stype = src.get("type").and_then(|v| v.as_str()).unwrap_or("base64");
                            let (url, media_type) = if stype == "url" {
                                (
                                    src.get("url").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                                    None,
                                )
                            } else {
                                let mime = src
                                    .get("media_type")
                                    .and_then(|v| v.as_str())
                                    .map(String::from);
                                let data = src.get("data").and_then(|v| v.as_str()).unwrap_or_default();
                                let url = match &mime {
                                    Some(m) => format!("data:{};base64,{}", m, data),
                                    None => format!("data:;base64,{}", data),
                                };
                                (url, mime)
                            };
                            if !url.is_empty() {
                                parts.push(Part::Image { url, media_type, detail: None });
                            }
                        }
                    }
                    "tool_use" => {
                        let id = b.get("id").and_then(|v| v.as_str()).unwrap_or_default();
                        let name = b.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                        let input = b.get("input").cloned().unwrap_or(Value::Null);
                        parts.push(Part::ToolUse { id: id.to_string(), name: name.to_string(), input });
                    }
                    "tool_result" => {
                        let tool_use_id = b
                            .get("tool_use_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default();
                        let inner = decode_blocks(b.get("content"));
                        let is_error = b.get("is_error").and_then(|v| v.as_bool()).unwrap_or(false);
                        parts.push(Part::ToolResult {
                            tool_use_id: tool_use_id.to_string(),
                            parts: inner,
                            is_error,
                        });
                    }
                    "thinking" => {
                        let text = b.get("thinking").and_then(|v| v.as_str()).unwrap_or_default();
                        let signature = b.get("signature").and_then(|v| v.as_str()).map(String::from);
                        parts.push(Part::Thinking { text: text.to_string(), signature });
                    }
                    _ => {}
                }
            }
            parts
        }
        _ => Vec::new(),
    }
}

fn decode_choice(v: &Value) -> ToolChoice {
    let Some(o) = v.as_object() else { return ToolChoice::Raw(v.clone()) };
    match o.get("type").and_then(|x| x.as_str()).unwrap_or("") {
        "auto" => ToolChoice::Auto,
        "any" | "required" => ToolChoice::Required,
        "tool" => {
            if let Some(name) = o.get("name").and_then(|x| x.as_str()) {
                ToolChoice::Tool { name: name.to_string() }
            } else {
                ToolChoice::Raw(v.clone())
            }
        }
        _ => ToolChoice::Raw(v.clone()),
    }
}

fn encode_choice(c: &ToolChoice) -> Value {
    match c {
        ToolChoice::Auto => json!({"type": "auto"}),
        ToolChoice::None => json!({"type": "none"}),
        ToolChoice::Required => json!({"type": "any"}),
        ToolChoice::Tool { name } => json!({"type": "tool", "name": name}),
        ToolChoice::Raw(v) => v.clone(),
    }
}

fn parse_args(args: &str) -> Value {
    serde_json::from_str(args).unwrap_or(Value::Object(serde_json::Map::new()))
}

/// 解析 Anthropic 非流式响应。
pub fn decode_response(body: &Value) -> Result<ResponseIR, TranslateError> {
    let blocks = decode_blocks(body.get("content"));
    let mut tool_calls: Vec<CallIR> = Vec::new();
    let mut thinking_text: Option<String> = None;
    let mut text = String::new();
    for p in &blocks {
        match p {
            Part::Text { text: t } => text.push_str(t),
            Part::ToolUse { id, name, input } => tool_calls.push(CallIR {
                id: id.clone(),
                name: name.clone(),
                arguments: serde_json::to_string(input).unwrap_or_default(),
            }),
            Part::Thinking { text: t, .. } => thinking_text = Some(t.clone()),
            _ => {}
        }
    }
    let finish = match body.get("stop_reason").and_then(|v| v.as_str()) {
        Some(s) => FinishReason::from_anthropic(s),
        None => FinishReason::Stop,
    };
    let stop_sequence = body.get("stop_sequence").and_then(|v| v.as_str()).map(String::from);
    let usage = decode_usage(body.get("usage"));
    Ok(ResponseIR {
        id: body.get("id").and_then(|v| v.as_str()).map(String::from),
        model: body.get("model").and_then(|v| v.as_str()).map(String::from),
        text,
        parts: blocks,
        tool_calls,
        thinking_text,
        finish,
        stop_sequence,
        usage,
    })
}

/// 编码 Anthropic 非流式响应。
pub fn encode_response(ir: &ResponseIR) -> Result<Value, TranslateError> {
    let mut blocks: Vec<Value> = Vec::new();
    if let Some(think) = &ir.thinking_text {
        blocks.push(json!({"type": "thinking", "thinking": think}));
    }
    for c in &ir.tool_calls {
        blocks.push(json!({
            "type": "tool_use",
            "id": c.id,
            "name": c.name,
            "input": parse_args(&c.arguments)
        }));
    }
    for p in &ir.parts {
        if let Part::Text { text } = p {
            blocks.push(json!({"type": "text", "text": text}));
        }
    }
    let mut out = serde_json::Map::new();
    if let Some(id) = &ir.id {
        out.insert("id".to_string(), json!(id));
    }
    if let Some(model) = &ir.model {
        out.insert("model".to_string(), json!(model));
    }
    out.insert("type".to_string(), json!("message"));
    out.insert("content".to_string(), json!(blocks));
    out.insert("stop_reason".to_string(), json!(ir.finish.to_anthropic()));
    if let Some(seq) = &ir.stop_sequence {
        out.insert("stop_sequence".to_string(), json!(seq));
    }
    if let Some(u) = encode_usage(&ir.usage) {
        out.insert("usage".to_string(), u);
    }
    Ok(Value::Object(out))
}

fn decode_usage(raw: Option<&Value>) -> UsageIR {
    let Some(u) = raw.and_then(|v| v.as_object()) else { return UsageIR::default() };
    let cache_read = u.get("cache_read_input_tokens").and_then(|v| v.as_u64());
    UsageIR {
        prompt_tokens: u.get("input_tokens").and_then(|v| v.as_u64()),
        completion_tokens: u.get("output_tokens").and_then(|v| v.as_u64()),
        total_tokens: None,
        cached_tokens: cache_read,
        cache_read,
        cache_creation: u.get("cache_creation_input_tokens").and_then(|v| v.as_u64()),
        reasoning_tokens: None,
    }
}

fn encode_usage(u: &UsageIR) -> Option<Value> {
    if u.prompt_tokens.is_none() && u.completion_tokens.is_none() {
        return None;
    }
    let mut out = serde_json::Map::new();
    if let Some(p) = u.prompt_tokens {
        out.insert("input_tokens".to_string(), json!(p));
    }
    if let Some(c) = u.completion_tokens {
        out.insert("output_tokens".to_string(), json!(c));
    }
    if let Some(r) = u.cache_read.or(u.cached_tokens) {
        out.insert("cache_read_input_tokens".to_string(), json!(r));
    }
    if let Some(c) = u.cache_creation {
        out.insert("cache_creation_input_tokens".to_string(), json!(c));
    }
    Some(Value::Object(out))
}
