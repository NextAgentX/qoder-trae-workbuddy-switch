//! Chat 入站 × Anthropic / Gemini 上游的 **SSE → OpenAI `chat.completion.chunk`** 统一转换器。
//!
//! 两个 driver（[`super::upstream`] 上游账本、[`super::provider`] 供应商）共用同一份转换，
//! 负责把上游的流式事件翻译成 OpenAI 兼容客户端能消费的增量帧：
//!
//! | 上游能力 | Anthropic 事件 | Gemini 事件 | OpenAI chunk 字段 |
//! |:--|:--|:--|:--|
//! | 正文 | `content_block_delta` · `text_delta` | `parts[].text`（非 `thought`） | `delta.content` |
//! | 思考 | `content_block_delta` · `thinking_delta` | `parts[].text` + `thought: true` | `delta.reasoning_content` |
//! | 工具调用 | `content_block_start` (`tool_use`) + `input_json_delta` | `parts[].functionCall` | `delta.tool_calls[]` |
//! | 结束原因 | `message_delta.stop_reason` | `candidates[0].finishReason` | `choices[0].finish_reason` |
//! | 用量 | `message_start.message.usage` + `message_delta.usage` | `usageMetadata` | 收尾帧 `usage`（OpenAI 形状） |
//!
//! 收尾由 [`OpenAiStreamTranslator::finish`] 补发一帧只带 `usage` 的 chunk（`choices: []`）
//! 再写 `data: [DONE]`：尾部缓冲（`unified::usage_breakdown_from_sse_tail`）因此能从
//! **转换后的**流里解析到用量，Chat→Anthropic/Gemini 的流式计费不再丢失。

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use buddy_switch_core::modules::upstream_relay::{anthropic_stop_reason as anthropic_finish_reason, gemini_finish_reason, RelayProtocol};

use super::UsageTokens;

/// 一次 Chat→Anthropic/Gemini 流的有状态翻译器。
#[derive(Debug)]
pub(crate) struct OpenAiStreamTranslator {
    id: String,
    model: String,
    protocol: RelayProtocol,
    /// Anthropic `content_block` 下标 → OpenAI `tool_calls[].index`（只对 tool_use 块分配）。
    tool_blocks: HashMap<u64, u32>,
    /// 已分配的下一个 `tool_calls[].index`（Gemini 的 functionCall 按出现顺序编号）。
    next_tool_ordinal: u32,
    usage_input: u64,
    usage_output: u64,
    usage_cached: u64,
    saw_usage: bool,
    done: bool,
}

impl OpenAiStreamTranslator {
    pub(crate) fn new(
        id: impl Into<String>,
        model: impl Into<String>,
        protocol: RelayProtocol,
    ) -> Self {
        Self {
            id: id.into(),
            model: model.into(),
            protocol,
            tool_blocks: HashMap::new(),
            next_tool_ordinal: 0,
            usage_input: 0,
            usage_output: 0,
            usage_cached: 0,
            saw_usage: false,
            done: false,
        }
    }

    /// 已观测到的上游用量（上游没给 usage 时为 `None`，绝不外推 0）。
    pub(crate) fn usage(&self) -> Option<UsageTokens> {
        self.saw_usage.then_some(UsageTokens {
            input: self.usage_input,
            output: self.usage_output,
            cached: self.usage_cached,
        })
    }

    /// 处理一条上游 SSE 事件（`event_type` 来自 `event:` 行，`data` 为 `data:` 行的 JSON）。
    ///
    /// 返回零或多条 OpenAI SSE 帧拼接结果（每条 `data: {...}\n\n`）；该事件无增量时返回空串。
    pub(crate) fn on_event(&mut self, event_type: &str, data: &Value) -> String {
        match self.protocol {
            RelayProtocol::Anthropic => self.on_anthropic(event_type, data),
            RelayProtocol::Gemini => self.on_gemini(data),
            RelayProtocol::OpenAi | RelayProtocol::Mixed => String::new(),
        }
    }

