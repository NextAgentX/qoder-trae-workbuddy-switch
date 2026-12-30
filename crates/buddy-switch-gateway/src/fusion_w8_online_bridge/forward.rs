//! 四协议在线 HTTP 转换转发桥。
//!
//! 流程：鉴权 / CSRF → 解析 `from` / `to` 协议与标准请求体 → `convert_request` 转码 →
//! SSRF 校验后的上游直连（不跟随重定向、不回传调用方凭据）→ 上游响应回包按
//! `convert_response` 译回 `from` 协议。上游不可达 / 超时 → 502；转码失败 → 400。

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::header;
use axum::response::Response;
use axum::extract::Request;
use serde_json::{json, Value};

use buddy_switch_core::modules::fusion_proto_translate::{
    convert_request, convert_response, TranslateError, WireFormat,
};

use super::guard::{
    authenticate, bad_gateway, bad_request, csrf_refusal, read_bounded_body,
    success, unavailable, validate_target_url, UPSTREAM_TIMEOUT_SECS,
};
use super::BridgeState;

/// 在线转发请求体：
/// ```json
/// {
///   "from": "openai_chat",
///   "to": "anthropic_messages",
///   "upstream_url": "http://127.0.0.1:port/v1/messages",
///   "payload": { "...": "标准协议请求体" },
///   "stream": false
/// }
/// ```
pub(crate) async fn handle(State(st): State<Arc<BridgeState>>, req: Request) -> Response {
    let method = req.method().clone();
    let headers = req.headers().clone();
    let peer = super::guard::effective_peer(&req);

    if let Some(rejection) = csrf_refusal(&method, &headers) {
        return rejection;
    }
    let record = match authenticate(&st.gateway, peer, &headers) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    let body = match read_bounded_body(req, st.max_body_bytes).await {
        Ok(b) => b,
        Err(resp) => return resp,
    };
    let payload: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return bad_request("invalid_json", &format!("请求体必须是合法 JSON：{e}"));
        }
    };

    let from = match parse_protocol(&payload, "from") {
        Ok(w) => w,
        Err(resp) => return resp,
    };
    let to = match parse_protocol(&payload, "to") {
        Ok(w) => w,
        Err(resp) => return resp,
    };
    let Some(payload_body) = payload.get("payload") else {
        return bad_request("missing_payload", "缺少 `payload` 标准协议请求体");
    };
    if !payload_body.is_object() {
        return bad_request("invalid_payload", "`payload` 必须是 JSON 对象");
    }

    let upstream_url = match payload.get("upstream_url").and_then(|v| v.as_str()) {
        Some(u) if !u.trim().is_empty() => u.trim().to_string(),
        _ => {
            return unavailable(
                "no_upstream_configured",
                "未配置在线转发上游：请在请求体提供 `upstream_url`（生产接线后由选号层注入）",
            );
        }
    };
    if let Err(resp) = validate_target_url(&upstream_url) {
        return resp;
    }

    // 请求体转码：from → to。
    let encoded_request = match convert_request(from, to, payload_body) {
        Ok(v) => v,
        Err(e) => return translate_failure(e),
    };

    let client = match reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(UPSTREAM_TIMEOUT_SECS))
        .no_proxy()
        .build()
    {
        Ok(c) => c,
        Err(e) => return bad_gateway("client_init_failed", &format!("HTTP 客户端初始化失败：{e}")),
    };

    let upstream_resp = match client
        .request(reqwest::Method::POST, &upstream_url)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json")
        .body(encoded_request.to_string())
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            let reason = if e.is_timeout() { "上游响应超时" } else { "上游不可达" };
            return bad_gateway("upstream_unreachable", &format!("{reason}：{e}"));
        }
    };

    let status = upstream_resp.status();
    let resp_bytes = match upstream_resp.bytes().await {
        Ok(b) => b,
        Err(e) => return bad_gateway("upstream_body", &format!("上游响应体读取失败：{e}")),
    };

    // 非 2xx：原样回传上游状态与错误体，不做二次转码（保留上游 4xx/5xx 语义）。
    if !status.is_success() {
        let raw: Value = serde_json::from_slice(&resp_bytes).unwrap_or(Value::String(
            String::from_utf8_lossy(&resp_bytes).into_owned(),
        ));
        return success(json!({
            "ok": true,
            "wire": to.as_str(),
            "upstream_status": status.as_u16(),
            "response": raw,
            "key": record.name,
        }));
    }

    let upstream_body: Value = match serde_json::from_slice(&resp_bytes) {
        Ok(v) => v,
        Err(e) => {
            return bad_gateway("upstream_body", &format!("上游响应不是合法 JSON：{e}"));
        }
    };

    // 响应回包转码：to → from。
    let translated = match convert_response(to, from, &upstream_body) {
        Ok(v) => v,
        Err(e) => return translate_failure(e),
    };

    success(json!({
        "ok": true,
        "wire": from.as_str(),
        "upstream_status": status.as_u16(),
        "response": translated,
    }))
}

fn parse_protocol(payload: &Value, field: &str) -> Result<WireFormat, Response> {
    let Some(s) = payload.get(field).and_then(|v| v.as_str()) else {
        return Err(bad_request(
            "invalid_protocol",
            &format!("`{field}` 必须是协议标识字符串"),
        ));
    };
    WireFormat::parse(s.trim()).ok_or_else(|| {
        bad_request(
            "unknown_protocol",
            &format!(
                "未知协议 `{s}`；支持：openai_chat, openai_responses, anthropic_messages, gemini_generate"
            ),
        )
    })
}

fn translate_failure(e: TranslateError) -> Response {
    bad_request("translate_error", &format!("协议转码失败：{e}"))
}
