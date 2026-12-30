//! Google Gemini GenerateContent 协议请求/响应编解码。
//!
//! 对照上游 Magpie：`internal/gateway/gemini.go`、`gemini_parts.go`、
//! `gemini_schema.go`、`gemini_level_body.go`。

use serde_json::{json, Value};
use super::common::{as_string_list, non_null, parse_data_url, top_str};
use super::ir::{
    CallIR, FinishReason, MessageIR, Part, RequestIR, ResponseIR, ToolChoice, ToolSpec, TranslateError,
    UsageIR,
};
use super::schema::prepare_schema;

/// 解析 Gemini 请求体为 IR。
pub fn decode_request(body: &Value) -> Result<RequestIR, TranslateError> {
    let obj = body.as_object().ok_or_else(|| TranslateError::new("gemini body is not an object"))?;
    let mut ir = RequestIR::default();
    ir.model = top_str(obj, "model");

    if let Some(sys) = obj.get("systemInstruction") {
        if let Some(parts) = sys.get("parts").and_then(|v| v.as_array()) {
            for p in parts {
                if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                    if !t.trim().is_empty() {
                        ir.system.push(t.to_string());
                    }
                }
            }
        }
    }

    let mut gen = serde_json::Map::new();
    if let Some(gc) = obj.get("generationConfig").and_then(|v| v.as_object()) {
        gen = gc.clone();
        ir.max_tokens = gc.get("maxOutputTokens").and_then(|v| v.as_u64());
        ir.temperature = gc.get("temperature").and_then(|v| v.as_f64());
        ir.top_p = gc.get("topP").and_then(|v| v.as_f64());
        if let Some(stop) = gc.get("stopSequences") {
            ir.stop = as_string_list(stop);
        }
        if let Some(tc) = gc.get("thinkingConfig").and_then(|v| v.as_object()) {
            if let Some(level) = tc.get("thinkingLevel").and_then(|v| v.as_str()) {
                if let Some(n) = super::effort::normalize(level) {
                    ir.effort = Some(n);
                }
            } else if let Some(budget) = tc.get("thinkingBudget").and_then(|v| v.as_u64()) {
                ir.effort = Some(super::effort::effort_of_budget(budget).to_string());
            }
        }
        if gc.get("responseMimeType").is_some() || gc.get("responseSchema").is_some() {
            ir.response_format = Some(build_response_format(gc));
        }
    }

    let consumed = ["model", "systemInstruction", "contents", "tools", "toolConfig", "generationConfig", "stream"];
    for (k, v) in obj {
        if !consumed.contains(&k.as_str()) {
            ir.extra.insert(k.clone(), v.clone());
        }
    }

    if let Some(tools) = obj.get("tools").and_then(|v| v.as_array()) {
        for t in tools {
            if let Some(decls) = t.get("functionDeclarations").and_then(|v| v.as_array()) {
                for d in decls {
                    let d = match d.as_object() {
                        Some(o) => o,
                        None => continue,
                    };
                    let parameters = non_null(
                        d.get("parameters")
                            .or_else(|| d.get("parametersJsonSchema"))
                            .cloned()
                            .unwrap_or(Value::Null),
                    );
                    ir.tools.push(ToolSpec {
                        kind: "function".to_string(),
                        name: d.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                        description: d.get("description").and_then(|v| v.as_str()).map(String::from),
                        parameters,
                        strict: None,
                        raw: None,
                    });
                }
            }
        }
    }
    ir.tool_choice = decode_choice(obj.get("toolConfig"));

    if let Some(contents) = obj.get("contents").and_then(|v| v.as_array()) {
        for c in contents {
            let role = c.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            let parts = decode_parts(c.get("parts"));
            let is_tool = parts.iter().any(|p| matches!(p, Part::ToolResult { .. }));
            match role {
                "model" => ir.messages.push(MessageIR::assistant(parts, Vec::new())),
                "user" if is_tool => ir.messages.push(MessageIR {
                    role: "tool".to_string(),
                    parts,
                    tool_call_id: None,
                    name: None,
                    reasoning: None,
                    is_error: false,
                    tool_calls: Vec::new(),
                }),
                _ => ir.messages.push(MessageIR::user(parts)),
            }
        }
    }
    let _ = gen;
    Ok(ir)
}