    /// 流结束收尾：补发 usage 帧（如观测到用量）+ `data: [DONE]`。
    pub(crate) fn finish(&mut self) -> String {
        if self.done {
            return String::new();
        }
        self.done = true;
        let mut out = String::new();
        if let Some(usage) = self.usage() {
            let usage_value = json!({
                "prompt_tokens": usage.input,
                "completion_tokens": usage.output,
                "total_tokens": usage.input.saturating_add(usage.output),
                "prompt_tokens_details": { "cached_tokens": usage.cached },
            });
            let frame = json!({
                "id": self.id,
                "object": "chat.completion.chunk",
                "created": chrono::Utc::now().timestamp(),
                "model": self.model,
                "choices": [],
                "usage": usage_value,
            });
            out.push_str(&sse_frame(&frame));
        }
        out.push_str("data: [DONE]\n\n");
        out
    }

    /* ------------------------------ Anthropic ------------------------------ */

    fn on_anthropic(&mut self, event_type: &str, data: &Value) -> String {
        let kind = data
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or(event_type);
        match kind {
            "message_start" => {
                if let Some(usage) = data
                    .get("message")
                    .and_then(|message| message.get("usage"))
                {
                    self.absorb_anthropic_usage(usage);
                }
                String::new()
            }
            "content_block_start" => {
                let index = data.get("index").and_then(Value::as_u64).unwrap_or(0);
                let Some(block) = data.get("content_block") else {
                    return String::new();
                };
                match block.get("type").and_then(Value::as_str) {
                    Some("tool_use") => {
                        let ordinal = self.next_tool_ordinal;
                        self.next_tool_ordinal = self.next_tool_ordinal.saturating_add(1);
                        self.tool_blocks.insert(index, ordinal);
                        let id = block
                            .get("id")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("call_{ordinal}"));
                        let name = block
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let delta = json!({
                            "tool_calls": [{
                                "index": ordinal,
                                "id": id,
                                "type": "function",
                                "function": { "name": name, "arguments": "" },
                            }],
                        });
                        self.chunk(&delta, None)
                    }
                    Some("text") => {
                        // 正常为 ""；个别网关会在 start 里带首段文本，有就透传。
                        match block.get("text").and_then(Value::as_str) {
                            Some(text) if !text.is_empty() => {
                                self.chunk(&json!({ "content": text }), None)
                            }
                            _ => String::new(),
                        }
                    }
                    _ => String::new(),
                }
            }
            "content_block_delta" => {
                let index = data.get("index").and_then(Value::as_u64).unwrap_or(0);
                let Some(delta) = data.get("delta") else {
                    return String::new();
                };
                match delta.get("type").and_then(Value::as_str) {
                    Some("text_delta") => match delta.get("text").and_then(Value::as_str) {
                        Some(text) if !text.is_empty() => {
                            self.chunk(&json!({ "content": text }), None)
                        }
                        _ => String::new(),
                    },
                    Some("thinking_delta") => match delta.get("thinking").and_then(Value::as_str) {
                        Some(text) if !text.is_empty() => {
                            self.chunk(&json!({ "reasoning_content": text }), None)
                        }
                        _ => String::new(),
                    },
                    Some("input_json_delta") => {
                        let partial = delta
                            .get("partial_json")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if partial.is_empty() {
                            return String::new();
                        }
                        let ordinal = self.tool_blocks.get(&index).copied().unwrap_or(0);
                        let delta = json!({
                            "tool_calls": [{
                                "index": ordinal,
                                "function": { "arguments": partial },
                            }],
                        });
                        self.chunk(&delta, None)
                    }
                    // `signature_delta` 等对 OpenAI 客户端无意义：忽略。
                    _ => String::new(),
                }
            }
            "message_delta" => {
                if let Some(usage) = data.get("usage") {
                    self.absorb_anthropic_usage(usage);
                }
                let finish = data
                    .get("delta")
                    .and_then(|delta| delta.get("stop_reason"))
                    .and_then(Value::as_str)
                    .map(anthropic_finish_reason);
                match finish {
                    Some(reason) => self.chunk(&json!({}), Some(reason)),
                    None => String::new(),
                }
            }
            // message_stop / content_block_stop / ping 等：收尾统一在 `finish()`。
            _ => String::new(),
        }
    }

    fn absorb_anthropic_usage(&mut self, usage: &Value) {
        let read = |key: &str| usage.get(key).and_then(Value::as_u64);
        if let Some(input) = read("input_tokens") {
            self.usage_input = self.usage_input.max(input);
            self.saw_usage = true;
        }
        if let Some(output) = read("output_tokens") {
            self.usage_output = self.usage_output.max(output);
            self.saw_usage = true;
        }
        if let Some(cached) = read("cache_read_input_tokens") {
            self.usage_cached = self.usage_cached.max(cached);
            self.saw_usage = true;
        }
    }

    /* ------------------------------- Gemini -------------------------------- */

    fn on_gemini(&mut self, data: &Value) -> String {
        if let Some(metadata) = data.get("usageMetadata") {
            let read = |key: &str| metadata.get(key).and_then(Value::as_u64);
            if let Some(prompt) = read("promptTokenCount") {
                self.usage_input = self.usage_input.max(prompt);
                self.saw_usage = true;
            }
            if let Some(candidates) = read("candidatesTokenCount") {
                self.usage_output = self.usage_output.max(candidates);
                self.saw_usage = true;
            }
            if let Some(cached) = read("cachedContentTokenCount") {
                self.usage_cached = self.usage_cached.max(cached);
                self.saw_usage = true;
            }
        }

        let Some(candidate) = data
            .get("candidates")
            .and_then(Value::as_array)
            .and_then(|candidates| candidates.first())
        else {
            return String::new();
        };

        let mut content = String::new();
        let mut reasoning = String::new();
        let mut tool_calls: Vec<Value> = Vec::new();

        if let Some(parts) = candidate
            .get("content")
            .and_then(|content| content.get("parts"))
            .and_then(Value::as_array)
        {
            for part in parts {
                if let Some(call) = part.get("functionCall") {
                    let ordinal = self.next_tool_ordinal;
                    self.next_tool_ordinal = self.next_tool_ordinal.saturating_add(1);
                    let name = call
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let args = call.get("args").cloned().unwrap_or_else(|| json!({}));
                    tool_calls.push(json!({
                        "index": ordinal,
                        "id": format!("call_{}_{ordinal}", self.id),
                        "type": "function",
                        "function": {
                            "name": name,
                            "arguments": serde_json::to_string(&args).unwrap_or_else(|_| "{}".to_string()),
                        },
                    }));
                    continue;
                }
                let Some(text) = part.get("text").and_then(Value::as_str) else {
                    continue;
                };
                if text.is_empty() {
                    continue;
                }
                let is_thought = part
                    .get("thought")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if is_thought {
                    reasoning.push_str(text);
                } else {
                    content.push_str(text);
                }
            }
        }

        let finish = candidate
            .get("finishReason")
            .and_then(Value::as_str)
            .map(gemini_finish_reason);

        if content.is_empty() && reasoning.is_empty() && tool_calls.is_empty() && finish.is_none() {
            return String::new();
        }
        let mut delta = Map::new();
        if !content.is_empty() {
            delta.insert("content".to_string(), Value::String(content));
        }
        if !reasoning.is_empty() {
            delta.insert("reasoning_content".to_string(), Value::String(reasoning));
        }
        if !tool_calls.is_empty() {
            delta.insert("tool_calls".to_string(), Value::Array(tool_calls));
        }
        self.chunk(&Value::Object(delta), finish)
    }

    fn chunk(&self, delta: &Value, finish_reason: Option<&str>) -> String {
        let frame = json!({
            "id": self.id,
            "object": "chat.completion.chunk",
            "created": chrono::Utc::now().timestamp(),
            "model": self.model,
            "choices": [{
                "index": 0,
                "delta": delta,
                "finish_reason": finish_reason,
            }],
        });
        sse_frame(&frame)
    }
}

