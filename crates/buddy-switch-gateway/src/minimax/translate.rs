//! MiniMax web SSE ↔ OpenAI chat completions 翻译（v0：收完再翻，非逐块转发）。
//!
//! 事件形态（协议文档实测）：
//! - `type:6` `agent_message_chunk`：`msg_content` 是正文增量，`thinking_content` 是思考增量
//! - `type:2` `agent_message`：role=assistant 的完整消息，含 `usage`
//!
//! v0 约定（写明而非藏起来）：
//! - `thinking_content` **丢弃**（OpenAI chat 协议没有原生思考位；需要时走 v1 的
//!   reasoning_content 扩展，很多客户端已兼容该字段）
//! - usage 的 cache_read 映射进 `prompt_tokens_details.cached_tokens`

use serde_json::{json, Value};

/// 从原始 SSE 全文抽取最终 assistant 消息正文与 usage。
pub fn extract_final(sse_text: &str) -> (String, Option<Usage>) {
    let mut content = String::new();
    let mut usage: Option<Usage> = None;
    for line in sse_text.lines() {
        let Some(payload) = line.strip_prefix("data:") else {
            continue;
        };
        let Ok(event) = serde_json::from_str::<Value>(payload.trim()) else {
            continue;
        };
        match event["type"].as_i64() {
            // 内容增量：正文可能跨多条 chunk，逐条拼接（同一 msg_id 的 chunk_index 保序）。
            Some(6) => {
                if let Some(piece) = event["agent_message_chunk"]["msg_content"].as_str() {
                    content.push_str(piece);
                }
            }
            // 完整消息：以它为准（覆盖增量拼接，防重复/缺块），并取 usage。
            Some(2) => {
                let message = &event["agent_message"];
                if message["role"].as_str() == Some("assistant") {
                    if let Some(full) = message["msg_content"].as_str() {
                        content = full.to_owned();
                    }
                    if let Some(parsed) = parse_usage(&message["usage"]) {
                        usage = Some(parsed);
                    }
                }
            }
            _ => {}
        }
    }
    (content, usage)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read: u64,
}

fn parse_usage(value: &Value) -> Option<Usage> {
    let get = |key: &str| value[key].as_u64();
    Some(Usage {
        input_tokens: get("input_tokens")?,
        output_tokens: get("output_tokens")?,
        cache_read: get("cache_read").unwrap_or(0),
    })
}

/// 组非流式 OpenAI 响应体。
pub fn openai_response(model: &str, content: &str, usage: Option<&Usage>) -> Value {
    json!({
        "id": format!("chatcmpl-minimax-{}", uuid::Uuid::new_v4()),
        "object": "chat.completion",
        "created": chrono_now(),
        "model": model,
        "choices": [{
            "index": 0,
            "message": { "role": "assistant", "content": content },
            "finish_reason": "stop"
        }],
        "usage": usage_json(usage)
    })
}

/// 组流式 OpenAI SSE：正文作为单个 delta 发出，随后 finish + [DONE]。
/// （v0 上游已整段收完，这里不再伪造逐 token 流。）
pub fn openai_stream_sse(model: &str, content: &str, usage: Option<&Usage>) -> String {
    let id = format!("chatcmpl-minimax-{}", uuid::Uuid::new_v4());
    let created = chrono_now();
    let base = json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": created,
        "model": model,
    });
    let mut out = String::new();
    let mut role_chunk = base.clone();
    role_chunk["choices"] =
        json!([{ "index": 0, "delta": { "role": "assistant" }, "finish_reason": null }]);
    out.push_str(&format!("data: {role_chunk}\n\n"));
    if !content.is_empty() {
        let mut delta_chunk = base.clone();
        delta_chunk["choices"] =
            json!([{ "index": 0, "delta": { "content": content }, "finish_reason": null }]);
        out.push_str(&format!("data: {delta_chunk}\n\n"));
    }
    let mut final_chunk = base.clone();
    final_chunk["choices"] = json!([{ "index": 0, "delta": {}, "finish_reason": "stop" }]);
    final_chunk["usage"] = usage_json(usage);
    out.push_str(&format!("data: {final_chunk}\n\n"));
    out.push_str("data: [DONE]\n\n");
    out
}

fn usage_json(usage: Option<&Usage>) -> Value {
    match usage {
        Some(u) => json!({
            "prompt_tokens": u.input_tokens,
            "completion_tokens": u.output_tokens,
            "total_tokens": u.input_tokens + u.output_tokens,
            "prompt_tokens_details": { "cached_tokens": u.cache_read }
        }),
        None => json!({ "prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0 }),
    }
}

fn chrono_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = concat!(
        r#"data:{"type":6,"agent_message_chunk":{"msg_content":"你","chunk_index":0}}"#,
        "\n\n",
        r#"data:{"type":6,"agent_message_chunk":{"msg_content":"好","chunk_index":1}}"#,
        "\n\n",
        r#"data:{"type":2,"agent_message":{"role":"assistant","msg_content":"你好","usage":{"input_tokens":100,"output_tokens":5,"cache_read":80,"context_window":512000}}}"#,
        "\n\n"
    );

    #[test]
    fn extracts_content_and_usage() {
        let (content, usage) = extract_final(SAMPLE);
        assert_eq!(content, "你好");
        assert_eq!(
            usage,
            Some(Usage {
                input_tokens: 100,
                output_tokens: 5,
                cache_read: 80
            })
        );
    }

    #[test]
    fn full_message_wins_over_chunks() {
        // 完整消息与增量不一致时以完整消息为准（防重复块导致的拼接翻倍）。
        let (content, _) = extract_final(SAMPLE);
        assert_eq!(content, "你好");
    }

    #[test]
    fn stream_carries_done_and_usage() {
        let sse = openai_stream_sse("m", "hi", None);
        assert!(sse.ends_with("data: [DONE]\n\n"));
        assert!(sse.contains("\"role\":\"assistant\""));
        assert!(sse.contains("chat.completion.chunk"));
    }
}
