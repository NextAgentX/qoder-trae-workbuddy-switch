//! OpenAI Responses 协议请求/响应编解码。
//!
//! 对照上游 Magpie：`internal/gateway/chat_responses_body.go`（`rcMessages`/`rcTools`/
//! `rcChoice`/`rcFormat`）、`responses_items.go`、`responses_end.go`。

use serde_json::{json, Value};
use super::common::{non_null, top_str};
use super::ir::{
    CallIR, FinishReason, MessageIR, Part, RequestIR, ResponseIR, ToolChoice, ToolSpec, TranslateError,
    UsageIR,
};

/// 解析 Responses 请求体为 IR。
pub fn decode_request(body: &Value) -> Result<RequestIR, TranslateError> {
    let obj = body.as_object().ok_or_else(|| TranslateError::new("responses body is not an object"))?;
    let mut ir = RequestIR::default();
    ir.model = top_str(obj, "model");
    ir.max_tokens = obj.get("max_output_tokens").and_then(|v| v.as_u64());

    if let Some(instructions) = obj.get("instructions").and_then(|v| v.as_str()) {
        if !instructions.trim().is_empty() {
            ir.system.push(instructions.to_string());
        }
    }

    if let Some(reasoning) = obj.get("reasoning").and_then(|v| v.as_object()) {
        if let Some(effort) = reasoning.get("effort").and_then(|v| v.as_str()) {
            if let Some(n) = super::effort::normalize_responses(effort) {
                ir.effort = Some(n);
            }
        }
    }
    if let Some(text) = obj.get("text").and_then(|v| v.as_object()) {
        if let Some(fmt) = text.get("format") {
            ir.response_format = Some(decode_format(fmt));
        }
    } else if let Some(fmt) = obj.get("response_format") {
        ir.response_format = Some(fmt.clone());
    }

    let consumed = [
        "model", "instructions", "input", "tools", "tool_choice", "reasoning", "text",
        "max_output_tokens", "store", "include", "stream", "previous_response_id", "conversation",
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

    if let Some(input) = obj.get("input") {
        decode_input(input, &mut ir)?;
    }
    Ok(ir)
}

fn decode_input(input: &Value, ir: &mut RequestIR) -> Result<(), TranslateError> {
    if let Some(s) = input.as_str() {
        ir.messages.push(MessageIR::user(vec![Part::Text { text: s.to_string() }]));
        return Ok(());
    }
    let Some(items) = input.as_array() else {
        return Err(TranslateError::new("input is neither text nor a list of items"));
    };
    let mut pending_reasoning: Option<String> = None;
    for (idx, it) in items.iter().enumerate() {
        let mut typ = it.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let role = it.get("role").and_then(|v| v.as_str()).unwrap_or("");
        if typ.is_empty() && !role.is_empty() {
            typ = "message";
        }
        match typ {
            "message" => {
                let parts = decode_input_content(it.get("content"));
                let role = if role.is_empty() { "user" } else { role };
                match role {
                    "assistant" => {
                        let reasoning = pending_reasoning.take();
                        ir.messages.push(MessageIR {
                            role: "assistant".to_string(),
                            parts,
 reasoning: None,
                            tool_calls: Vec::new(),
                            tool_call_id: None,
                            name: None,
                            is_error: false,
                        });
                        if let Some(r) = reasoning {
                            ir.messages.last_mut().unwrap().reasoning = Some(r);
                        }
                    }
                    "system" | "developer" => {
                        let text = Part::text_of(&parts);
                        if !text.is_empty() {
                            ir.system.push(text);
                        }
                    }
                    _ => ir.messages.push(MessageIR::user(parts)),
                }
            }
            "function_call" | "custom_tool_call" => {
                let call_id = it
                    .get("call_id")
                    .and_then(|v| v.as_str())
                    .or_else(|| it.get("id").and_then(|v| v.as_str()))
                    .unwrap_or_default();
                let name = it.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                let arguments = if typ == "custom_tool_call" {
                    let inner = it.get("input").and_then(|v| v.as_str()).unwrap_or_default();
                    serde_json::to_string(&json!({"input": inner})).unwrap_or_default()
                } else {
                    it.get("arguments").and_then(|v| v.as_str()).unwrap_or_default().to_string()
                };
                let calls = vec![CallIR { id: call_id.to_string(), name: name.to_string(), arguments }];
                let mut msg = MessageIR::assistant(Vec::new(), calls);
                msg.reasoning = pending_reasoning.take();
                ir.messages.push(msg);
            }
            "function_call_output" | "custom_tool_call_output" => {
                pending_reasoning = None;
                let call_id = it.get("call_id").and_then(|v| v.as_str()).unwrap_or_default();
                let output = it.get("output").cloned().unwrap_or(Value::Null);
                let parts = match output {
                    Value::String(s) => vec![Part::Text { text: s }],
                    other => decode_input_content(Some(&other)),
                };
                ir.messages.push(MessageIR {
                    role: "tool".to_string(),
                    parts,
                    tool_call_id: Some(call_id.to_string()),
                    name: None,
                    reasoning: None,
                    is_error: false,
                    tool_calls: Vec::new(),
                });
            }
            "reasoning" => {
                let mut text = content_text(it.get("content"));
                if text.is_empty() {
                    let summary: Vec<String> = it
                        .get("summary")
                        .and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|p| p.get("text").and_then(|x| x.as_str()).map(String::from))
                                .collect()
                        })
                        .unwrap_or_default();
                    text = summary.join("\n\n");
                }
                if !text.is_empty() {
                    pending_reasoning = Some(text);
                }
            }
            other => {
                return Err(TranslateError::new(format!(
                    "input[{idx}] is a {other:?} item, which responses can't carry in this kernel"
                )));
            }
        }
    }
    let _ = pending_reasoning;
    Ok(())
}