/// 把 IR 编码为 Gemini 请求体。
pub fn encode_request(ir: &RequestIR) -> Result<Value, TranslateError> {
    let mut out = serde_json::Map::new();
    if let Some(model) = &ir.model {
        out.insert("model".to_string(), json!(model));
    }

    if !ir.system.is_empty() {
        out.insert(
            "systemInstruction".to_string(),
            json!({"parts": ir.system.iter().map(|s| json!({"text": s})).collect::<Vec<_>>()}),
        );
    }

    // contents：相邻同角色合并（Gemini 按 turn 组织）。
    let mut contents: Vec<Value> = Vec::new();
    let mut cur_role: Option<String> = None;
    let mut cur_parts: Vec<Value> = Vec::new();
    for m in &ir.messages {
        let role = gemini_role(m);
        let parts = if m.role == "tool" {
            encode_tool_response(m)
        } else {
            encode_message_parts(m)
        };
        if cur_role.as_deref() != Some(role.as_str()) {
            push_turn(&mut contents, &cur_role, &cur_parts);
            cur_role = Some(role);
            cur_parts = parts;
        } else {
            cur_parts.extend(parts);
        }
    }
    push_turn(&mut contents, &cur_role, &cur_parts);
    out.insert("contents".to_string(), json!(contents));

    if !ir.tools.is_empty() {
        let decls: Vec<Value> = ir
            .tools
            .iter()
            .map(|s| {
                let mut d = serde_json::Map::new();
                d.insert("name".to_string(), json!(s.name));
                if let Some(desc) = &s.description {
                    d.insert("description".to_string(), json!(desc));
                }
                if let Some(p) = &s.parameters {
                    d.insert("parameters".to_string(), prepare_schema(p.clone(), true));
                }
                Value::Object(d)
            })
            .collect();
        out.insert("tools".to_string(), json!([json!({"functionDeclarations": decls})]));
        out.insert("toolConfig".to_string(), encode_choice(&ir.tool_choice));
    }

    let mut gc = serde_json::Map::new();
    if let Some(max) = ir.max_tokens {
        gc.insert("maxOutputTokens".to_string(), json!(max));
    }
    if let Some(t) = ir.temperature {
        gc.insert("temperature".to_string(), json!(t));
    }
    if let Some(t) = ir.top_p {
        gc.insert("topP".to_string(), json!(t));
    }
    if !ir.stop.is_empty() {
        gc.insert("stopSequences".to_string(), json!(ir.stop));
    }
    if let Some(fmt) = &ir.response_format {
        if let Some(mime) = fmt.get("response_mime_type").and_then(|v| v.as_str()) {
            gc.insert("responseMimeType".to_string(), json!(mime));
        } else if fmt.get("type").and_then(|v| v.as_str()) == Some("json_object") {
            gc.insert("responseMimeType".to_string(), json!("application/json"));
        }
        if let Some(schema) = fmt.get("json_schema").and_then(|s| s.get("schema")) {
            gc.insert("responseSchema".to_string(), prepare_schema(schema.clone(), true));
        } else if let Some(schema) = fmt.get("schema") {
            gc.insert("responseSchema".to_string(), prepare_schema(schema.clone(), true));
        }
    }
    if let Some(effort) = &ir.effort {
        let mut tc = serde_json::Map::new();
        tc.insert("thinkingLevel".to_string(), json!(effort));
        gc.insert("thinkingConfig".to_string(), Value::Object(tc));
    }
    if !gc.is_empty() {
        out.insert("generationConfig".to_string(), Value::Object(gc));
    }

    for (k, v) in &ir.extra {
        out.insert(k.clone(), v.clone());
    }
    Ok(Value::Object(out))
}

fn push_turn(contents: &mut Vec<Value>, role: &Option<String>, parts: &[Value]) {
    if let Some(r) = role {
        if !parts.is_empty() {
            contents.push(json!({"role": r, "parts": json!(parts)}));
        }
    }
}

fn gemini_role(m: &MessageIR) -> String {
    match m.role.as_str() {
        "assistant" => "model".to_string(),
        "tool" => "user".to_string(),
        _ => "user".to_string(),
    }
}

