//! `fusion_proto_translate`：N×M 四协议转换基础纯函数内核。
//!
//! 支持 OpenAI Chat Completions / OpenAI Responses / Anthropic Messages /
//! Google Gemini GenerateContent 四协议：
//! - [`convert_request`]：12 个异协议方向请求体转换（4×3）；
//! - [`convert_response`]：12 个异协议方向非流式响应转换；
//! - [`stream::StreamTranslator`]：SSE 流事件状态机跨协议互转。
//!
//! 本模块只提供纯函数 / 纯内存状态机，**不新建 HTTP 服务、不改任何转发路由**；
//! 供主网关既有转发链路按需调用。上游规则忠实移植自 Magpie 固定 SHA
//! `1161d7fa77716470b9113980abd2404f0cfa0b2b`（`internal/gateway/`）。

pub mod anthropic;
pub mod common;
pub mod effort;
pub mod gemini;
pub mod ir;
pub mod openai_chat;
pub mod openai_responses;
pub mod schema;
pub mod stream;

use serde_json::Value;
pub use ir::{
    normalize_request, normalize_response, CallIR, FinishReason, MessageIR, Part, RequestIR,
    ResponseIR, ToolChoice, ToolSpec, TranslateError, UsageIR, WireFormat,
};
pub use stream::StreamOutEvent;
pub use stream::StreamTranslator;

/// 把一个请求体从 `from` 协议转换为 `to` 协议。
///
/// 同格式直通（原样返回）；异协议先解码为 IR 再编码。
pub fn convert_request(
    from: WireFormat,
    to: WireFormat,
    body: &Value,
) -> Result<Value, TranslateError> {
    if from == to {
        return Ok(body.clone());
    }
    let ir = decode_request(from, body)?;
    encode_request(to, &ir)
}

/// 把一个非流式响应体从 `from` 协议转换为 `to` 协议。
pub fn convert_response(
    from: WireFormat,
    to: WireFormat,
    body: &Value,
) -> Result<Value, TranslateError> {
    if from == to {
        return Ok(body.clone());
    }
    let ir = decode_response(from, body)?;
    encode_response(to, &ir)
}

fn decode_request(from: WireFormat, body: &Value) -> Result<RequestIR, TranslateError> {
    if !body.is_object() {
        return Err(TranslateError::new("request body must be a JSON object"));
    }
    let mut ir = match from {
        WireFormat::OpenAiChat => openai_chat::decode_request(body)?,
        WireFormat::OpenAiResponses => openai_responses::decode_request(body)?,
        WireFormat::AnthropicMessages => anthropic::decode_request(body)?,
        WireFormat::GeminiGenerate => gemini::decode_request(body)?,
    };
    normalize_request(&mut ir);
    Ok(ir)
}

fn encode_request(to: WireFormat, ir: &RequestIR) -> Result<Value, TranslateError> {
    match to {
        WireFormat::OpenAiChat => openai_chat::encode_request(ir),
        WireFormat::OpenAiResponses => openai_responses::encode_request(ir),
        WireFormat::AnthropicMessages => anthropic::encode_request(ir),
        WireFormat::GeminiGenerate => gemini::encode_request(ir),
    }
}

fn decode_response(from: WireFormat, body: &Value) -> Result<ResponseIR, TranslateError> {
    if !body.is_object() {
        return Err(TranslateError::new("response body must be a JSON object"));
    }
    let mut ir = match from {
        WireFormat::OpenAiChat => openai_chat::decode_response(body)?,
        WireFormat::OpenAiResponses => openai_responses::decode_response(body)?,
        WireFormat::AnthropicMessages => anthropic::decode_response(body)?,
        WireFormat::GeminiGenerate => gemini::decode_response(body)?,
    };
    normalize_response(&mut ir);
    Ok(ir)
}

fn encode_response(to: WireFormat, ir: &ResponseIR) -> Result<Value, TranslateError> {
    match to {
        WireFormat::OpenAiChat => openai_chat::encode_response(ir),
        WireFormat::OpenAiResponses => openai_responses::encode_response(ir),
        WireFormat::AnthropicMessages => anthropic::encode_response(ir),
        WireFormat::GeminiGenerate => gemini::encode_response(ir),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod facade_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn same_format_passthrough() {
        let body = json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]});
        let out = convert_request(WireFormat::OpenAiChat, WireFormat::OpenAiChat, &body).unwrap();
        assert_eq!(out, body);
    }

    #[test]
    fn rejects_non_object_request() {
        let body = json!([1, 2, 3]);
        assert!(convert_request(WireFormat::OpenAiChat, WireFormat::AnthropicMessages, &body).is_err());
    }

    #[test]
    fn wire_format_round_trip_parse() {
        for s in ["openai_chat", "openai_responses", "anthropic_messages", "gemini_generate"] {
            let w = WireFormat::parse(s).unwrap();
            assert_eq!(w.as_str(), s);
        }
        assert!(WireFormat::parse("bogus").is_none());
    }
}