fn decode_input_content(content: Option<&Value>) -> Vec<Part> {
    let Some(content) = content else { return Vec::new() };
    match content {
        Value::String(s) => vec![Part::Text { text: s.clone() }],
        Value::Array(arr) => {
            let mut parts = Vec::new();
            for p in arr {
                match p.get("type").and_then(|v| v.as_str()).unwrap_or("text") {
                    "input_text" | "output_text" | "text" => {
                        if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                            parts.push(Part::Text { text: t.to_string() });
                        }
                    }
                    "input_image" => {
                        let img = p.get("image_url").or_else(|| p.get("image"));
                        let url = match img {
                            Some(Value::String(u)) => u.to_string(),
                            Some(Value::Object(o)) => {
                                o.get("url").and_then(|v| v.as_str()).unwrap_or_default().to_string()
                            }
                            _ => String::new(),
                        };
                        if !url.is_empty() {
                            parts.push(Part::Image { url, media_type: None, detail: None });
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

fn content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(arr)) => {
            let mut b = String::new();
            for p in arr {
                if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                    b.push_str(t);
                }
            }
            b
        }
        _ => String::new(),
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
        Some(ToolSpec {
            kind: "function".to_string(),
            name: f.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
            description: f.get("description").and_then(|v| v.as_str()).map(String::from),
            parameters: non_null(f.get("parameters").cloned().unwrap_or(Value::Null)),
            strict: f.get("strict").and_then(|v| v.as_bool()),
            raw: None,
        })
    } else {
        Some(ToolSpec {
            kind: "function".to_string(),
            name: top_str(obj, "name").unwrap_or_default(),
            description: top_str(obj, "description"),
            parameters: non_null(obj.get("parameters").cloned().unwrap_or(Value::Null)),
            strict: obj.get("strict").and_then(|v| v.as_bool()),
            raw: None,
        })
    }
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
            if let Some(name) = o.get("name").and_then(|x| x.as_str()) {
                return ToolChoice::Tool { name: name.to_string() };
            }
        }
        return ToolChoice::Raw(v.clone());
    }
    ToolChoice::Raw(v.clone())
}

