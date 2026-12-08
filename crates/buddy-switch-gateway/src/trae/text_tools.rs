//! 文本形态的工具调用标签解析（issue #154 B03 第二批）。
//!
//! GLM / Kimi / Qwen 把调用写在正文里，OpenAI 客户端只认 `tool_calls`。
//! 本模块负责把三种闭合结构还原成结构化调用；解析不出来就原样当正文（不吞内容）。

use serde_json::{Map, Value};

/// 三种标签的开头（不含结尾的 `>` / `=`，因为可能带属性）。
pub(crate) const MARKERS: [&str; 3] = ["<tool_call", "<function_calls", "<function="];

/// 一轮扫描的结果：可以安全下发的正文 + 解析出的完整调用。
#[derive(Debug, Default, PartialEq)]
pub(crate) struct TextToolChunk {
    pub text: String,
    pub calls: Vec<Value>,
}

/// 增量扫描器：正文进、正文 + 调用出。
#[derive(Debug, Default)]
pub(crate) struct TextToolScanner {
    /// 尚未确定归属的尾巴（可能是半个标签，也可能是没闭合的标签体）。
    held: String,
    /// 已解析调用数（用于给没有 id 的调用编一个稳定 id）。
    seq: u64,
}

impl TextToolScanner {
    /// 喂入一段正文，返回**现在就能下发**的正文与已完整的调用。
    pub(crate) fn feed(&mut self, input: &str) -> TextToolChunk {
        let mut buffer = std::mem::take(&mut self.held);
        buffer.push_str(input);
        let mut out = TextToolChunk::default();

        loop {
            let Some((start, marker)) = earliest_marker(&buffer) else {
                // 没有标签：只扣住「可能是标签前缀」的尾巴。
                let keep = partial_marker_tail(&buffer);
                let cut = buffer.len() - keep;
                out.text.push_str(&buffer[..cut]);
                self.held = buffer[cut..].to_string();
                return out;
            };
            out.text.push_str(&buffer[..start]);
            let rest = buffer[start..].to_string();
            let Some((consumed, calls)) = parse_marker(&rest, marker) else {
                // 标签还没闭合：整段扣住，等下一帧。
                self.held = rest;
                return out;
            };
            for mut call in calls {
                self.seq += 1;
                if call
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .is_empty()
                {
                    call["id"] = Value::String(format!("call_text_{}", self.seq));
                }
                if call.get("type").is_none() {
                    call["type"] = Value::String("function".to_string());
                }
                out.calls.push(call);
            }
            buffer = rest[consumed..].to_string();
        }
    }

    /// 流结束时冲刷：没闭合的标签**原样当正文**（不猜、不吞）。
    pub(crate) fn finish(&mut self) -> TextToolChunk {
        TextToolChunk {
            text: std::mem::take(&mut self.held),
            calls: Vec::new(),
        }
    }
}

/// 标签种类（解析器分支用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marker {
    Glm,
    Function,
    Anthropic,
}

/// 找到最靠前的标签开头。
fn earliest_marker(buffer: &str) -> Option<(usize, Marker)> {
    let mut best: Option<(usize, Marker)> = None;
    for marker in MARKERS {
        if let Some(index) = buffer.find(marker) {
            if best.map_or(true, |(current, _)| index < current) {
                best = Some((index, marker_of(marker)));
            }
        }
    }
    best
}

fn marker_of(raw: &str) -> Marker {
    match raw {
        "<tool_call" => Marker::Glm,
        "<function_calls" => Marker::Anthropic,
        _ => Marker::Function,
    }
}

/// 末尾「可能是标签前缀」的字节数。
fn partial_marker_tail(buffer: &str) -> usize {
    let mut keep = 0;
    for marker in MARKERS {
        let limit = marker.len().min(buffer.len() + 1);
        for len in 1..limit {
            if buffer.ends_with(&marker[..len]) && len > keep {
                keep = len;
            }
        }
    }
    keep
}

/// 按种类分派解析；`None` = 还没闭合（扣住等下一帧）。
fn parse_marker(rest: &str, marker: Marker) -> Option<(usize, Vec<Value>)> {
    match marker {
        Marker::Glm => parse_glm(rest),
        Marker::Function => parse_function(rest),
        Marker::Anthropic => parse_anthropic(rest),
    }
}

/// 从 `text` 开头算起，第一个**完整** JSON 值占多少字节（`None` = 还不完整）。
///
/// 手写花括号扫描而不是靠 `from_str` 的报错位置：流式分片下 `from_str` 只会说
/// 「EOF while parsing」，拿不到「差多少」。扫描时尊重字符串与转义。
fn json_prefix_len(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for (index, byte) in bytes.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// XML / GLM 文本里的常见转义还原。
fn unescape(raw: &str) -> String {
    raw.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("\\\"", "\"")
}

/// 把一段自由文本当成 JSON 值（数字/布尔/对象/数组），失败就当字符串。
fn loose_value(raw: &str) -> Value {
    let trimmed = raw.trim();
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        return value;
    }
    Value::String(unescape(trimmed))
}