fn sse_frame(value: &Value) -> String {
    format!("data: {}\n\n", serde_json::to_string(value).unwrap_or_default())
}

/// 从一个 SSE 事件块（不含结尾空行）解析 `(event_type, data_json)`。
///
/// 多行 `data:` 以 `\n` 拼接；没有 `data:`、`data: [DONE]`、或非法 JSON 时返回 `None`。
pub(crate) fn parse_sse_event(event: &str) -> Option<(String, Value)> {
    let event_type = event
        .lines()
        .find_map(|line| line.trim_start().strip_prefix("event:"))
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let data: String = event
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("data:"))
        .map(|line| line.trim().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    if data.is_empty() || data == "[DONE]" {
        return None;
    }
    let value: Value = serde_json::from_str(&data).ok()?;
    Some((event_type, value))
}

/// 事件块是否携带上游的流结束标记（`data: [DONE]`）。
pub(crate) fn is_done_event(event: &str) -> bool {
    event.lines().any(|line| {
        line.trim_start()
            .strip_prefix("data:")
            .map(|data| data.trim() == "[DONE]")
            .unwrap_or(false)
    })
}

// finish_reason 映射与 core upstream_relay::normalize_non_stream 共用同一实现（见文件顶部 import）。

#[cfg(test)]
mod tests {
    use super::*;

