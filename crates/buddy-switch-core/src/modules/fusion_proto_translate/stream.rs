//! SSE 流事件跨协议互转状态机。
//!
//! 上游对照：`internal/gateway/chat_delta.go`、`responses_end.go`、`anthropic_delta.go`、
//! `gemini.go`（`geminiEncoder`）。本模块先把各协议事件解码为内部增量事件，
//! 再按目标协议的生命周期顺序编码为 SSE 事件。工具调用 arguments 跨块分片拼接在
//! `ToolState.args` 中累积，`finish` 收尾时保证 JSON 完整。

use serde_json::{json, Value};
use super::ir::{FinishReason, TranslateError, UsageIR, WireFormat};

/// 一条输出的 SSE 事件：`event` 名（可为空，Chat 风格无名事件）与已序列化的 data。
#[derive(Debug, Clone)]
pub struct StreamOutEvent {
    pub event: Option<String>,
    pub data: String,
}

impl StreamOutEvent {
    pub fn new(event: Option<&str>, data: &str) -> Self {
        StreamOutEvent { event: event.map(String::from), data: data.to_string() }
    }
}

#[derive(Debug, Clone)]
enum Ev {
    Start { model: Option<String>, id: Option<String> },
    ThinkStart,
    ThinkPiece(String),
    TextPiece(String),
    ToolStart { id: String, name: String },
    ToolArgs(String),
    ToolEnd { id: String, name: String, args: String },
    Usage(UsageIR),
    Finish(FinishReason, Option<String>),
}

#[derive(Debug, Clone, Default)]
struct ToolState {
    id: String,
    name: String,
    args: String,
    started: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    None,
    Text,
    Thinking,
    Tool,
}

/// 跨协议流互转器。
pub struct StreamTranslator {
    from: WireFormat,
    to: WireFormat,
    started: bool,
    finished: bool,
    model: Option<String>,
    id: Option<String>,
    think_buf: String,
    text_buf: String,
    tools: Vec<ToolState>,
    usage: UsageIR,
    finish: Option<FinishReason>,
    stop_sequence: Option<String>,
    block: BlockKind,
    block_index: u64,
}

impl StreamTranslator {
    /// 新建跨协议流转换器。
    pub fn new(from: WireFormat, to: WireFormat) -> Self {
        StreamTranslator {
            from,
            to,
            started: false,
            finished: false,
            model: None,
            id: None,
            think_buf: String::new(),
            text_buf: String::new(),
            tools: Vec::new(),
            usage: UsageIR::default(),
            finish: None,
            stop_sequence: None,
            block: BlockKind::None,
            block_index: 0,
        }
    }

    /// 喂入一个事件。`event_name` 为 SSE `event:` 名（无名事件传 `None`），
    /// `data_json` 为 `data:` 负载文本（JSON 字符串；`[DONE]` 特殊标记也在此处理）。
    pub fn push_event(
        &mut self,
        event_name: Option<&str>,
        data_json: &str,
    ) -> Result<Vec<StreamOutEvent>, TranslateError> {
        let trimmed = data_json.trim();
        if trimmed == "[DONE]" {
            return self.finish();
        }
        let data: Value = serde_json::from_str(trimmed)
            .map_err(|e| TranslateError::new(format!("invalid stream data: {e}")))?;
        let evs = decode(self.from, event_name, &data)?;
        let mut out = Vec::new();
        for ev in evs {
            self.apply(&ev)?;
            out.append(&mut self.encode(&ev)?);
        }
        Ok(out)
    }

    /// 流结束：关闭尚未收尾的块、补发收尾事件。
    pub fn finish(&mut self) -> Result<Vec<StreamOutEvent>, TranslateError> {
        if self.finished {
            return Ok(Vec::new());
        }
        self.finished = true;
        if self.finish.is_none() {
            self.finish = Some(FinishReason::Stop);
        }
        self.encode_finish()
    }

