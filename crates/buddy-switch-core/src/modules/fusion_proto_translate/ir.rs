//! 统一中间表示（IR）。
//!
//! 四协议（OpenAI Chat Completions / OpenAI Responses / Anthropic Messages /
//! Google Gemini GenerateContent）的请求体、非流式响应体先被解析为本模块的 IR，
//! 再由目标协议编码器序列化。流事件则在 `stream.rs` 中先解码为内部事件，再编码。
//!
//! 字段语义对照上游 Magpie（固定 SHA `1161d7fa`）：`internal/gateway/ir.go`、
//! `internal/gateway/chat_messages.go`、`internal/gateway/gemini_parts.go`。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// 四协议线格式。4 × 3 = 12 个异协议方向；同格式直通规范化。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WireFormat {
    /// OpenAI Chat Completions (`/v1/chat/completions`)。
    OpenAiChat,
    /// OpenAI Responses (`/v1/responses`)。
    OpenAiResponses,
    /// Anthropic Messages (`/v1/messages`)。
    AnthropicMessages,
    /// Google Gemini GenerateContent。
    GeminiGenerate,
}

impl WireFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            WireFormat::OpenAiChat => "openai_chat",
            WireFormat::OpenAiResponses => "openai_responses",
            WireFormat::AnthropicMessages => "anthropic_messages",
            WireFormat::GeminiGenerate => "gemini_generate",
        }
    }

    pub fn parse(s: &str) -> Option<WireFormat> {
        match s {
            "openai_chat" | "chat" | "openai" => Some(WireFormat::OpenAiChat),
            "openai_responses" | "responses" => Some(WireFormat::OpenAiResponses),
            "anthropic_messages" | "anthropic" | "messages" => Some(WireFormat::AnthropicMessages),
            "gemini_generate" | "gemini" | "generatecontent" => Some(WireFormat::GeminiGenerate),
            _ => None,
        }
    }
}

/// 一条规范化后的请求消息。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MessageIR {
    /// `user` | `assistant` | `tool` | `system` | `developer`。
    pub role: String,
    pub parts: Vec<Part>,
    /// assistant 消息发起的工具调用。
    pub tool_calls: Vec<CallIR>,
    /// `tool` 消息回答的调用 id（Anthropic `tool_use_id` / Gemini `functionResponse` id）。
    pub tool_call_id: Option<String>,
    pub name: Option<String>,
    /// assistant 的 reasoning / thinking 文本（OpenAI `reasoning_content`）。
    pub reasoning: Option<String>,
    /// `tool` 消息是否失败（Anthropic `is_error`）。
    pub is_error: bool,
}

impl MessageIR {
    pub fn user(parts: Vec<Part>) -> Self {
        MessageIR { role: "user".to_string(), parts, ..Default::default() }
    }

    pub fn assistant(parts: Vec<Part>, calls: Vec<CallIR>) -> Self {
        MessageIR {
            role: "assistant".to_string(),
            parts,
            tool_calls: calls,
            ..Default::default()
        }
    }
}

/// 消息内容块。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Part {
    Text { text: String },
    Image {
        url: String,
        media_type: Option<String>,
        detail: Option<String>,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        parts: Vec<Part>,
        is_error: bool,
    },
    Thinking {
        text: String,
        signature: Option<String>,
    },
}

impl Part {
    pub fn text(text: impl Into<String>) -> Self {
        Part::Text { text: text.into() }
    }

    /// 块内文本拼接：文本块直接取；其余块不贡献文本。
    pub fn text_of(parts: &[Part]) -> String {
        let mut b = String::new();
        for p in parts {
            if let Part::Text { text } = p {
                b.push_str(text);
            }
        }
        b
    }
}

/// 一个工具调用（id / name / arguments 为 JSON 字符串）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CallIR {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// 工具声明。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolSpec {
    /// `function` | `custom`。
    pub kind: String,
    pub name: String,
    pub description: Option<String>,
    pub parameters: Option<Value>,
    pub strict: Option<bool>,
    /// 自定义工具原始对象，编码时原样透传（上游 `custom` 工具不拆解）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<Value>,
}

/// 工具选择模式。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub enum ToolChoice {
    #[default]
    Auto,
    None,
    Required,
    Tool { name: String },
    /// 无法规范化时保留原始值（自定义工具选择）。
    Raw(Value),
}

/// 思考配置：是否开启、Anthropic 预算 token 数。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThinkingIR {
    pub enabled: bool,
    pub budget_tokens: Option<u64>,
}

