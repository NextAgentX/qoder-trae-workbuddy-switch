//! v15 R3：上游账本 2API **转发编排纯函数层**（可单测，不直接发 HTTP）。
//!
//! 职责：按 `UpstreamAdapter` 的协议 / base / 鉴权头，把进来的 OpenAI chat 请求
//! 规划成上游请求（URL / 头 / body），并把上游响应（非流式 JSON / SSE 事件）归一化回
//! OpenAI chat completion 形状。真正的 reqwest 连接 / 流式透传由宿主服务层
//! （`dedicated_port.rs` Tauri / server 双份）调用本层完成。
//!
//! # 支持协议
//! - `openai`：请求/响应原样透传（模型字段兜底）。
//! - `anthropic`：OpenAI messages → Anthropic `messages`（system 提取、content 拼接、`max_tokens` 兜底）；
//!   响应 Anthropic `content_block` → OpenAI 消息；SSE `content_block_delta` → OpenAI delta。
//! - `gemini`：OpenAI messages → Gemini `contents` / `systemInstruction`；响应 candidate parts
//!   → OpenAI 消息；SSE chunk → OpenAI delta。
//! - `mixed`：无法判定协议，规划时返回错误，不伪造可用。

use serde_json::{json, Value};
use std::collections::HashMap;

use super::upstream_providers::UpstreamAdapter;

/// 上游协议。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayProtocol {
    OpenAi,
    Anthropic,
    Gemini,
    Mixed,
}

impl RelayProtocol {
    pub fn parse(value: &str) -> Self {
        match value {
            "anthropic" => Self::Anthropic,
            "gemini" => Self::Gemini,
            "openai" => Self::OpenAi,
            _ => Self::Mixed,
        }
    }
}

/// 一次转发规划结果：上游 URL、请求头、规范化后的请求体。
#[derive(Clone, Debug, PartialEq)]
pub struct RelayRequest {
    pub url: String,
    pub headers: HashMap<String, String>,
    pub body: Value,
}

/// 归一化后的 token 用量（无 usage 时为 None，绝不外推 0）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct RelayUsage {
    pub prompt: u64,
    pub completion: u64,
    pub cached: u64,
}

/// 归一化后的非流式响应：拼接文本 + 用量。
#[derive(Clone, Debug, PartialEq, Default)]
pub struct RelayCompletion {
    pub content: String,
    pub usage: Option<RelayUsage>,
}

/// 错误分类：HTTP 状态码 + 机器可读 code（`auth` / `rate_limit` / `model_not_found` / `upstream_error`）。
pub fn classify_error(status: u16) -> (u16, &'static str) {
    match status {
        401 | 403 => (401, "auth"),
        429 => (429, "rate_limit"),
        404 => (404, "model_not_found"),
        _ => (502, "upstream_error"),
    }
}

/// SSE 事件行首：`event:` / `data:` / 注释 `:`。
fn sse_first_byte(byte: u8) -> bool {
    matches!(byte, b'e' | b'd' | b':')
}

/// 判定上游 **2xx** 是否根本不是模型 API 的应答（网页登录页 / Cloudflare 挑战页 / 空体 /
/// 非 JSON 非 SSE）。
///
/// 对齐 magpie `internal/provider/notapi.go`：这类应答若按成功透传，Agent 会拿到一个
/// 空答案并误判「模型已回答」（magpie #1012：Codex 收到 relay 的 text/html 页面，
/// 报 `stream closed before response.completed`）。这里返回原因文案；调用层按 502 失败处理。
///
/// - 非 2xx 与 204 不在这里判（host 层已按状态码分类）；
/// - 压缩体首字节看不出形状，放行交给读取层；
/// - `head` 取应答前若干字节即可（magpie 也只看开头）。
pub fn non_api_reply_reason(
    status: u16,
    content_type: Option<&str>,
    head: &[u8],
) -> Option<&'static str> {
    if !(200..300).contains(&status) || status == 204 {
        return None;
    }
    let ct = content_type.unwrap_or("").to_ascii_lowercase();
    if ct.starts_with("text/html") {
        return Some("上游返回了网页登录页/挑战页，不是模型 API 应答");
    }
    let trimmed: Vec<u8> = head.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect();
    if trimmed.is_empty() {
        return Some("上游 2xx 应答为空体，不是模型 API 应答");
    }
    let first = trimmed[0];
    if ct.contains("json") && first != b'{' && first != b'[' && !sse_first_byte(first) {
        return Some("上游应答不是 JSON，不是模型 API 应答");
    }
    // 没有 content-type 或类型宽松时，按 HTML 起始标签兜底识别网页。
    let text = String::from_utf8_lossy(&trimmed).to_ascii_lowercase();
    let html_start = text.starts_with("<!doctype")
        || text.starts_with("<html")
        || text.starts_with("<head")
        || text.starts_with("<body");
    if html_start {
        return Some("上游返回了网页，不是模型 API 应答");
    }
    None
}