    fn apply(&mut self, ev: &Ev) -> Result<(), TranslateError> {
        match ev {
            Ev::Start { model, id } => {
                self.model = model.clone();
                self.id = id.clone();
            }
            Ev::ThinkStart => {}
            Ev::ThinkPiece(s) => self.think_buf.push_str(s),
            Ev::TextPiece(s) => self.text_buf.push_str(s),
            Ev::ToolStart { id, name } => {
                if !self.tools.iter().any(|t| t.id == *id) {
                    self.tools.push(ToolState {
                        id: id.clone(),
                        name: name.clone(),
                        args: String::new(),
                        started: false,
                    });
                }
            }
            Ev::ToolArgs(piece) => {
                if let Some(open) = self.tools.last_mut() {
                    open.args.push_str(piece);
                }
            }
            Ev::ToolEnd { id, name, args } => {
                if let Some(t) = self.tools.iter_mut().find(|t| &t.id == id) {
                    t.name = name.clone();
                    if !args.is_empty() {
                        t.args = args.clone();
                    }
                    t.started = true;
                }
            }
            Ev::Usage(u) => self.usage = u.clone(),
            Ev::Finish(reason, seq) => {
                self.finish = Some(reason.clone());
                self.stop_sequence = seq.clone();
            }
        }
        Ok(())
    }

    // ---------- 解码：各协议事件 → 内部增量 ----------

    fn encode(&mut self, ev: &Ev) -> Result<Vec<StreamOutEvent>, TranslateError> {
        match self.to {
            WireFormat::OpenAiChat => self.encode_chat(ev),
            WireFormat::AnthropicMessages => self.encode_anthropic(ev),
            WireFormat::GeminiGenerate => self.encode_gemini(ev),
            WireFormat::OpenAiResponses => self.encode_responses(ev),
        }
    }
}

// ---------- 解码 ----------

fn decode(
    from: WireFormat,
    event_name: Option<&str>,
    data: &Value,
) -> Result<Vec<Ev>, TranslateError> {
    match from {
        WireFormat::OpenAiChat => decode_chat(data),
        WireFormat::AnthropicMessages => decode_anthropic(event_name, data),
        WireFormat::GeminiGenerate => decode_gemini(data),
        WireFormat::OpenAiResponses => decode_responses(event_name, data),
    }
}

fn decode_chat(data: &Value) -> Result<Vec<Ev>, TranslateError> {
    let mut evs = Vec::new();
    let choice = match data.get("choices").and_then(|v| v.as_array()).and_then(|a| a.first()) {
        Some(c) => c,
        None => return Ok(evs),
    };
    let delta = choice.get("delta").unwrap_or(choice);
    if let Some(content) = delta.get("content").and_then(|v| v.as_str()) {
        if !content.is_empty() {
            evs.push(Ev::TextPiece(content.to_string()));
        }
    }
    if let Some(reasoning) = delta.get("reasoning_content").and_then(|v| v.as_str()) {
        if !reasoning.is_empty() {
            evs.push(Ev::ThinkStart);
            evs.push(Ev::ThinkPiece(reasoning.to_string()));
        }
    }
    if let Some(calls) = delta.get("tool_calls").and_then(|v| v.as_array()) {
        for c in calls {
            let id = c.get("id").and_then(|v| v.as_str()).unwrap_or_default();
            let function = c.get("function").and_then(|v| v.as_object());
            let name = function.and_then(|f| f.get("name").and_then(|v| v.as_str())).unwrap_or_default();
            let args = function
                .and_then(|f| f.get("arguments").and_then(|v| v.as_str()))
                .unwrap_or_default();
            if !id.is_empty() && !name.is_empty() {
                evs.push(Ev::ToolStart { id: id.to_string(), name: name.to_string() });
            }
            if !args.is_empty() {
                evs.push(Ev::ToolArgs(args.to_string()));
            }
        }
    }
    if let Some(u) = data.get("usage") {
        evs.push(Ev::Usage(decode_chat_usage(u)));
    }
    if let Some(reason) = choice.get("finish_reason").and_then(|v| v.as_str()) {
        evs.push(Ev::Finish(FinishReason::from_openai(reason), None));
    }
    Ok(evs)
}