/// 把 IR 编码为 Responses 请求体。
pub fn encode_request(ir: &RequestIR) -> Result<Value, TranslateError> {
    let mut out = serde_json::Map::new();
    if let Some(model) = &ir.model {
        out.insert("model".to_string(), json!(model));
    }
    if !ir.system.is_empty() {
        out.insert("instructions".to_string(), json!(ir.system.join("\n\n")));
    }
    if let Some(max) = ir.max_tokens {
        out.insert("max_output_tokens".to_string(), json!(max));
    }

    let mut input: Vec<Value> = Vec::new();
    for m in &ir.messages {
        match m.role.as_str() {
            "assistant" => {
                for c in &m.tool_calls {
                    input.push(json!({
                        "type": "function_call",
                        "call_id": c.id,
                        "name": c.name,
                        "arguments": c.arguments
                    }));
                }
                let text = Part::text_of(&m.parts);
                if !text.is_empty() {
                    let reasoning = m.reasoning.clone().unwrap_or_default();
                    if !reasoning.is_empty() {
                        input.push(json!({
                            "type": "reasoning",
                            "summary": [{"type": "summary_text", "text": reasoning}]
                        }));
                    }
                    input.push(json!({
                        "type": "message",
                        "role": "assistant",
                        "content": [{"type": "output_text", "text": text}]
                    }));
                }
            }
            "tool" => {
                let output = match m.parts.len() {
                    1 => match &m.parts[0] {
                        Part::Text { text } => Value::String(text.clone()),
                        other => serde_json::to_value(other).unwrap_or(Value::Null),
                    },
                    _ => serde_json::to_value(&m.parts).unwrap_or(Value::Null),
                };
                input.push(json!({
                    "type": "function_call_output",
                    "call_id": m.tool_call_id.clone().unwrap_or_default(),
                    "output": output
                }));
            }
            _ => {
                let content: Vec<Value> = m
                    .parts
                    .iter()
                    .map(|p| match p {
                        Part::Text { text } => json!({"type": "input_text", "text": text}),
                        Part::Image { url, .. } => json!({"type": "input_image", "image_url": {"url": url}}),
                        other => serde_json::to_value(other).unwrap_or(Value::Null),
                    })
                    .collect();
                input.push(json!({"type": "message", "role": "user", "content": json!(content)}));
            }
        }
    }
    out.insert("input".to_string(), json!(input));

    if !ir.tools.is_empty() {
        let tools: Vec<Value> = ir.tools.iter().map(encode_tool).collect::<Result<_, _>>()?;
        out.insert("tools".to_string(), json!(tools));
        out.insert("tool_choice".to_string(), encode_choice(&ir.tool_choice));
    }

    if let Some(effort) = &ir.effort {
        out.insert("reasoning".to_string(), json!({"effort": effort}));
    }
    if let Some(fmt) = &ir.response_format {
        out.insert("text".to_string(), json!({"format": encode_format(fmt)}));
    }
    for (k, v) in &ir.extra {
        out.insert(k.clone(), v.clone());
    }
    Ok(Value::Object(out))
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

/// Responses `text.format` → OpenAI `response_format`（上游 `rcFormat` 反向）。
fn decode_format(fmt: &Value) -> Value {
    let Some(o) = fmt.as_object() else { return fmt.clone() };
    match o.get("type").and_then(|v| v.as_str()).unwrap_or("") {
        "json_object" => json!({"type": "json_object"}),
        "json_schema" => {
            let name = o.get("name").and_then(|v| v.as_str()).unwrap_or("response");
            let mut inner = serde_json::Map::new();
            inner.insert("name".to_string(), json!(name));
            if let Some(d) = o.get("description") {
                inner.insert("description".to_string(), d.clone());
            }
            if let Some(s) = o.get("schema") {
                inner.insert("schema".to_string(), s.clone());
            }
            if let Some(strict) = o.get("strict") {
                inner.insert("strict".to_string(), strict.clone());
            }
            json!({"type": "json_schema", "json_schema": Value::Object(inner)})
        }
        _ => fmt.clone(),
    }
}

fn encode_format(fmt: &Value) -> Value {
    let Some(o) = fmt.as_object() else { return fmt.clone() };
    match o.get("type").and_then(|v| v.as_str()).unwrap_or("") {
        "json_object" => json!({"type": "json_object"}),
        "json_schema" => {
            if let Some(inner) = o.get("json_schema").and_then(|v| v.as_object()) {
                let mut out = serde_json::Map::new();
                out.insert("type".to_string(), json!("json_schema"));
                if let Some(n) = inner.get("name") {
                    out.insert("name".to_string(), n.clone());
                }
                if let Some(d) = inner.get("description") {
                    out.insert("description".to_string(), d.clone());
                }
                if let Some(s) = inner.get("schema") {
                    out.insert("schema".to_string(), s.clone());
                }
                if let Some(strict) = inner.get("strict") {
                    out.insert("strict".to_string(), strict.clone());
                }
                return Value::Object(out);
            }
            fmt.clone()
        }
        _ => fmt.clone(),
    }
}

/// 解析 Responses 非流式响应。
pub fn decode_response(body: &Value) -> Result<ResponseIR, TranslateError> {
    let output = body.get("output").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let mut parts: Vec<Part> = Vec::new();
    let mut tool_calls: Vec<CallIR> = Vec::new();
    let mut thinking_text: Option<String> = None;
    for it in &output {
        match it.get("type").and_then(|v| v.as_str()).unwrap_or("") {
            "message" => {
                for p in decode_input_content(it.get("content")) {
                    parts.push(p);
                }
            }
            "function_call" | "custom_tool_call" => {
                let id = it.get("call_id").and_then(|v| v.as_str()).unwrap_or_default();
                let name = it.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                let arguments = it.get("arguments").and_then(|v| v.as_str()).unwrap_or_default();
                tool_calls.push(CallIR { id: id.to_string(), name: name.to_string(), arguments: arguments.to_string() });
            }
            "reasoning" => {
                let mut text = content_text(it.get("content"));
                if text.is_empty() {
                    let summary: Vec<String> = it
                        .get("summary")
                        .and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|p| p.get("text").and_then(|x| x.as_str()).map(String::from))
                                .collect()
                        })
                        .unwrap_or_default();
                    text = summary.join("\n\n");
                }
                if !text.is_empty() {
                    thinking_text = Some(text);
                }
            }
            _ => {}
        }
    }
    let text = Part::text_of(&parts);
    let finish = decode_status(body);
    let usage = decode_usage(body.get("usage"));
    Ok(ResponseIR {
        id: body.get("id").and_then(|v| v.as_str()).map(String::from),
        model: body.get("model").and_then(|v| v.as_str()).map(String::from),
        text,
        parts,
        tool_calls,
        thinking_text,
        finish,
        stop_sequence: None,
        usage,
    })
}