/// 从标签头里找 `name="x"` / `name='x'` 属性。
fn attribute_name(head: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let needle = format!("name={quote}");
        if let Some(start) = head.find(&needle) {
            let after = &head[start + needle.len()..];
            if let Some(end) = after.find(quote) {
                return Some(after[..end].trim().to_string());
            }
        }
    }
    None
}

/// GLM：`<tool_call>name<arg_key>k</arg_key><arg_value>v</arg_value></tool_call>`。
///
/// 也吃两种变体：带 `name="bash"` 属性的 JSON 体，以及**没有闭合标签**的整段 JSON。
fn parse_glm(rest: &str) -> Option<(usize, Vec<Value>)> {
    let head_end = rest.find('>')?;
    let head = &rest[..head_end];
    let after_head = &rest[head_end + 1..];
    let closing = "</tool_call>";
    if let Some(close) = after_head.find(closing) {
        let body = &after_head[..close];
        let consumed = head_end + 1 + close + closing.len();
        return Some((consumed, vec![glm_call(head, body)?]));
    }
    // 无闭合标签：整段 JSON 兜底（只认完整 JSON，半截继续等）。
    let trimmed = after_head.trim_start();
    let skip = after_head.len() - trimmed.len();
    let len = json_prefix_len(trimmed)?;
    let body = &trimmed[..len];
    let consumed = head_end + 1 + skip + len;
    Some((consumed, vec![glm_call(head, body)?]))
}

/// 由 GLM 的标签头与标签体拼一条调用。
fn glm_call(head: &str, body: &str) -> Option<Value> {
    let body = body.trim();
    let (name, arguments) = match attribute_name(head) {
        Some(name) => {
            // attr 形态有两种体：`<arg_key>/<arg_value>` 对，或**整段 JSON**。
            let arguments = if body.trim_start().starts_with('{') {
                loose_value(body)
            } else {
                glm_arguments(body)
            };
            (name, arguments)
        }
        None => {
            // 名字在体内：`<arg_key>` 之前那一段（纯 JSON 体没有名字，只能放弃）。
            let cut = body.find("<arg_key>").unwrap_or(body.len());
            let name = body[..cut].trim().trim_matches('"').trim().to_string();
            // 纯 JSON 体没有名字：绝不把 JSON 文本当函数名（宁可不执行）。
            if name.is_empty() || name.contains('{') || name.contains(' ') {
                return None;
            }
            (name, glm_arguments(&body[cut..]))
        }
    };
    if name.is_empty() {
        return None;
    }
    Some(call_json(&name, &arguments.to_string()))
}

/// GLM 的 `<arg_key>` / `<arg_value>` 对 → JSON 对象。
fn glm_arguments(body: &str) -> Value {
    let mut map = Map::new();
    let mut rest = body;
    while let Some(start) = rest.find("<arg_key>") {
        let after = &rest[start + "<arg_key>".len()..];
        let Some(key_end) = after.find("</arg_key>") else {
            break;
        };
        let key = unescape(after[..key_end].trim());
        let after_key = after[key_end + "</arg_key>".len()..].trim_start();
        let Some(after_value) = after_key.strip_prefix("<arg_value>") else {
            break;
        };
        let Some(value_end) = after_value.find("</arg_value>") else {
            break;
        };
        map.insert(key, loose_value(&after_value[..value_end]));
        rest = &after_value[value_end + "</arg_value>".len()..];
    }
    Value::Object(map)
}

/// 统一的调用形状（`id` 由扫描器补）。
fn call_json(name: &str, arguments: &str) -> Value {
    serde_json::json!({
        "type": "function",
        "function": { "name": name, "arguments": arguments },
    })
}

/// Kimi / Qwen：`<function=name>{…}`。
///
/// 体内是参数 JSON；不是 JSON 时包成 `{"input": "<原文>"}` —— 宁可多一层包装
/// 让上游看到原文，也不要丢掉模型真正想传的内容。
fn parse_function(rest: &str) -> Option<(usize, Vec<Value>)> {
    let head_end = rest.find('>')?;
    let head = &rest[..head_end];
    let name = head
        .strip_prefix("<function=")?
        .trim()
        .trim_matches('"')
        .to_string();
    if name.is_empty() {
        return None;
    }
    let after_head = &rest[head_end + 1..];
    // 拆开写：避免整串闭合标签在源码里被当成标记。
    let closing = concat!("</", "function>");
    if let Some(close) = after_head.find(closing) {
        let body = after_head[..close].trim();
        let consumed = head_end + 1 + close + closing.len();
        return Some((consumed, vec![call_json(&name, &function_arguments(body))]));
    }
    // 没有闭合标签：只认完整 JSON 体。
    let trimmed = after_head.trim_start();
    let skip = after_head.len() - trimmed.len();
    let len = json_prefix_len(trimmed)?;
    let consumed = head_end + 1 + skip + len;
    Some((
        consumed,
        vec![call_json(&name, &function_arguments(&trimmed[..len]))],
    ))
}