fn decode_anthropic(
    event_name: Option<&str>,
    data: &Value,
) -> Result<Vec<Ev>, TranslateError> {
    let mut evs = Vec::new();
    match event_name.unwrap_or("") {
        "message_start" => {
            let msg = data.get("message").unwrap_or(data);
            evs.push(Ev::Start {
                model: msg.get("model").and_then(|v| v.as_str()).map(String::from),
                id: msg.get("id").and_then(|v| v.as_str()).map(String::from),
            });
            if let Some(u) = data.get("usage").or_else(|| msg.get("usage")) {
                evs.push(Ev::Usage(decode_anthropic_usage(u)));
            }
        }
        "content_block_start" => {
            let block = data.get("content_block").unwrap_or(data);
            match block.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "text" => evs.push(Ev::TextPiece(String::new())),
                "thinking" => evs.push(Ev::ThinkStart),
                "tool_use" => {
                    let id = block.get("id").and_then(|v| v.as_str()).unwrap_or_default();
                    let name = block.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                    evs.push(Ev::ToolStart { id: id.to_string(), name: name.to_string() });
                }
                _ => {}
            }
        }
        "content_block_delta" => {
            let delta = data.get("delta").unwrap_or(data);
            match delta.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "text_delta" => {
                    if let Some(t) = delta.get("text").and_then(|v| v.as_str()) {
                        evs.push(Ev::TextPiece(t.to_string()));
                    }
                }
                "thinking_delta" => {
                    if let Some(t) = delta.get("thinking").and_then(|v| v.as_str()) {
                        evs.push(Ev::ThinkPiece(t.to_string()));
                    }
                }
                "input_json_delta" => {
                    if let Some(p) = delta.get("partial_json").and_then(|v| v.as_str()) {
                        evs.push(Ev::ToolArgs(p.to_string()));
                    }
                }
                _ => {}
            }
        }
        "content_block_stop" => {}
        "message_delta" => {
            if let Some(u) = data.get("usage") {
                evs.push(Ev::Usage(decode_anthropic_usage(u)));
            }
            if let Some(reason) = data.get("stop_reason").and_then(|v| v.as_str()) {
                let seq = data.get("stop_sequence").and_then(|v| v.as_str()).map(String::from);
                evs.push(Ev::Finish(FinishReason::from_anthropic(reason), seq));
            }
        }
        "message_stop" => evs.push(Ev::Finish(FinishReason::Stop, None)),
        _ => {}
    }
    Ok(evs)
}

fn decode_gemini(data: &Value) -> Result<Vec<Ev>, TranslateError> {
    let mut evs = Vec::new();
    let cand = data.get("candidates").and_then(|v| v.as_array()).and_then(|a| a.first());
    if let Some(content) = cand.and_then(|c| c.get("content")) {
        if let Some(parts) = content.get("parts").and_then(|v| v.as_array()) {
            for p in parts {
                if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                    evs.push(Ev::TextPiece(t.to_string()));
                }
                if let Some(call) = p.get("functionCall").and_then(|v| v.as_object()) {
                    let name = call.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                    let id = call.get("id").and_then(|v| v.as_str()).unwrap_or_default();
                    let args = call.get("args").cloned().unwrap_or(Value::Null);
                    let args_s = serde_json::to_string(&args).unwrap_or_default();
                    evs.push(Ev::ToolStart { id: id.to_string(), name: name.to_string() });
                    evs.push(Ev::ToolEnd { id: id.to_string(), name: name.to_string(), args: args_s });
                }
            }
        }
    }
    if let Some(reason) = cand.and_then(|c| c.get("finishReason")).and_then(|v| v.as_str()) {
        evs.push(Ev::Finish(FinishReason::from_gemini(reason), None));
    }
    if let Some(u) = data.get("usageMetadata") {
        evs.push(Ev::Usage(decode_gemini_usage(u)));
    }
    Ok(evs)
}