fn decode_status(body: &Value) -> FinishReason {
    let status = body.get("status").and_then(|v| v.as_str()).unwrap_or("completed");
    if status == "incomplete" {
        let reason = body
            .get("incomplete_details")
            .and_then(|v| v.get("reason"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        return match reason {
            "max_output_tokens" => FinishReason::Length,
            "content_filter" => FinishReason::ContentFilter,
            _ => FinishReason::Stop,
        };
    }
    FinishReason::Stop
}

/// 编码 Responses 非流式响应。
pub fn encode_response(ir: &ResponseIR) -> Result<Value, TranslateError> {
    let mut output: Vec<Value> = Vec::new();
    if let Some(think) = &ir.thinking_text {
        output.push(json!({
            "type": "reasoning",
            "summary": [{"type": "summary_text", "text": think}]
        }));
    }
    for c in &ir.tool_calls {
        output.push(json!({
            "type": "function_call",
            "call_id": c.id,
            "name": c.name,
            "arguments": c.arguments
        }));
    }
    if !ir.text.is_empty() || !ir.parts.is_empty() {
        let content: Vec<Value> = ir
            .parts
            .iter()
            .map(|p| match p {
                Part::Text { text } => json!({"type": "output_text", "text": text}),
                other => serde_json::to_value(other).unwrap_or(Value::Null),
            })
            .collect();
        output.push(json!({"type": "message", "role": "assistant", "content": json!(content)}));
    }
    let (status, incomplete) = match &ir.finish {
        FinishReason::Length => ("incomplete", Some(json!({"reason": "max_output_tokens"}))),
        FinishReason::ContentFilter => ("incomplete", Some(json!({"reason": "content_filter"}))),
        _ => ("completed", None),
    };
    let mut out = serde_json::Map::new();
    if let Some(id) = &ir.id {
        out.insert("id".to_string(), json!(id));
    }
    if let Some(model) = &ir.model {
        out.insert("model".to_string(), json!(model));
    }
    out.insert("status".to_string(), json!(status));
    out.insert("output".to_string(), json!(output));
    if let Some(details) = incomplete {
        out.insert("incomplete_details".to_string(), details);
    }
    if let Some(u) = encode_usage(&ir.usage) {
        out.insert("usage".to_string(), u);
    }
    Ok(Value::Object(out))
}

fn decode_usage(raw: Option<&Value>) -> UsageIR {
    let Some(u) = raw.and_then(|v| v.as_object()) else { return UsageIR::default() };
    let cached = u
        .get("input_tokens_details")
        .and_then(|v| v.as_object())
        .and_then(|d| d.get("cached_tokens"))
        .and_then(|v| v.as_u64());
    let reasoning = u
        .get("output_tokens_details")
        .and_then(|v| v.as_object())
        .and_then(|d| d.get("reasoning_tokens"))
        .and_then(|v| v.as_u64());
    UsageIR {
        prompt_tokens: u.get("input_tokens").and_then(|v| v.as_u64()),
        completion_tokens: u.get("output_tokens").and_then(|v| v.as_u64()),
        total_tokens: u.get("total_tokens").and_then(|v| v.as_u64()),
        cached_tokens: cached,
        cache_read: cached,
        cache_creation: None,
        reasoning_tokens: reasoning,
    }
}

pub(crate) fn encode_usage(u: &UsageIR) -> Option<Value> {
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
    if let Some(t) = u.total_tokens {
        out.insert("total_tokens".to_string(), json!(t));
    }
    let cached = u.cached_tokens.or(u.cache_read);
    if cached.is_some() {
        let mut d = serde_json::Map::new();
        if let Some(c) = cached {
            d.insert("cached_tokens".to_string(), json!(c));
        }
        out.insert("input_tokens_details".to_string(), Value::Object(d));
    }
    if u.reasoning_tokens.is_some() {
        let mut d = serde_json::Map::new();
        if let Some(r) = u.reasoning_tokens {
            d.insert("reasoning_tokens".to_string(), json!(r));
        }
        out.insert("output_tokens_details".to_string(), Value::Object(d));
    }
    Some(Value::Object(out))
}

#[allow(dead_code)]
fn _keep_list(_: &[String]) {}