fn decode_parts(raw: Option<&Value>) -> Vec<Part> {
    let Some(arr) = raw.and_then(|v| v.as_array()) else { return Vec::new() };
    let mut parts = Vec::new();
    for p in arr {
        if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
            parts.push(Part::Text { text: t.to_string() });
            continue;
        }
        if let Some(inline) = p.get("inlineData").and_then(|v| v.as_object()) {
            let data = inline.get("data").and_then(|v| v.as_str()).unwrap_or_default();
            let mime = inline.get("mimeType").and_then(|v| v.as_str()).map(String::from);
            let url = match &mime {
                Some(m) => format!("data:{};base64,{}", m, data),
                None => format!("data:;base64,{}", data),
            };
            parts.push(Part::Image { url, media_type: mime, detail: None });
            continue;
        }
        if let Some(file) = p.get("fileData").and_then(|v| v.as_object()) {
            let uri = file.get("fileUri").and_then(|v| v.as_str()).unwrap_or_default();
            let mime = file.get("mimeType").and_then(|v| v.as_str()).map(String::from);
            parts.push(Part::Image { url: uri.to_string(), media_type: mime, detail: None });
            continue;
        }
        if let Some(call) = p.get("functionCall").and_then(|v| v.as_object()) {
            let name = call.get("name").and_then(|v| v.as_str()).unwrap_or_default();
            let id = call.get("id").and_then(|v| v.as_str()).unwrap_or_default();
            let args = call.get("args").cloned().unwrap_or(Value::Null);
            parts.push(Part::ToolUse { id: id.to_string(), name: name.to_string(), input: args });
            continue;
        }
        if let Some(resp) = p.get("functionResponse").and_then(|v| v.as_object()) {
            let name = resp.get("name").and_then(|v| v.as_str()).unwrap_or_default();
            let id = resp.get("id").and_then(|v| v.as_str()).unwrap_or_default();
            let response = resp.get("response").cloned().unwrap_or(Value::Null);
            parts.push(Part::ToolResult {
                tool_use_id: id.to_string(),
                parts: vec![Part::Text { text: serde_json::to_string(&response).unwrap_or_default() }],
                is_error: response.get("error").is_some(),
            });
            let _ = name;
        }
    }
    parts
}

fn encode_message_parts(m: &MessageIR) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for c in &m.tool_calls {
        let args = serde_json::from_str::<Value>(&c.arguments).unwrap_or(Value::Null);
        let mut call = serde_json::Map::new();
        call.insert("name".to_string(), json!(c.name));
        call.insert("args".to_string(), args);
        if !c.id.is_empty() {
            call.insert("id".to_string(), json!(c.id));
        }
        out.push(json!({"functionCall": Value::Object(call)}));
    }
    for p in &m.parts {
        match p {
            Part::Text { text } => out.push(json!({"text": text})),
            Part::Image { url, media_type, detail: _ } => {
                if let Some((mime, data)) = parse_data_url(url) {
                    out.push(json!({
                        "inlineData": {
                            "data": data,
                            "mimeType": mime.or_else(|| media_type.clone()).unwrap_or_else(|| "application/octet-stream".to_string())
                        }
                    }));
                } else {
                    let mut fd = serde_json::Map::new();
                    fd.insert("fileUri".to_string(), json!(url));
                    if let Some(m) = media_type {
                        fd.insert("mimeType".to_string(), json!(m));
                    }
                    out.push(json!({"fileData": Value::Object(fd)}));
                }
            }
            Part::ToolUse { id, name, input } => {
                let mut call = serde_json::Map::new();
                call.insert("name".to_string(), json!(name));
                call.insert("args".to_string(), input.clone());
                if !id.is_empty() {
                    call.insert("id".to_string(), json!(id));
                }
                out.push(json!({"functionCall": Value::Object(call)}));
            }
            Part::ToolResult { tool_use_id, parts, is_error } => {
                let response = if parts.len() == 1 {
                    match &parts[0] {
                        Part::Text { text } => serde_json::from_str::<Value>(text).unwrap_or(json!({"output": text})),
                        other => json!({"output": serde_json::to_value(other).unwrap_or(Value::Null)}),
                    }
                } else {
                    json!({"output": Part::text_of(parts)})
                };
                let mut resp = serde_json::Map::new();
                resp.insert("name".to_string(), json!(tool_use_id_name(parts, tool_use_id)));
                resp.insert("response".to_string(), response);
                if !tool_use_id.is_empty() {
                    resp.insert("id".to_string(), json!(tool_use_id));
                }
                if *is_error {
                    resp.insert("is_error".to_string(), json!(true));
                }
                out.push(json!({"functionResponse": Value::Object(resp)}));
            }
            Part::Thinking { text, signature } => {
                let mut b = serde_json::Map::new();
                b.insert("text".to_string(), json!(text));
                if let Some(sig) = signature {
                    b.insert("thoughtSignature".to_string(), json!(sig));
                }
                out.push(Value::Object(b));
            }
        }
    }
    out
}