fn decode_responses(
    event_name: Option<&str>,
    data: &Value,
) -> Result<Vec<Ev>, TranslateError> {
    let mut evs = Vec::new();
    match event_name.unwrap_or("") {
        "response.created" => {
            let resp = data.get("response").unwrap_or(data);
            evs.push(Ev::Start {
                model: resp.get("model").and_then(|v| v.as_str()).map(String::from),
                id: resp.get("id").and_then(|v| v.as_str()).map(String::from),
            });
        }
        "response.output_item.added" => {
            let item = data.get("item").unwrap_or(data);
            match item.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "function_call" => {
                    let id = item.get("call_id").and_then(|v| v.as_str()).unwrap_or_default();
                    let name = item.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                    evs.push(Ev::ToolStart { id: id.to_string(), name: name.to_string() });
                }
                "message" => {}
                _ => {}
            }
        }
        "response.content_part.added" | "response.output_text.delta" => {
            if let Some(t) = data.get("delta").and_then(|v| v.as_str()) {
                evs.push(Ev::TextPiece(t.to_string()));
            }
        }
        "response.function_call_arguments.delta" => {
            if let Some(p) = data.get("delta").and_then(|v| v.as_str()) {
                evs.push(Ev::ToolArgs(p.to_string()));
            }
        }
        "response.output_item.done" => {
            let item = data.get("item").unwrap_or(data);
            if item.get("type").and_then(|v| v.as_str()) == Some("function_call") {
                let id = item.get("call_id").and_then(|v| v.as_str()).unwrap_or_default();
                let name = item.get("name").and_then(|v| v.as_str()).unwrap_or_default();
                let args = item.get("arguments").and_then(|v| v.as_str()).unwrap_or_default();
                evs.push(Ev::ToolEnd { id: id.to_string(), name: name.to_string(), args: args.to_string() });
            }
        }
        "response.completed" => {
            let resp = data.get("response").unwrap_or(data);
            if let Some(u) = resp.get("usage") {
                evs.push(Ev::Usage(decode_responses_usage(u)));
            }
            let status = resp.get("status").and_then(|v| v.as_str()).unwrap_or("completed");
            let reason = if status == "incomplete" {
                FinishReason::Length
            } else {
                FinishReason::Stop
            };
            evs.push(Ev::Finish(reason, None));
        }
        _ => {}
    }
    Ok(evs)
}

// ---------- 编码：内部增量 → 目标协议 SSE ----------

impl StreamTranslator {
    fn encode_chat(&mut self, ev: &Ev) -> Result<Vec<StreamOutEvent>, TranslateError> {
        let mut out = Vec::new();
    match ev {
            Ev::Start { .. } | Ev::Usage(_) => {}
            Ev::ThinkStart | Ev::ThinkPiece(_) | Ev::TextPiece(_) | Ev::ToolStart { .. }
            | Ev::ToolArgs(_) | Ev::ToolEnd { .. } => {
                if !self.started {
                    self.started = true;
                    out.push(self.chat_chunk(&json!({"delta": {}})));
                }
                let mut delta = serde_json::Map::new();
                match ev {
                    Ev::ThinkPiece(s) => {
                        delta.insert("reasoning_content".to_string(), json!(s));
                    }
                    Ev::TextPiece(s) => {
                        delta.insert("content".to_string(), json!(s));
                    }
                    Ev::ToolStart { id, name } => {
                        let idx = self.tools.len().saturating_sub(1);
                        delta.insert(
                            "tool_calls".to_string(),
                            json!([{"index": idx, "id": id, "type": "function",
                                "function": {"name": name, "arguments": ""}}]),
                        );
                    }
                    Ev::ToolArgs(piece) => {
                        let idx = self.tools.len().saturating_sub(1);
                        delta.insert(
                            "tool_calls".to_string(),
                            json!([{"index": idx, "function": {"arguments": piece}}]),
                        );
                    }
                    _ => {}
                }
                if !delta.is_empty() {
                    out.push(self.chat_chunk(&json!({"delta": Value::Object(delta)})));
                }
            }
            Ev::Finish(_, _) => {}
        }
        Ok(out)
    }