/// 函数标签体内的参数 → JSON 字符串。
fn function_arguments(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.starts_with('{') {
        if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
            return value.to_string();
        }
    }
    if trimmed.is_empty() {
        return "{}".to_string();
    }
    serde_json::json!({ "input": unescape(trimmed) }).to_string()
}

/// Anthropic：`<function_calls>` 里包 0..N 个 `<invoke name="x">`。
fn parse_anthropic(rest: &str) -> Option<(usize, Vec<Value>)> {
    let close_block = concat!("</", "function_calls>");
    let end = rest.find(close_block)?;
    let block = &rest[..end];
    let consumed = end + close_block.len();
    Some((consumed, anthropic_calls(block)))
}

/// 从 `<function_calls>` 体内取每条 `<invoke>`。
fn anthropic_calls(block: &str) -> Vec<Value> {
    let open = "<invoke";
    let close = concat!("</", "invoke>");
    let mut calls = Vec::new();
    let mut rest = block;
    while let Some(start) = rest.find(open) {
        let after = &rest[start + open.len()..];
        let Some(head_end) = after.find('>') else {
            break;
        };
        let head = &after[..head_end];
        let body_start = &after[head_end + 1..];
        let Some(body_end) = body_start.find(close) else {
            break;
        };
        let body = &body_start[..body_end];
        if let Some(name) = attribute_name(head) {
            let arguments = anthropic_parameters(body);
            calls.push(call_json(&name, &arguments));
        }
        rest = &body_start[body_end + close.len()..];
    }
    calls
}