/// 工具结果消息 → Gemini `functionResponse` 块。
fn encode_tool_response(m: &MessageIR) -> Vec<Value> {
    let output = if m.parts.len() == 1 {
        match &m.parts[0] {
            Part::Text { text } => {
                serde_json::from_str::<Value>(text).unwrap_or_else(|_| json!({"output": text}))
            }
            other => json!({"output": serde_json::to_value(other).unwrap_or(Value::Null)}),
        }
    } else {
        json!({"output": Part::text_of(&m.parts)})
    };
    let mut resp = serde_json::Map::new();
    if let Some(id) = &m.tool_call_id {
        if !id.is_empty() {
            resp.insert("id".to_string(), json!(id));
        }
    }
    resp.insert("response".to_string(), output);
    vec![json!({"functionResponse": Value::Object(resp)})]
}

fn tool_use_id_name(parts: &[Part], fallback: &str) -> String {
    for p in parts {
        if let Part::ToolUse { name, .. } = p {
            return name.clone();
        }
    }
    fallback.to_string()
}

fn decode_choice(raw: Option<&Value>) -> ToolChoice {
    let Some(fc) = raw.and_then(|v| v.get("functionCallingConfig")) else { return ToolChoice::Auto };
    let Some(o) = fc.as_object() else { return ToolChoice::Auto };
    match o.get("mode").and_then(|v| v.as_str()).unwrap_or("AUTO") {
        "AUTO" => ToolChoice::Auto,
        "NONE" => ToolChoice::None,
        "ANY" => ToolChoice::Required,
        _ => ToolChoice::Raw(fc.clone()),
    }
}

fn encode_choice(c: &ToolChoice) -> Value {
    let mode = match c {
        ToolChoice::Auto => "AUTO",
        ToolChoice::None => "NONE",
        ToolChoice::Required => "ANY",
        ToolChoice::Tool { .. } => "ANY",
        ToolChoice::Raw(_) => "AUTO",
    };
    let mut fc = serde_json::Map::new();
    fc.insert("mode".to_string(), json!(mode));
    if let ToolChoice::Tool { name } = c {
        fc.insert("allowedFunctionNames".to_string(), json!([name]));
    }
    json!({"functionCallingConfig": Value::Object(fc)})
}

fn build_response_format(gc: &serde_json::Map<String, Value>) -> Value {
    let mut fmt = serde_json::Map::new();
    if let Some(schema) = gc.get("responseSchema").or_else(|| gc.get("responseJsonSchema")) {
        fmt.insert("type".to_string(), json!("json_schema"));
        fmt.insert("schema".to_string(), schema.clone());
        return Value::Object(fmt);
    }
    if let Some(mime) = gc.get("responseMimeType").and_then(|v| v.as_str()) {
        if mime.starts_with("application/json") {
            fmt.insert("type".to_string(), json!("json_object"));
        } else {
            fmt.insert("response_mime_type".to_string(), json!(mime));
        }
        return Value::Object(fmt);
    }
    Value::Null
}