fn normalize_base(base: &str) -> String {
    base.trim_end_matches('/').to_string()
}

fn join_url(base: &str, suffix: &str) -> String {
    let base = normalize_base(base);
    if base.ends_with("/v1") {
        format!("{base}{suffix}")
    } else {
        format!("{base}/v1{suffix}")
    }
}

/// 从一条 OpenAI 消息里抽出纯文本（content 为字符串，或内容块数组拼接）。
fn message_text(message: &Value) -> String {
    match message.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| {
                part.get("text")
                    .and_then(|v| v.as_str())
                    .or_else(|| part.as_str())
            })
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

fn auth_headers(adapter: &UpstreamAdapter, token: &str) -> HashMap<String, String> {
    let mut headers = HashMap::new();
    let value = match adapter.auth_scheme.as_deref() {
        Some(scheme) => format!("{scheme} {token}"),
        None => token.to_string(),
    };
    headers.insert(adapter.auth_header.clone(), value);
    headers.insert("Content-Type".into(), "application/json".into());
    headers
}

/// 把进来的 OpenAI chat 请求规划为上游请求。
///
/// `stream` 只影响 Accept 头与 Gemini 动作名；body 形状按协议转换。
pub fn plan_request(
    adapter: &UpstreamAdapter,
    model: &str,
    incoming: &Value,
    stream: bool,
) -> Result<RelayRequest, String> {
    let base = adapter.base_url.as_deref().ok_or_else(|| "上游 base 未配置".to_string())?;
    if model.trim().is_empty() {
        return Err("请求体缺少 model 字段".to_string());
    }
    let mut headers = auth_headers(adapter, ""); // token 由服务层填进鉴权头值
    if stream {
        headers.insert("Accept".into(), "text/event-stream".into());
    }

    let protocol = RelayProtocol::parse(adapter.protocol.as_str());
    let body = match protocol {
        RelayProtocol::OpenAi => {
            let mut body = incoming.clone();
            if let Some(obj) = body.as_object_mut() {
                obj.insert("model".into(), json!(model));
            }
            body
        }
        RelayProtocol::Anthropic => anthropic_body(incoming, model),
        RelayProtocol::Gemini => gemini_body(incoming, model, stream),
        RelayProtocol::Mixed => return Err(format!("协议「{}」无法判定，未接线", adapter.protocol)),
    };

    let url = match protocol {
        RelayProtocol::OpenAi => join_url(base, "/chat/completions"),
        RelayProtocol::Anthropic => format!("{}/v1/messages", normalize_base(base)),
        RelayProtocol::Gemini => {
            let action = if stream { "streamGenerateContent" } else { "generateContent" };
            format!("{}/models/{model}:{action}", normalize_base(base))
        }
        RelayProtocol::Mixed => unreachable!("body 规划已对 Mixed 返回错误"),
    };

    Ok(RelayRequest { url, headers, body })
}