/// 规范化后的请求 IR。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RequestIR {
    pub model: Option<String>,
    pub system: Vec<String>,
    pub messages: Vec<MessageIR>,
    pub tools: Vec<ToolSpec>,
    pub tool_choice: ToolChoice,
    pub max_tokens: Option<u64>,
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub stop: Vec<String>,
    /// 规范化为 OpenAI `response_format` 形状的结构化输出要求。
    pub response_format: Option<Value>,
    /// 归一化后的推理档位：`none|minimal|low|medium|high|xhigh|max|persistent`。
    pub effort: Option<String>,
    pub thinking: Option<ThinkingIR>,
    /// 上游没读取、也无法规范化的顶层字段，编码时原样透传（不伪造）。
    pub extra: Map<String, Value>,
}

/// 收尾原因（finish / stop reason）的内部规范。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FinishReason {
    /// 自然结束（Anthropic `end_turn` / Gemini `STOP`）。
    #[default]
    Stop,
    /// 达到输出上限（Anthropic `max_tokens` / Gemini `MAX_TOKENS` / Chat `length`）。
    Length,
    /// 发起工具调用（Anthropic `tool_use` / Chat `tool_calls`）。
    ToolCalls,
    /// 安全/内容过滤（Gemini `SAFETY`/`RECITATION` / Chat `content_filter`）。
    ContentFilter,
    /// 命中停止序列（Anthropic `stop_sequence`）。
    StopSequence,
    Other(String),
}

impl FinishReason {
    pub fn from_openai(s: &str) -> FinishReason {
        match s {
            "stop" => FinishReason::Stop,
            "length" => FinishReason::Length,
            "tool_calls" | "function_call" => FinishReason::ToolCalls,
            "content_filter" => FinishReason::ContentFilter,
            other => FinishReason::Other(other.to_string()),
        }
    }

    pub fn from_anthropic(s: &str) -> FinishReason {
        match s {
            "end_turn" | "end_message" | "refusal" => FinishReason::Stop,
            "max_tokens" => FinishReason::Length,
            "tool_use" | "server_tool_use" => FinishReason::ToolCalls,
            "stop_sequence" => FinishReason::StopSequence,
            "pause_turn" => FinishReason::Stop,
            other => FinishReason::Other(other.to_string()),
        }
    }

    pub fn from_gemini(s: &str) -> FinishReason {
        match s {
            "STOP" | "FINISH_REASON_STOP" | "OTHER" | "FINISH_REASON_OTHER" => FinishReason::Stop,
            "MAX_TOKENS" | "FINISH_REASON_MAX_TOKENS" => FinishReason::Length,
            "SAFETY" | "RECITATION" | "FINISH_REASON_SAFETY" | "FINISH_REASON_RECITATION" => {
                FinishReason::ContentFilter
            }
            "MALFORMED_FUNCTION_CALL" | "FINISH_REASON_MALFORMED_FUNCTION_CALL" => {
                FinishReason::ToolCalls
            }
            other => FinishReason::Other(other.to_string()),
        }
    }

    pub fn to_openai(&self) -> &'static str {
        match self {
            FinishReason::Stop => "stop",
            FinishReason::Length => "length",
            FinishReason::ToolCalls => "tool_calls",
            FinishReason::ContentFilter => "content_filter",
            FinishReason::StopSequence => "stop",
            FinishReason::Other(_) => "stop",
        }
    }

    pub fn to_anthropic(&self) -> &'static str {
        match self {
            FinishReason::Stop => "end_turn",
            FinishReason::Length => "max_tokens",
            FinishReason::ToolCalls => "tool_use",
            FinishReason::ContentFilter => "end_turn",
            FinishReason::StopSequence => "stop_sequence",
            FinishReason::Other(_) => "end_turn",
        }
    }

    pub fn to_gemini(&self) -> &'static str {
        match self {
            FinishReason::Stop => "STOP",
            FinishReason::Length => "MAX_TOKENS",
            FinishReason::ToolCalls => "OTHER",
            FinishReason::ContentFilter => "SAFETY",
            FinishReason::StopSequence => "STOP",
            FinishReason::Other(_) => "STOP",
        }
    }
}