    fn chat_chunk(&self, delta: &Value) -> StreamOutEvent {
        let mut choice = serde_json::Map::new();
        choice.insert("index".to_string(), json!(0));
        choice.insert("delta".to_string(), delta.get("delta").cloned().unwrap_or(Value::Null));
        let mut obj = serde_json::Map::new();
        if let Some(id) = &self.id {
            obj.insert("id".to_string(), json!(id));
        }
        if let Some(model) = &self.model {
            obj.insert("model".to_string(), json!(model));
        }
        obj.insert("object".to_string(), json!("chat.completion.chunk"));
        obj.insert("choices".to_string(), json!([Value::Object(choice)]));
        StreamOutEvent::new(Some("chat.completion.chunk"), &serde_json::to_string(&obj).unwrap())
    }

    fn encode_anthropic(&mut self, ev: &Ev) -> Result<Vec<StreamOutEvent>, TranslateError> {
        let mut out = Vec::new();
        match ev {
            Ev::Start { .. } => {
                self.ensure_anthropic_started(&mut out);
            }
            Ev::ThinkStart => {
                self.ensure_anthropic_started(&mut out);
                self.close_block(&mut out, BlockKind::Thinking);
                self.block = BlockKind::Thinking;
                self.block_index += 1;
                let b = json!({"type": "content_block_start", "index": self.block_index,
                    "content_block": {"type": "thinking", "thinking": ""}});
                out.push(StreamOutEvent::new(Some("content_block_start"), &serde_json::to_string(&b).unwrap()));
            }
            Ev::ThinkPiece(s) => {
                self.ensure_anthropic_started(&mut out);
                if self.block != BlockKind::Thinking {
                    self.encode_anthropic(&Ev::ThinkStart)?;
                }
                let d = json!({"type": "content_block_delta", "index": self.block_index,
                    "delta": {"type": "thinking_delta", "thinking": s}});
                out.push(StreamOutEvent::new(Some("content_block_delta"), &serde_json::to_string(&d).unwrap()));
            }
            Ev::TextPiece(s) => {
                self.ensure_anthropic_started(&mut out);
                if self.block != BlockKind::Text {
                    self.close_block(&mut out, BlockKind::Text);
                    self.block = BlockKind::Text;
                    self.block_index += 1;
                    let b = json!({"type": "content_block_start", "index": self.block_index,
                        "content_block": {"type": "text", "text": ""}});
                    out.push(StreamOutEvent::new(Some("content_block_start"), &serde_json::to_string(&b).unwrap()));
                }
                if !s.is_empty() {
                    let d = json!({"type": "content_block_delta", "index": self.block_index,
                        "delta": {"type": "text_delta", "text": s}});
                    out.push(StreamOutEvent::new(Some("content_block_delta"), &serde_json::to_string(&d).unwrap()));
                }
            }
            Ev::ToolStart { id, name } => {
                self.ensure_anthropic_started(&mut out);
                self.close_block(&mut out, BlockKind::Tool);
                self.block = BlockKind::Tool;
                self.block_index += 1;
                let b = json!({"type": "content_block_start", "index": self.block_index,
                    "content_block": {"type": "tool_use", "id": id, "name": name, "input": {}}});
                out.push(StreamOutEvent::new(Some("content_block_start"), &serde_json::to_string(&b).unwrap()));
            }
            Ev::ToolArgs(piece) => {
                self.ensure_anthropic_started(&mut out);
                let d = json!({"type": "content_block_delta", "index": self.block_index,
                    "delta": {"type": "input_json_delta", "partial_json": piece}});
                out.push(StreamOutEvent::new(Some("content_block_delta"), &serde_json::to_string(&d).unwrap()));
            }
            Ev::ToolEnd { .. } => {
                self.close_block(&mut out, BlockKind::Tool);
            }
            Ev::Usage(_) | Ev::Finish(_, _) => {}
        }
        Ok(out)
    }