/// 解析 Gemini 非流式响应。
pub fn decode_response(body: &Value) -> Result<ResponseIR, TranslateError> {
    let cand = body
        .get("candidates")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first());
    let parts = match cand.and_then(|c| c.get("content")) {
        Some(content) => decode_parts(content.get("parts")),
        None => Vec::new(),
    };
    let mut tool_calls: Vec<CallIR> = Vec::new();
    let mut text = String::new();
    for p in &parts {
        match p {
            Part::Text { text: t } => text.push_str(t),
            Part::ToolUse { id, name, input } => tool_calls.push(CallIR {
                id: id.clone(),
                name: name.clone(),
                arguments: serde_json::to_string(input).unwrap_or_default(),
            }),
            _ => {}
        }
    }
    let finish = match cand.and_then(|c| c.get("finishReason")).and_then(|v| v.as_str()) {
        Some(s) => FinishReason::from_gemini(s),
        None => FinishReason::Stop,
    };
    let usage = decode_usage(body.get("usageMetadata"));
    Ok(ResponseIR {
        id: body.get("id").and_then(|v| v.as_str()).map(String::from),
        model: body.get("modelVersion").and_then(|v| v.as_str()).map(String::from),
        text,
        parts,
        tool_calls,
        thinking_text: None,
        finish,
        stop_sequence: None,
        usage,
    })
}

/// 编码 Gemini 非流式响应。
pub fn encode_response(ir: &ResponseIR) -> Result<Value, TranslateError> {
    let parts: Vec<Value> = ir
        .tool_calls
        .iter()
        .map(|c| {
            let args = serde_json::from_str::<Value>(&c.arguments).unwrap_or(Value::Null);
            json!({"functionCall": {"name": c.name, "args": args, "id": c.id}})
        })
        .chain(ir.parts.iter().filter_map(|p| match p {
            Part::Text { text } => Some(json!({"text": text})),
            Part::Image { url, media_type, detail: _ } => {
                if let Some((mime, data)) = parse_data_url(url) {
                    Some(json!({"inlineData": {"data": data, "mimeType": mime.or_else(|| media_type.clone()).unwrap_or_else(|| "application/octet-stream".to_string())}}))
                } else {
                    Some(json!({"fileData": {"fileUri": url, "mimeType": media_type.clone().unwrap_or_default()}}))
                }
            }
            _ => None,
        }))
        .collect();
    let candidate = json!({
        "index": 0,
        "content": {"role": "model", "parts": json!(parts)},
        "finishReason": ir.finish.to_gemini(),
    });
    let mut out = serde_json::Map::new();
    out.insert("candidates".to_string(), json!([candidate]));
    if let Some(id) = &ir.id {
        out.insert("responseId".to_string(), json!(id));
    }
    if let Some(model) = &ir.model {
        out.insert("modelVersion".to_string(), json!(model));
    }
    if let Some(u) = encode_usage(&ir.usage) {
        out.insert("usageMetadata".to_string(), u);
    }
    Ok(Value::Object(out))
}

fn decode_usage(raw: Option<&Value>) -> UsageIR {
    let Some(u) = raw.and_then(|v| v.as_object()) else { return UsageIR::default() };
    let cache_read = u.get("cachedContentTokenCount").and_then(|v| v.as_u64());
    UsageIR {
        prompt_tokens: u.get("promptTokenCount").and_then(|v| v.as_u64()),
        completion_tokens: u.get("candidatesTokenCount").and_then(|v| v.as_u64()),
        total_tokens: u.get("totalTokenCount").and_then(|v| v.as_u64()),
        cached_tokens: cache_read,
        cache_read,
        cache_creation: None,
        reasoning_tokens: u.get("thoughtTokenCount").and_then(|v| v.as_u64()),
    }
}

pub(crate) fn encode_usage(u: &UsageIR) -> Option<Value> {
    if u.prompt_tokens.is_none() && u.completion_tokens.is_none() && u.cache_read.is_none() {
        return None;
    }
    let mut out = serde_json::Map::new();
    if let Some(p) = u.prompt_tokens {
        out.insert("promptTokenCount".to_string(), json!(p));
    }
    if let Some(c) = u.completion_tokens {
        out.insert("candidatesTokenCount".to_string(), json!(c));
    }
    if let Some(c) = u.cache_read.or(u.cached_tokens) {
        out.insert("cachedContentTokenCount".to_string(), json!(c));
    }
    if let Some(r) = u.reasoning_tokens {
        out.insert("thoughtTokenCount".to_string(), json!(r));
    }
    Some(Value::Object(out))
}