    /// 取出帧里的 JSON（忽略 `[DONE]`）。
    fn parse_frames(text: &str) -> Vec<Value> {
        text.lines()
            .filter_map(|line| line.trim_start().strip_prefix("data:"))
            .map(str::trim)
            .filter(|data| !data.is_empty() && *data != "[DONE]")
            .filter_map(|data| serde_json::from_str::<Value>(data).ok())
            .collect()
    }

    fn is_done(text: &str) -> bool {
        text.lines().any(|line| line.trim() == "data: [DONE]")
    }

    #[test]
    fn anthropic_stream_translates_content_thinking_tool_call_and_usage() {
        let mut tr = OpenAiStreamTranslator::new(
            "chatcmpl-test",
            "claude-test",
            RelayProtocol::Anthropic,
        );

        // message_start：input_tokens 10 + cache_read 4。
        let start = tr.on_event(
            "message_start",
            &json!({
                "type": "message_start",
                "message": {"usage": {"input_tokens": 10, "cache_read_input_tokens": 4, "output_tokens": 1}}
            }),
        );
        assert!(start.is_empty(), "message_start 不产生增量帧");

        // 思考块：thinking_delta → reasoning_content。
        let thinking = tr.on_event(
            "content_block_delta",
            &json!({
                "type": "content_block_delta",
                "index": 0,
                "delta": {"type": "thinking_delta", "thinking": "先查天气"}
            }),
        );
        let frames = parse_frames(&thinking);
        assert_eq!(frames[0]["choices"][0]["delta"]["reasoning_content"], "先查天气");
        assert!(frames[0]["choices"][0]["delta"].get("content").is_none());

        // 文本块：text_delta → content。
        let text = tr.on_event(
            "content_block_delta",
            &json!({
                "type": "content_block_delta",
                "index": 1,
                "delta": {"type": "text_delta", "text": "好的"}
            }),
        );
        let frames = parse_frames(&text);
        assert_eq!(frames[0]["choices"][0]["delta"]["content"], "好的");

        // 工具块：content_block_start(tool_use) → tool_calls[0] 头；input_json_delta → 参数增量。
        let tool_start = tr.on_event(
            "content_block_start",
            &json!({
                "type": "content_block_start",
                "index": 2,
                "content_block": {"type": "tool_use", "id": "toolu_1", "name": "get_weather", "input": {}}
            }),
        );
        let frames = parse_frames(&tool_start);
        let call = &frames[0]["choices"][0]["delta"]["tool_calls"][0];
        assert_eq!(call["index"], 0, "OpenAI 工具下标从 0 起，不复用 Anthropic 块下标 2");
        assert_eq!(call["id"], "toolu_1");
        assert_eq!(call["type"], "function");
        assert_eq!(call["function"]["name"], "get_weather");
        assert_eq!(call["function"]["arguments"], "");

        let arg1 = tr.on_event(
            "content_block_delta",
            &json!({
                "type": "content_block_delta",
                "index": 2,
                "delta": {"type": "input_json_delta", "partial_json": "{\"city\":"}
            }),
        );
        let arg2 = tr.on_event(
            "content_block_delta",
            &json!({
                "type": "content_block_delta",
                "index": 2,
                "delta": {"type": "input_json_delta", "partial_json": "\"深圳\"}"}
            }),
        );
        let a1 = parse_frames(&arg1);
        let a2 = parse_frames(&arg2);
        assert_eq!(a1[0]["choices"][0]["delta"]["tool_calls"][0]["index"], 0);
        assert_eq!(a1[0]["choices"][0]["delta"]["tool_calls"][0]["function"]["arguments"], "{\"city\":");
        assert_eq!(a2[0]["choices"][0]["delta"]["tool_calls"][0]["function"]["arguments"], "\"深圳\"}");

        // signature_delta 忽略。
        assert!(tr
            .on_event(
                "content_block_delta",
                &json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "sig"}})
            )
            .is_empty());

        // message_delta：stop_reason=tool_use → tool_calls，并带 output_tokens。
        let end = tr.on_event(
            "message_delta",
            &json!({
                "type": "message_delta",
                "delta": {"stop_reason": "tool_use"},
                "usage": {"output_tokens": 20}
            }),
        );
        let frames = parse_frames(&end);
        assert_eq!(frames[0]["choices"][0]["finish_reason"], "tool_calls");

        // 收尾：usage 帧 + [DONE]。
        let tail = tr.finish();
        assert!(is_done(&tail));
        let frames = parse_frames(&tail);
        assert_eq!(frames.last().unwrap()["choices"], json!([]));
        assert_eq!(frames.last().unwrap()["usage"]["prompt_tokens"], 10);
        assert_eq!(frames.last().unwrap()["usage"]["completion_tokens"], 20);
        assert_eq!(frames.last().unwrap()["usage"]["total_tokens"], 30);
        assert_eq!(frames.last().unwrap()["usage"]["prompt_tokens_details"]["cached_tokens"], 4);
        assert_eq!(
            tr.usage(),
            Some(UsageTokens { input: 10, output: 20, cached: 4 })
        );

        // 尾部缓冲解析器能从转换后的流里读到同一份用量。
        let parsed = crate::unified::usage_breakdown_from_sse_tail(&tail).expect("usage 可解析");
        assert_eq!((parsed.prompt, parsed.completion, parsed.cached), (10, 20, 4));

        // 重复 finish 不再发帧。
        assert!(tr.finish().is_empty());
    }

    #[test]
    fn anthropic_stop_reason_mapping() {
        let cases = [
            ("end_turn", "stop"),
            ("stop_sequence", "stop"),
            ("max_tokens", "length"),
            ("tool_use", "tool_calls"),
            ("refusal", "content_filter"),
            ("something_new", "stop"),
        ];
        for (input, expected) in cases {
            assert_eq!(anthropic_finish_reason(input), expected, "{input}");
        }
    }

    #[test]
    fn gemini_stream_translates_thought_text_tool_call_and_usage() {
        let mut tr =
            OpenAiStreamTranslator::new("chatcmpl-gem", "gemini-test", RelayProtocol::Gemini);

        // 第一帧：thought 文本 + 正文文本。thought 不得混进 content。
        let first = tr.on_event(
            "",
            &json!({
                "candidates": [{
                    "content": {"role": "model", "parts": [
                        {"text": "先想想", "thought": true},
                        {"text": "答案是"},
                    ]},
                }],
            }),
        );
        let frames = parse_frames(&first);
        assert_eq!(frames[0]["choices"][0]["delta"]["reasoning_content"], "先想想");
        assert_eq!(frames[0]["choices"][0]["delta"]["content"], "答案是");

        // 第二帧：functionCall（完整 args 一次到位）→ tool_calls[0]。
        let call = tr.on_event(
            "",
            &json!({
                "candidates": [{
                    "content": {"role": "model", "parts": [
                        {"functionCall": {"name": "get_weather", "args": {"city": "深圳"}}},
                    ]},
                }],
                "usageMetadata": {"promptTokenCount": 7, "candidatesTokenCount": 3, "cachedContentTokenCount": 2},
            }),
        );
        let frames = parse_frames(&call);
        let tc = &frames[0]["choices"][0]["delta"]["tool_calls"][0];
        assert_eq!(tc["index"], 0);
        assert_eq!(tc["type"], "function");
        assert_eq!(tc["function"]["name"], "get_weather");
        let args: Value = serde_json::from_str(tc["function"]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(args, json!({"city": "深圳"}));

        // 第三帧：仅 finishReason。
        let end = tr.on_event(
            "",
            &json!({
                "candidates": [{"content": {"role": "model", "parts": [{"text": "完"}]}, "finishReason": "STOP"}],
                "usageMetadata": {"promptTokenCount": 7, "candidatesTokenCount": 9},
            }),
        );
        let frames = parse_frames(&end);
        assert_eq!(frames[0]["choices"][0]["delta"]["content"], "完");
        assert_eq!(frames[0]["choices"][0]["finish_reason"], "stop");

        let tail = tr.finish();
        let frames = parse_frames(&tail);
        assert_eq!(frames.last().unwrap()["usage"]["prompt_tokens"], 7);
        assert_eq!(frames.last().unwrap()["usage"]["completion_tokens"], 9);
        assert_eq!(frames.last().unwrap()["usage"]["prompt_tokens_details"]["cached_tokens"], 2);
        assert!(is_done(&tail));
        assert_eq!(
            tr.usage(),
            Some(UsageTokens { input: 7, output: 9, cached: 2 })
        );
    }

    #[test]
    fn gemini_finish_reason_mapping_and_empty_event() {
        assert_eq!(gemini_finish_reason("STOP"), "stop");
        assert_eq!(gemini_finish_reason("MAX_TOKENS"), "length");
        assert_eq!(gemini_finish_reason("SAFETY"), "content_filter");
        assert_eq!(gemini_finish_reason("OTHER"), "stop");

        let mut tr =
            OpenAiStreamTranslator::new("chatcmpl-gem2", "gemini-test", RelayProtocol::Gemini);
        // 没有任何可翻译内容的帧 → 空串（不产生空 delta 帧）。
        assert!(tr
            .on_event("", &json!({"candidates": [{"content": {"parts": [{"text": ""}]}}]}))
            .is_empty());
        // 没观测到 usage ⇒ 收尾只有 [DONE]，不补 usage 帧。
        let tail = tr.finish();
        assert!(is_done(&tail));
        assert!(parse_frames(&tail).is_empty());
        assert_eq!(tr.usage(), None);
    }

    #[test]
    fn non_translatable_protocols_produce_nothing() {
        for protocol in [RelayProtocol::OpenAi, RelayProtocol::Mixed] {
            let mut tr = OpenAiStreamTranslator::new("id", "m", protocol);
            assert!(tr
                .on_event("content_block_delta", &json!({"delta": {"type": "text_delta", "text": "x"}}))
                .is_empty());
            assert!(is_done(&tr.finish()));
        }
    }
}