    fn ensure_anthropic_started(&mut self, out: &mut Vec<StreamOutEvent>) {
        if !self.started {
            self.started = true;
            let msg = json!({
                "type": "message_start",
                "message": {"id": self.id, "model": self.model, "content": []},
                "usage": {"input_tokens": 0, "output_tokens": 0}
            });
            out.push(StreamOutEvent::new(Some("message_start"), &serde_json::to_string(&msg).unwrap()));
        }
    }

    fn close_block(&mut self, out: &mut Vec<StreamOutEvent>, next: BlockKind) {
        if self.block != BlockKind::None && self.block != next {
            let b = json!({"type": "content_block_stop", "index": self.block_index});
            out.push(StreamOutEvent::new(Some("content_block_stop"), &serde_json::to_string(&b).unwrap()));
        }
    }

    fn encode_gemini(&mut self, _ev: &Ev) -> Result<Vec<StreamOutEvent>, TranslateError> {
        // Gemini 分片在收尾事件里汇总为候选 parts；增量阶段不单独发块。
        Ok(Vec::new())
    }

    fn encode_responses(&mut self, ev: &Ev) -> Result<Vec<StreamOutEvent>, TranslateError> {
        let mut out = Vec::new();
        match ev {
            Ev::Start { .. } => {
                self.started = true;
                let b = json!({"type": "response.created",
                    "response": {"id": self.id, "model": self.model, "status": "in_progress"}});
                out.push(StreamOutEvent::new(Some("response.created"), &serde_json::to_string(&b).unwrap()));
            }
            Ev::TextPiece(s) => {
                if !self.started {
                    out.append(&mut self.encode_responses(&Ev::Start { model: None, id: None })?);
                }
                let d = json!({"type": "response.output_text.delta", "delta": s});
                out.push(StreamOutEvent::new(Some("response.output_text.delta"), &serde_json::to_string(&d).unwrap()));
            }
            Ev::ToolStart { id, name } => {
                if !self.started {
                    out.append(&mut self.encode_responses(&Ev::Start { model: None, id: None })?);
                }
                let item = json!({"type": "function_call", "call_id": id, "name": name, "arguments": ""});
                let b = json!({"type": "response.output_item.added", "item": item});
                out.push(StreamOutEvent::new(Some("response.output_item.added"), &serde_json::to_string(&b).unwrap()));
            }
            Ev::ToolArgs(piece) => {
                let id = self.tools.last().map(|t| t.id.clone()).unwrap_or_default();
                let d = json!({"type": "response.function_call_arguments.delta", "item_id": id, "delta": piece});
                out.push(StreamOutEvent::new(Some("response.function_call_arguments.delta"), &serde_json::to_string(&d).unwrap()));
            }
            Ev::ToolEnd { id, name, args } => {
                let item = json!({"type": "function_call", "call_id": id, "name": name, "arguments": args});
                let b = json!({"type": "response.output_item.done", "item": item});
                out.push(StreamOutEvent::new(Some("response.output_item.done"), &serde_json::to_string(&b).unwrap()));
            }
            Ev::ThinkStart | Ev::ThinkPiece(_) | Ev::Usage(_) | Ev::Finish(_, _) => {}
        }
        Ok(out)
    }