/// token 使用量对齐。缺字段一律不伪造（上游缺省即 `None`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UsageIR {
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
    /// OpenAI `prompt_tokens_details.cached_tokens`。
    pub cached_tokens: Option<u64>,
    /// Anthropic `cache_read_input_tokens` / Gemini `cachedContentTokenCount`。
    pub cache_read: Option<u64>,
    /// Anthropic `cache_creation_input_tokens`。
    pub cache_creation: Option<u64>,
    pub reasoning_tokens: Option<u64>,
}

/// 规范化后的非流式响应 IR。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResponseIR {
    pub id: Option<String>,
    pub model: Option<String>,
    pub text: String,
    pub parts: Vec<Part>,
    pub tool_calls: Vec<CallIR>,
    pub thinking_text: Option<String>,
    pub finish: FinishReason,
    pub stop_sequence: Option<String>,
    pub usage: UsageIR,
}

/// 规范化 IR：
/// 1. assistant 消息里的 `ToolUse` 块收敛进 `tool_calls`，`Thinking` 块文本收敛进 `reasoning`；
/// 2. 任意消息里的 `ToolResult` 块拆成独立 `tool` 消息，并带上 `tool_call_id`/错误标记。
/// 使后续各协议编码器只看统一字段。
pub fn normalize_request(ir: &mut RequestIR) {
    for m in ir.messages.iter_mut() {
        if m.role != "assistant" {
            continue;
        }
        let mut calls: Vec<CallIR> = Vec::new();
        let mut thinking: Option<String> = None;
        m.parts.retain(|p| match p {
            Part::ToolUse { id, name, input } => {
                calls.push(CallIR {
                    id: id.clone(),
                    name: name.clone(),
                    arguments: serde_json::to_string(input).unwrap_or_default(),
                });
                false
            }
            Part::Thinking { text, .. } => {
                thinking = Some(text.clone());
                false
            }
            _ => true,
        });
        m.tool_calls.extend(calls);
        if m.reasoning.is_none() {
            m.reasoning = thinking;
        }
    }

    let mut expanded: Vec<MessageIR> = Vec::new();
    for m in ir.messages.drain(..) {
        let mut rest: Vec<Part> = Vec::new();
        let mut results: Vec<(String, Vec<Part>, bool)> = Vec::new();
        for p in m.parts {
            match p {
                Part::ToolResult { tool_use_id, parts, is_error } => {
                    results.push((tool_use_id, parts, is_error));
                }
                other => rest.push(other),
            }
        }
        if !rest.is_empty() || m.role != "tool" {
            expanded.push(MessageIR { parts: rest, ..m });
        }
        for (tool_use_id, parts, is_error) in results {
            expanded.push(MessageIR {
                role: "tool".to_string(),
                parts,
                tool_call_id: (!tool_use_id.is_empty()).then(|| tool_use_id),
                name: None,
                reasoning: None,
                is_error,
                tool_calls: Vec::new(),
            });
        }
    }
    ir.messages = expanded;
}

/// 规范化响应 IR：把残余 `ToolUse`/`Thinking` 块收敛进工具调用与思考文本。
pub fn normalize_response(ir: &mut ResponseIR) {
    let mut calls: Vec<CallIR> = Vec::new();
    let mut thinking: Option<String> = None;
    ir.parts.retain(|p| match p {
        Part::ToolUse { id, name, input } => {
            calls.push(CallIR {
                id: id.clone(),
                name: name.clone(),
                arguments: serde_json::to_string(input).unwrap_or_default(),
            });
            false
        }
        Part::Thinking { text, .. } => {
            thinking = Some(text.clone());
            false
        }
        _ => true,
    });
    ir.tool_calls.extend(calls);
    if ir.thinking_text.is_none() {
        ir.thinking_text = thinking;
    }
}

/// 转换错误。
#[derive(Debug, Clone)]
pub struct TranslateError {
    pub message: String,
}

impl TranslateError {
    pub fn new(msg: impl Into<String>) -> Self {
        TranslateError { message: msg.into() }
    }
}

impl std::fmt::Display for TranslateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TranslateError {}

impl From<serde_json::Error> for TranslateError {
    fn from(e: serde_json::Error) -> Self {
        TranslateError::new(format!("invalid JSON: {e}"))
    }
}

/// 便捷取值：从 `Value` 里按字符串键取一个对象。
pub fn as_obj(v: &Value) -> Option<&Map<String, Value>> {
    v.as_object()
}

/// 便捷取值：字符串字段，空串视为缺省。
pub fn clean_str(v: &Value) -> Option<String> {
    let s = v.as_str()?;
    let s = s.trim();
    if s.is_empty() { None } else { Some(s.to_string()) }
}