/// `<invoke>` 体内的参数 → JSON 字符串。
fn anthropic_parameters(body: &str) -> String {
    let mut map = Map::new();
    let mut rest = body;
    let close = concat!("</", "parameter>");
    while let Some(start) = rest.find("<parameter") {
        let after = &rest[start + "<parameter".len()..];
        let Some(head_end) = after.find('>') else {
            break;
        };
        let Some(name) = attribute_name(&after[..head_end]) else {
            break;
        };
        let value_start = &after[head_end + 1..];
        let Some(value_end) = value_start.find(close) else {
            break;
        };
        map.insert(name, loose_value(&value_start[..value_end]));
        rest = &value_start[value_end + close.len()..];
    }
    Value::Object(map).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一次性喂完整文本的便捷封装。
    fn scan(input: &str) -> TextToolChunk {
        let mut scanner = TextToolScanner::default();
        let mut chunk = scanner.feed(input);
        let tail = scanner.finish();
        chunk.text.push_str(&tail.text);
        chunk.calls.extend(tail.calls);
        chunk
    }

    #[test]
    fn glm_tag_with_key_value_arguments_is_parsed() {
        let input = concat!(
            "先看目录：",
            "<tool_call>bash<arg_key>command</arg_key>",
            "<arg_value>ls -la</arg_value></tool_call>",
            " 收工。"
        );
        let chunk = scan(input);
        assert_eq!(chunk.text, "先看目录： 收工。");
        assert_eq!(chunk.calls.len(), 1);
        assert_eq!(chunk.calls[0]["function"]["name"], "bash");
        let args: Value =
            serde_json::from_str(chunk.calls[0]["function"]["arguments"].as_str().unwrap())
                .unwrap();
        assert_eq!(args["command"], "ls -la");
        assert_eq!(chunk.calls[0]["id"], "call_text_1");
    }

    /// 带 `name="…"` 属性 + JSON 体；以及**无名字的裸 JSON**（不猜函数名，回落正文）。
    #[test]
    fn glm_accepts_name_attribute_and_refuses_unnamed_json() {
        let with_attr = scan("<tool_call name=\"bash\">{\"command\":\"pwd\"}</tool_call>");
        assert_eq!(with_attr.calls[0]["function"]["name"], "bash");
        assert_eq!(
            with_attr.calls[0]["function"]["arguments"],
            "{\"command\":\"pwd\"}"
        );

        let unnamed = scan("<tool_call>{\"command\":\"pwd\"}");
        assert!(unnamed.calls.is_empty());
        assert_eq!(
            unnamed.text, "<tool_call>{\"command\":\"pwd\"}",
            "解析不了的标签必须原样留在正文里，不能吞内容"
        );
    }

    #[test]
    fn kimi_function_tag_parses_json_and_free_text() {
        let json = scan("<function=search>{\"q\":\"rust\"}");
        assert_eq!(json.calls[0]["function"]["name"], "search");
        assert_eq!(json.calls[0]["function"]["arguments"], "{\"q\":\"rust\"}");

        // 自由文本要**有闭合标签**才有边界；没闭合的一律当正文（见下一个断言）。
        let free_input = format!("<function=search>rust lang{}", close_tag("function"));
        let free = scan(&free_input);
        let args: Value =
            serde_json::from_str(free.calls[0]["function"]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(args["input"], "rust lang", "非 JSON 体包进 input，不丢原文");

        // 没有闭合标签 = 没有边界：扣到流末原样返还，绝不猜参数在哪结束。
        let unclosed = scan("<function=search>rust lang");
        assert!(unclosed.calls.is_empty());
        assert_eq!(unclosed.text, "<function=search>rust lang");
    }

    fn close_tag(tag: &str) -> String {
        format!("<{}{}>", "/", tag)
    }
    fn param_tag(name: &str, value: &str) -> String {
        format!(
            "<{} name='{}'>{}{}",
            "parameter",
            name,
            value,
            close_tag("parameter")
        )
    }

    #[test]
    fn anthropic_invoke_block_yields_typed_parameters() {
        let mut input = String::new();
        input.push_str("查天气：<function_calls>");
        input.push_str("<invoke name='get_weather'>");
        input.push_str(&param_tag("city", "北京"));
        input.push_str(&param_tag("n", "3"));
        input.push_str(&close_tag("invoke"));
        input.push_str("<invoke name='get_time'>");
        input.push_str(&param_tag("tz", "UTC"));
        input.push_str(&close_tag("invoke"));
        input.push_str(&close_tag("function_calls"));
        input.push_str(" 谢谢");
        let chunk = scan(&input);
        assert_eq!(chunk.text, "查天气： 谢谢");
        assert_eq!(
            chunk.calls.len(),
            2,
            "一个 function_calls 块里的多个 invoke 都要解析"
        );
        assert_eq!(chunk.calls[0]["function"]["name"], "get_weather");
        let first_args: Value =
            serde_json::from_str(chunk.calls[0]["function"]["arguments"].as_str().unwrap())
                .unwrap();
        assert_eq!(first_args["city"], "北京");
        assert_eq!(first_args["n"].as_i64(), Some(3));
        assert_eq!(chunk.calls[1]["function"]["name"], "get_time");
        assert_eq!(chunk.calls[1]["function"]["arguments"], r#"{"tz":"UTC"}"#);
    }
    #[test]
    fn plain_text_without_any_tag_passes_through_unchanged() {
        let input = "普通正文，没有任何工具标签。";
        let chunk = scan(input);
        assert_eq!(chunk.text, input);
        assert!(chunk.calls.is_empty());
        let with_lt = scan("a < b 且没有标签");
        assert_eq!(with_lt.text, "a < b 且没有标签");
        assert!(with_lt.calls.is_empty());
    }
    #[test]
    fn cross_frame_fragment_waits_for_rest_then_assembles_call() {
        let mut scanner = TextToolScanner::default();
        let first = scanner.feed("<tool_ca");
        assert_eq!(first.text, "");
        assert!(first.calls.is_empty());

        let mut rest = String::new();
        rest.push_str("ll>bash<arg_key>command");
        rest.push_str(&close_tag("arg_key"));
        rest.push_str("<arg_value>ls -la");
        rest.push_str(&close_tag("arg_value"));
        rest.push_str(&close_tag("tool_call"));
        let second = scanner.feed(&rest);
        assert_eq!(second.calls.len(), 1);
        assert_eq!(second.calls[0]["function"]["name"], "bash");
        let args: Value =
            serde_json::from_str(second.calls[0]["function"]["arguments"].as_str().unwrap())
                .unwrap();
        assert_eq!(args["command"], "ls -la");

        let tail = scanner.finish();
        assert_eq!(tail.text, "");
        assert!(tail.calls.is_empty());
    }
    #[test]
    fn trailing_half_tag_is_returned_verbatim_by_finish() {
        let mut scanner = TextToolScanner::default();
        let fed = scanner.feed("正文<tool_ca");
        assert_eq!(fed.text, "正文");
        assert!(fed.calls.is_empty());
        let tail = scanner.finish();
        assert_eq!(tail.text, "<tool_ca");
        assert!(tail.calls.is_empty());
    }
}