    fn encode_finish(&mut self) -> Result<Vec<StreamOutEvent>, TranslateError> {
        match self.to {
            WireFormat::OpenAiChat => {
                let mut out = Vec::new();
                let finish = self.finish.clone().unwrap_or(FinishReason::Stop);
                let mut choice = serde_json::Map::new();
                choice.insert("index".to_string(), json!(0));
                choice.insert("delta".to_string(), json!({}));
                choice.insert("finish_reason".to_string(), json!(finish.to_openai()));
                let mut obj = serde_json::Map::new();
                if let Some(id) = &self.id {
                    obj.insert("id".to_string(), json!(id));
                }
                if let Some(model) = &self.model {
                    obj.insert("model".to_string(), json!(model));
                }
                obj.insert("object".to_string(), json!("chat.completion.chunk"));
                obj.insert("choices".to_string(), json!([Value::Object(choice)]));
                if let Some(u) = encode_chat_usage(&self.usage) {
                    obj.insert("usage".to_string(), u);
                }
                out.push(StreamOutEvent::new(Some("chat.completion.chunk"), &serde_json::to_string(&obj).unwrap()));
                out.push(StreamOutEvent::new(None, "[DONE]"));
                Ok(out)
            }
            WireFormat::AnthropicMessages => {
                let mut out = Vec::new();
                // 关闭当前未收尾块。
                self.close_block(&mut out, BlockKind::None);
                let finish = self.finish.clone().unwrap_or(FinishReason::Stop);
                let delta = json!({
                    "type": "message_delta",
                    "stop_reason": finish.to_anthropic(),
                    "stop_sequence": self.stop_sequence,
                    "usage": encode_anthropic_usage(&self.usage)
                });
                out.push(StreamOutEvent::new(Some("message_delta"), &serde_json::to_string(&delta).unwrap()));
                out.push(StreamOutEvent::new(Some("message_stop"), "{}"));
                Ok(out)
            }
            WireFormat::GeminiGenerate => {
                let mut part_values: Vec<Value> = Vec::new();
                if !self.text_buf.is_empty() {
                    part_values.push(json!({"text": self.text_buf}));
                }
                for t in &self.tools {
                    part_values.push(json!({"functionCall": {"name": t.name, "args": serde_json::from_str::<Value>(&t.args).unwrap_or(Value::Null), "id": t.id}}));
                }
                let finish = self.finish.clone().unwrap_or(FinishReason::Stop);
                let cand = json!({
                    "index": 0,
                    "content": {"role": "model", "parts": json!(part_values)},
                    "finishReason": finish.to_gemini()
                });
                let mut obj = serde_json::Map::new();
                obj.insert("candidates".to_string(), json!([cand]));
                if let Some(u) = encode_gemini_usage(&self.usage) {
                    obj.insert("usageMetadata".to_string(), u);
                }
                Ok(vec![StreamOutEvent::new(Some("generateContent"), &serde_json::to_string(&obj).unwrap())])
            }
            WireFormat::OpenAiResponses => {
                let mut out: Vec<StreamOutEvent> = Vec::new();
                let mut output: Vec<Value> = Vec::new();
                for t in &self.tools {
                    output.push(json!({"type": "function_call", "call_id": t.id, "name": t.name, "arguments": t.args}));
                    let item = json!({"type": "function_call", "call_id": t.id, "name": t.name, "arguments": t.args});
                    out.push(StreamOutEvent::new(
                        Some("response.output_item.done"),
                        &serde_json::to_string(&json!({"type":"response.output_item.done","item":item})).unwrap(),
                    ));
                }
                if !self.text_buf.is_empty() {
                    output.push(json!({"type": "message", "role": "assistant",
                        "content": [{"type": "output_text", "text": self.text_buf}]}));
                }
                let finish = self.finish.clone().unwrap_or(FinishReason::Stop);
                let status = match finish {
                    FinishReason::Length => "incomplete",
                    FinishReason::ContentFilter => "incomplete",
                    _ => "completed",
                };
                let mut resp = serde_json::Map::new();
                if let Some(id) = &self.id {
                    resp.insert("id".to_string(), json!(id));
                }
                if let Some(model) = &self.model {
                    resp.insert("model".to_string(), json!(model));
                }
                resp.insert("status".to_string(), json!(status));
                resp.insert("output".to_string(), json!(output));
                if let Some(u) = encode_responses_usage(&self.usage) {
                    resp.insert("usage".to_string(), u);
                }
                let b = json!({"type": "response.completed", "response": Value::Object(resp)});
                out.push(StreamOutEvent::new(Some("response.completed"), &serde_json::to_string(&b).unwrap()));
                Ok(out)
            }
        }
    }
}

