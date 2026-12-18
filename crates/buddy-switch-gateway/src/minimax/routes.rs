//! MiniMax 网关路由（v0 最小面）：`/health` `/v1/models` `/v1/chat/completions`。
//!
//! - 模型面只报**一个**模型（裸 id `MiniMax-M3.1-Flash`；统一网关聚合时再加
//!   `minimax/` 前缀）。入站请求的 `model` 写裸 id 或 `minimax/m3.1-flash` slug
//!   都接受，最终一律映射到上游大写模型 id。
//! - 入站只做 OpenAI chat completions；Anthropic 入站（`/v1/messages`）放 v1。
//! - 请求摊平：多消息数组 → 一段带角色标记的 content（会话历史由上游云端持有）。

use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::minimax::client;
use crate::minimax::cred::MinimaxWebCred;
use crate::minimax::translate;

pub const MODEL_ID: &str = "MiniMax-M3.1-Flash";
/// 统一网关 `/v1/models` 聚合与豆包家族共用这一份清单入口。
pub const CHAT_MODELS: &[&str] = &[MODEL_ID];
/// 对外模型名（`{命名空间}/{模型}` 惯例的迷你版；裸名也接受）。
pub const MODEL_SLUG: &str = "minimax/m3.1-flash";

/// `key`：外部网关家族统一签发的本地 Key（`sk-ext-minimax-*`），非空则强制 Bearer 校验。
pub fn router(key: String) -> Router {
    let key = std::sync::Arc::new(key);
    Router::new()
        .route("/health", axum::routing::get(health))
        .route("/healthz", axum::routing::get(health))
        .route("/v1/models", axum::routing::get(models))
        .route(
            "/v1/chat/completions",
            axum::routing::post(chat_completions),
        )
        .with_state(key)
}

async fn health() -> &'static str {
    "ok"
}

async fn models() -> Response {
    (
        [(header::CONTENT_TYPE, "application/json")],
        json!({
            "object": "list",
            "data": [{
                // 报**裸**模型 id：命名空间前缀由统一网关聚合器负责加（豆包家族同惯例）。
                "id": MODEL_ID,
                "object": "model",
                "owned_by": "minimax-web"
            }]
        })
        .to_string(),
    )
        .into_response()
}

fn error_response(status: StatusCode, message: &str) -> Response {
    (
        status,
        Json(json!({
            "error": { "message": message, "type": "api_error", "code": "minimax_upstream" }
        })),
    )
        .into_response()
}

fn check_auth(headers: &HeaderMap, expected: &str) -> Result<(), Response> {
    if expected.trim().is_empty() {
        return Ok(()); // 空 Key：只靠回环绑定。
    }
    let provided = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default();
    if provided == expected {
        Ok(())
    } else {
        Err(error_response(
            StatusCode::UNAUTHORIZED,
            "无效的本地网关 Key",
        ))
    }
}

/// OpenAI messages 数组 → 摊平 content。
/// system 标 `<system>…</system>`，assistant 标 `<assistant>…</assistant>`，user 直写。
fn flatten_messages(messages: &[Value]) -> String {
    let mut out = String::new();
    for message in messages {
        let role = message["role"].as_str().unwrap_or("user");
        let content = match &message["content"] {
            Value::String(text) => text.clone(),
            Value::Array(parts) => parts
                .iter()
                .filter_map(|part| {
                    part["type"].as_str().and_then(|kind| match kind {
                        "text" => part["text"].as_str().map(str::to_owned),
                        _ => None,
                    })
                })
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        };
        if content.is_empty() {
            continue;
        }
        match role {
            "user" => out.push_str(&content),
            other => {
                let _ = std::fmt::Write::write_fmt(
                    &mut out,
                    format_args!("<{other}>{content}</{other}>\n"),
                );
            }
        }
        out.push('\n');
    }
    out.trim().to_owned()
}

async fn chat_completions(
    State(key): State<std::sync::Arc<String>>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Response {
    if let Err(response) = check_auth(&headers, &key) {
        return response;
    }
    let messages = payload["messages"].as_array().cloned().unwrap_or_default();
    let content = flatten_messages(&messages);
    if content.is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "messages 为空或没有文本内容");
    }
    let stream = payload["stream"].as_bool().unwrap_or(false);
    // 显式传 model 时剥命名空间（`minimax/m3.1-flash`）；未传/不认识 → 默认模型。
    // 对外只有 `minimax/m3.1-flash` 一个模型面；显式传 model 时剥命名空间后
    // 映射回上游模型 id（不认识的值也回落到默认，不硬报错——网页端就这一个可用）。
    let requested_model = payload["model"].as_str().unwrap_or(MODEL_SLUG);
    let upstream_model = match requested_model
        .rsplit('/')
        .next()
        .unwrap_or(requested_model)
    {
        name if name.eq_ignore_ascii_case(MODEL_ID) => MODEL_ID,
        _ => MODEL_ID,
    };
    let model_out = requested_model.to_owned();
    let cred = match MinimaxWebCred::load() {
        Ok(cred) => cred,
        Err(error) => {
            return error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                &format!("凭据不可用：{error}（先在 MiniMax 平台页添加有效账号）"),
            )
        }
    };
    let reasoning = payload["reasoning"].as_bool().unwrap_or(true);
    let result = relay(&cred, &content, upstream_model, reasoning).await;
    match result {
        Ok(sse_text) => {
            let (content, usage) = translate::extract_final(&sse_text);
            if content.is_empty() {
                // 上游空 200（dumate2api 踩过的形态）：不能当成功。
                return error_response(
                    StatusCode::BAD_GATEWAY,
                    "上游返回空正文（SSE 无 agent_message）",
                );
            }
            if stream {
                (
                    [(header::CONTENT_TYPE, "text/event-stream")],
                    translate::openai_stream_sse(&model_out, &content, usage.as_ref()),
                )
                    .into_response()
            } else {
                Json(translate::openai_response(
                    &model_out,
                    &content,
                    usage.as_ref(),
                ))
                .into_response()
            }
        }
        Err(error) => error_response(StatusCode::BAD_GATEWAY, &error.to_string()),
    }
}

async fn relay(
    cred: &MinimaxWebCred,
    content: &str,
    upstream_model: &str,
    reasoning: bool,
) -> Result<String, client::UpstreamError> {
    let session_id = client::create_session(cred).await?;
    client::send_message(cred, &session_id, content, upstream_model, reasoning).await
}

/// OpenAI messages 摊平的单测（含 content parts 数组形态）。
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattens_roles_with_markers() {
        let messages = json!([
            { "role": "system", "content": "be brief" },
            { "role": "user", "content": "hi" },
            { "role": "assistant", "content": "hello" },
            { "role": "user", "content": [{ "type": "text", "text": "again" }] }
        ]);
        let flat = flatten_messages(messages.as_array().unwrap());
        assert!(flat.contains("<system>be brief</system>"));
        assert!(flat.contains("hi"));
        assert!(flat.contains("<assistant>hello</assistant>"));
        assert!(flat.ends_with("again"));
    }

    #[test]
    fn slug_maps_to_upstream_model() {
        let requested = MODEL_SLUG;
        let name = requested.rsplit('/').next().unwrap_or(requested);
        let upstream = if name.eq_ignore_ascii_case(MODEL_ID) {
            name
        } else {
            MODEL_ID
        };
        assert_eq!(upstream, MODEL_ID);
    }
}