/// OpenAI messages → Anthropic `messages`（system 单列，内容拼接）。
fn anthropic_body(incoming: &Value, model: &str) -> Value {
    let mut system_parts: Vec<String> = Vec::new();
    let mut messages: Vec<Value> = Vec::new();
    if let Some(list) = incoming.get("messages").and_then(Value::as_array) {
        for message in list {
            let role = message.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            let text = message_text(message);
            if role == "system" {
                if !text.is_empty() {
                    system_parts.push(text);
                }
                continue;
            }
            let role = match role {
                "assistant" => "assistant",
                _ => "user",
            };
            messages.push(json!({ "role": role, "content": text }));
        }
    }
    let max_tokens = incoming
        .get("max_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(4096);
    let mut body = json!({
        "model": model,
        "max_tokens": max_tokens,
        "messages": messages,
    });
    if !system_parts.is_empty() {
        body["system"] = json!(system_parts.join("\n\n"));
    }
    body
}

/// OpenAI messages → Gemini `contents` / `systemInstruction`。
fn gemini_body(incoming: &Value, model: &str, _stream: bool) -> Value {
    let mut system_parts: Vec<String> = Vec::new();
    let mut contents: Vec<Value> = Vec::new();
    if let Some(list) = incoming.get("messages").and_then(Value::as_array) {
        for message in list {
            let role = message.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            let text = message_text(message);
            if role == "system" {
                if !text.is_empty() {
                    system_parts.push(text);
                }
                continue;
            }
            let role = match role {
                "assistant" => "model",
                _ => "user",
            };
            contents.push(json!({ "role": role, "parts": [{ "text": text }] }));
        }
    }
    let mut body = json!({ "model": model, "contents": contents });
    if !system_parts.is_empty() {
        body["systemInstruction"] = json!({ "parts": [{ "text": system_parts.join("\n\n") }] });
    }
    body
}

fn usage_from(
    prompt: Option<u64>,
    completion: Option<u64>,
    cached: Option<u64>,
) -> Option<RelayUsage> {
    let prompt = prompt.unwrap_or(0);
    let completion = completion.unwrap_or(0);
    if prompt == 0 && completion == 0 {
        return None;
    }
    Some(RelayUsage {
        prompt,
        completion,
        cached: cached.unwrap_or(0),
    })
}

/// 归一化非流式上游响应为 OpenAI 消息文本 + 用量。
pub fn normalize_non_stream(protocol: RelayProtocol, value: &Value) -> RelayCompletion {
    match protocol {
        RelayProtocol::OpenAi => {
            let content = value
                .get("choices")
                .and_then(|c| c.as_array())
                .and_then(|arr| arr.first())
                .and_then(|c| c.get("message"))
                .and_then(|m| m.get("content"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let usage = value.get("usage");
            let usage = usage_from(
                usage.and_then(|u| u.get("prompt_tokens").or_else(|| u.get("input_tokens")).and_then(|v| v.as_u64())),
                usage.and_then(|u| u.get("completion_tokens").or_else(|| u.get("output_tokens")).and_then(|v| v.as_u64())),
                usage.and_then(|u| {
                    u.get("prompt_tokens_details")
                        .and_then(|d| d.get("cached_tokens"))
                        .or_else(|| u.get("input_tokens_details").and_then(|d| d.get("cached_tokens")))
                        .and_then(|v| v.as_u64())
                }),
            );
            RelayCompletion { content, usage }
        }
        RelayProtocol::Anthropic => {
            let content = value
                .get("content")
                .and_then(|c| c.as_array())
                .map(|blocks| {
                    blocks
                        .iter()
                        .filter_map(|b| b.get("text").and_then(|v| v.as_str()))
                        .collect::<Vec<_>>()
                        .join("")
                })
                .unwrap_or_default();
            let usage = value.get("usage");
            let usage = usage_from(
                usage.and_then(|u| u.get("input_tokens").and_then(|v| v.as_u64())),
                usage.and_then(|u| u.get("output_tokens").and_then(|v| v.as_u64())),
                usage.and_then(|u| u.get("cache_read_input_tokens").and_then(|v| v.as_u64())),
            );
            RelayCompletion { content, usage }
        }
        RelayProtocol::Gemini => {
            let content = value
                .get("candidates")
                .and_then(|c| c.as_array())
                .and_then(|arr| arr.first())
                .and_then(|c| c.get("content"))
                .and_then(|c| c.get("parts"))
                .and_then(|p| p.as_array())
                .map(|parts| {
                    parts
                        .iter()
                        .filter_map(|p| p.get("text").and_then(|v| v.as_str()))
                        .collect::<Vec<_>>()
                        .join("")
                })
                .unwrap_or_default();
            let usage = value.get("usageMetadata");
            let usage = usage_from(
                usage.and_then(|u| u.get("promptTokenCount").and_then(|v| v.as_u64())),
                usage.and_then(|u| u.get("candidatesTokenCount").and_then(|v| v.as_u64())),
                usage.and_then(|u| u.get("cachedContentTokenCount").and_then(|v| v.as_u64())),
            );
            RelayCompletion { content, usage }
        }
        RelayProtocol::Mixed => RelayCompletion::default(),
    }
}

/// OpenAI SSE 事件（`data: {...}`）里的增量文本。
pub fn openai_delta_text(data: &Value) -> Option<String> {
    data.get("choices")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("delta"))
        .and_then(|d| d.get("content"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

/// Anthropic SSE 事件增量文本：`content_block_delta` → `delta.text`。
/// `event_type` 为上游 SSE 的 `event:` 字段；返回 None 表示该事件无可转发文本。
pub fn anthropic_delta_text(event_type: &str, data: &Value) -> Option<String> {
    if event_type != "content_block_delta" {
        return None;
    }
    data.get("delta")
        .and_then(|d| d.get("text"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

/// Gemini SSE chunk 增量文本：`candidates[0].content.parts[].text`。
pub fn gemini_delta_text(data: &Value) -> Option<String> {
    data.get("candidates")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.as_array())
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(|v| v.as_str()))
                .collect::<Vec<_>>()
                .join("")
        })
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn adapter(protocol: &str, base: &str) -> UpstreamAdapter {
        UpstreamAdapter {
            protocol: protocol.to_string(),
            base_url: Some(base.to_string()),
            auth_header: "Authorization".to_string(),
            auth_scheme: Some("Bearer".to_string()),
            models: Vec::new(),
        }
    }

    #[test]
    fn openai_passthrough_keeps_body_and_url() {
        let req = plan_request(
            &adapter("openai", "https://api.example.com/v1"),
            "m1",
            &json!({ "model": "old", "messages": [{ "role": "user", "content": "hi" }] }),
            false,
        )
        .expect("plan");
        assert_eq!(req.url, "https://api.example.com/v1/chat/completions");
        assert_eq!(req.body["model"], json!("m1"));
        assert_eq!(req.body["messages"][0]["content"], json!("hi"));
    }

    #[test]
    fn anthropic_body_extracts_system_and_messages() {
        let req = plan_request(
            &adapter("anthropic", "https://api.z.ai/api/anthropic"),
            "glm-4.6",
            &json!({
                "messages": [
                    { "role": "system", "content": "be brief" },
                    { "role": "user", "content": "hello" }
                ]
            }),
            false,
        )
        .expect("plan");
        assert_eq!(req.url, "https://api.z.ai/api/anthropic/v1/messages");
        assert_eq!(req.body["system"], json!("be brief"));
        assert_eq!(req.body["messages"][0]["role"], json!("user"));
        assert_eq!(req.body["messages"][0]["content"], json!("hello"));
        assert_eq!(req.body["max_tokens"], json!(4096));
    }

    #[test]
    fn gemini_body_builds_contents_and_system_instruction() {
        let req = plan_request(
            &adapter("gemini", "https://generativelanguage.googleapis.com/v1beta"),
            "gemini-2.5-pro",
            &json!({
                "messages": [
                    { "role": "system", "content": "answer in code" },
                    { "role": "user", "content": "write a fn" }
                ]
            }),
            true,
        )
        .expect("plan");
        assert_eq!(
            req.url,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:streamGenerateContent"
        );
        assert_eq!(req.body["contents"][0]["role"], json!("user"));
        assert_eq!(req.body["systemInstruction"]["parts"][0]["text"], json!("answer in code"));
    }

    #[test]
    fn mixed_protocol_is_rejected() {
        let err = plan_request(
            &adapter("mixed", "https://api.example.com"),
            "m1",
            &json!({ "messages": [] }),
            false,
        )
        .expect_err("mixed 应报错");
        assert!(err.contains("无法判定"));
    }

    #[test]
    fn normalize_openai_non_stream_reads_content_and_usage() {
        let value = json!({
            "choices": [{ "message": { "role": "assistant", "content": "hi" } }],
            "usage": { "prompt_tokens": 100, "completion_tokens": 50, "prompt_tokens_details": { "cached_tokens": 20 } }
        });
        let out = normalize_non_stream(RelayProtocol::OpenAi, &value);
        assert_eq!(out.content, "hi");
        let usage = out.usage.expect("usage");
        assert_eq!(usage.prompt, 100);
        assert_eq!(usage.completion, 50);
        assert_eq!(usage.cached, 20);
    }

    #[test]
    fn normalize_anthropic_non_stream_converts_blocks() {
        let value = json!({
            "content": [{ "type": "text", "text": "part1" }, { "type": "text", "text": "part2" }],
            "usage": { "input_tokens": 12, "output_tokens": 8, "cache_read_input_tokens": 3 }
        });
        let out = normalize_non_stream(RelayProtocol::Anthropic, &value);
        assert_eq!(out.content, "part1part2");
        let usage = out.usage.expect("usage");
        assert_eq!(usage.prompt, 12);
        assert_eq!(usage.completion, 8);
        assert_eq!(usage.cached, 3);
    }

    #[test]
    fn normalize_gemini_non_stream_converts_parts() {
        let value = json!({
            "candidates": [{ "content": { "parts": [{ "text": "a" }, { "text": "b" }] } }],
            "usageMetadata": { "promptTokenCount": 7, "candidatesTokenCount": 4, "cachedContentTokenCount": 1 }
        });
        let out = normalize_non_stream(RelayProtocol::Gemini, &value);
        assert_eq!(out.content, "ab");
        let usage = out.usage.expect("usage");
        assert_eq!(usage.prompt, 7);
        assert_eq!(usage.completion, 4);
        assert_eq!(usage.cached, 1);
    }

    #[test]
    fn sse_deltas_extract_by_protocol() {
        let openai = json!({ "choices": [{ "delta": { "content": "o" } }] });
        assert_eq!(openai_delta_text(&openai).as_deref(), Some("o"));

        let anthropic = json!({ "delta": { "text": "a" } });
        assert_eq!(anthropic_delta_text("content_block_delta", &anthropic).as_deref(), Some("a"));
        assert!(anthropic_delta_text("message_stop", &anthropic).is_none());

        let gemini = json!({ "candidates": [{ "content": { "parts": [{ "text": "g" }] } }] });
        assert_eq!(gemini_delta_text(&gemini).as_deref(), Some("g"));
    }

    #[test]
    fn classify_error_maps_auth_rate_limit_model_not_found() {
        assert_eq!(classify_error(401), (401, "auth"));
        assert_eq!(classify_error(403), (401, "auth"));
        assert_eq!(classify_error(429), (429, "rate_limit"));
        assert_eq!(classify_error(404), (404, "model_not_found"));
        assert_eq!(classify_error(500), (502, "upstream_error"));
    }

    #[test]
    fn missing_base_and_empty_model_are_errors() {
        let no_base = UpstreamAdapter {
            protocol: "openai".into(),
            base_url: None,
            auth_header: "Authorization".into(),
            auth_scheme: Some("Bearer".into()),
            models: Vec::new(),
        };
        assert!(plan_request(&no_base, "m1", &json!({}), false).is_err());
        assert!(plan_request(&adapter("openai", "https://x"), "", &json!({}), false).is_err());
    }

    #[test]
    fn non_api_reply_flags_html_empty_and_non_json_2xx() {
        // text/html 登录页 / 挑战页 ⇒ 非 API。
        assert!(non_api_reply_reason(
            200,
            Some("text/html; charset=utf-8"),
            b"<html><body>sign in</body></html>",
        )
        .is_some());
        // 空体 ⇒ 非 API。
        assert!(non_api_reply_reason(200, Some("application/json"), b"   ").is_some());
        // JSON 类型但首字节是 HTML 标签 ⇒ 非 API。
        assert!(non_api_reply_reason(200, Some("application/json"), b"<!doctype html>").is_some());
        // 204 / 非 2xx 不在本分类器范围（host 层按状态码处理）。
        assert!(non_api_reply_reason(204, Some("application/json"), b"{}").is_none());
        assert!(non_api_reply_reason(401, Some("text/html"), b"<html>").is_none());
    }

    #[test]
    fn non_api_reply_accepts_real_json_and_sse() {
        assert!(non_api_reply_reason(200, Some("application/json"), b"{\"id\":\"m1\"}").is_none());
        assert!(non_api_reply_reason(200, Some("application/json"), b"[{\"id\":\"m1\"}]").is_none());
        // SSE 起手（data: / event: / 注释冒号）即便类型写 json 也放行。
        assert!(non_api_reply_reason(200, Some("application/json"), b"data: {}\n\n").is_none());
        assert!(non_api_reply_reason(200, None, b"{\n  \"id\": \"m1\"}").is_none());
    }
}