// ---------- usage 解码/编码（流） ----------

fn decode_chat_usage(u: &Value) -> UsageIR {
    let Some(o) = u.as_object() else { return UsageIR::default() };
    UsageIR {
        prompt_tokens: o.get("prompt_tokens").and_then(|v| v.as_u64()),
        completion_tokens: o.get("completion_tokens").and_then(|v| v.as_u64()),
        total_tokens: o.get("total_tokens").and_then(|v| v.as_u64()),
        cached_tokens: o.get("prompt_tokens_details").and_then(|d| d.get("cached_tokens")).and_then(|v| v.as_u64()),
        reasoning_tokens: o.get("completion_tokens_details").and_then(|d| d.get("reasoning_tokens")).and_then(|v| v.as_u64()),
        ..Default::default()
    }
}

fn encode_chat_usage(u: &UsageIR) -> Option<Value> {
    super::openai_chat::encode_usage(u)
}

fn decode_anthropic_usage(u: &Value) -> UsageIR {
    let Some(o) = u.as_object() else { return UsageIR::default() };
    UsageIR {
        prompt_tokens: o.get("input_tokens").and_then(|v| v.as_u64()),
        completion_tokens: o.get("output_tokens").and_then(|v| v.as_u64()),
        cache_read: o.get("cache_read_input_tokens").and_then(|v| v.as_u64()),
        cache_creation: o.get("cache_creation_input_tokens").and_then(|v| v.as_u64()),
        ..Default::default()
    }
}

fn encode_anthropic_usage(u: &UsageIR) -> Value {
    let mut o = serde_json::Map::new();
    if let Some(p) = u.prompt_tokens {
        o.insert("input_tokens".to_string(), json!(p));
    }
    if let Some(c) = u.completion_tokens {
        o.insert("output_tokens".to_string(), json!(c));
    }
    if let Some(r) = u.cache_read {
        o.insert("cache_read_input_tokens".to_string(), json!(r));
    }
    if let Some(c) = u.cache_creation {
        o.insert("cache_creation_input_tokens".to_string(), json!(c));
    }
    Value::Object(o)
}

fn decode_gemini_usage(u: &Value) -> UsageIR {
    let Some(o) = u.as_object() else { return UsageIR::default() };
    UsageIR {
        prompt_tokens: o.get("promptTokenCount").and_then(|v| v.as_u64()),
        completion_tokens: o.get("candidatesTokenCount").and_then(|v| v.as_u64()),
        cache_read: o.get("cachedContentTokenCount").and_then(|v| v.as_u64()),
        reasoning_tokens: o.get("thoughtTokenCount").and_then(|v| v.as_u64()),
        ..Default::default()
    }
}

fn encode_gemini_usage(u: &UsageIR) -> Option<Value> {
    super::gemini::encode_usage(u)
}

fn decode_responses_usage(u: &Value) -> UsageIR {
    let Some(o) = u.as_object() else { return UsageIR::default() };
    UsageIR {
        prompt_tokens: o.get("input_tokens").and_then(|v| v.as_u64()),
        completion_tokens: o.get("output_tokens").and_then(|v| v.as_u64()),
        total_tokens: o.get("total_tokens").and_then(|v| v.as_u64()),
        cached_tokens: o.get("input_tokens_details").and_then(|d| d.get("cached_tokens")).and_then(|v| v.as_u64()),
        reasoning_tokens: o.get("output_tokens_details").and_then(|d| d.get("reasoning_tokens")).and_then(|v| v.as_u64()),
        ..Default::default()
    }
}

fn encode_responses_usage(u: &UsageIR) -> Option<Value> {
    super::openai_responses::encode_usage(u)
}
