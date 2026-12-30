//! Wave 7 P6：四协议 N×M 转换内核的 HTTP 接入端面。
//!
//! 把 `buddy_switch_core::modules::fusion_proto_translate` 的纯函数 / 纯内存流状态机
//! （OpenAI Chat Completions / OpenAI Responses / Anthropic Messages / Google Gemini
//! GenerateContent 四协议 12 向请求、12 向非流式响应、SSE 流事件互转）暴露为真实 axum 路由。
//!
//! ## 路由清单
//!
//! - `POST /v1/magpie/translate/request` —— 非流式请求体转换；
//! - `POST /v1/magpie/translate/response` —— 非流式响应体转换；
//! - `POST /v1/magpie/translate/stream` —— SSE 流事件列表（或 `sseText` 文本）转换；
//! - `GET  /v1/magpie/translate/protocols` —— 只读协议列表与转换矩阵自省。
//!
//! ## 挂载位置与自带护栏
//!
//! 本端面被主链 `crate::router(state)` 合并在 `browser_guard` / `body_limit_envelope` /
//! `http_privacy_guard` **之外**（与 Key 门户、账本端面同级），因此不依赖主链中间件：
//! - 自带同源 CSRF 守卫（非 GET：`Sec-Fetch-Site: cross-site`、`Origin: null`、Origin/Host
//!   跨站 authority 不一致一律 403；回环对 localhost / 127.0.0.1 / [::1] 视为同源）；
//! - 自带 Bearer Key 鉴权（网关 Key 台账校验 + 子 Key 前缀兜底；回环对端免 Key，非回环
//!   未携带有效 Key 返回 401）；
//! - 自带有界读体（默认 16 MiB；超限返回 JSON 413，不依赖 axum 默认裸 2 MiB 拒绝）；
//! - 错误消息截断并脱敏，不回显请求中的 `sk-...` 密钥串。
//!
//! 本模块**不参与生产转发链路**：既有 `sources/responses_bridge.rs` /
//! `sources/stream_convert.rs` 继续服务在线中继；本端面只是把四协议内核暴露为可独立调用的
//! 转换入口（后续接管候选），不替换、不改写主链转换规则。

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, Router};
use axum::extract::Request;
use serde_json::{json, Value};

use buddy_switch_core::modules::fusion_proto_translate::{
    convert_request, convert_response, StreamOutEvent, StreamTranslator, TranslateError,
    WireFormat,
};

use crate::state::GatewayState;

/// 默认请求体上限：16 MiB。
const DEFAULT_MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
/// 错误消息回显长度上限（字节），超出截断。
const ERROR_MESSAGE_LIMIT: usize = 256;
/// 标准化协议标识列表（与 [`WireFormat::as_str`] 一一对应）。
const PROTOCOL_IDS: [&str; 4] = [
    "openai_chat",
    "openai_responses",
    "anthropic_messages",
    "gemini_generate",
];

/// 四协议变体表（供矩阵自省与遍历，避免在模块内重复 `match`）。
const ALL_FORMATS: [WireFormat; 4] = [
    WireFormat::OpenAiChat,
    WireFormat::OpenAiResponses,
    WireFormat::AnthropicMessages,
    WireFormat::GeminiGenerate,
];

#[derive(Clone)]
struct ProtoState {
    gateway: GatewayState,
    /// 请求体字节上限（构造期固化）。
    max_body_bytes: usize,
}

/// 生产挂载入口：返回已完成状态绑定的 `axum::Router`（`Router<()>`）。
///
/// 公开签名必须与主链 `lib.rs` 的合并调用保持一致：
/// `pub fn proto_router(state: crate::state::GatewayState) -> axum::Router`。
pub fn proto_router(state: GatewayState) -> axum::Router {
    proto_router_with_limit(state, DEFAULT_MAX_BODY_BYTES)
}

/// 测试 / 自定义入口：显式注入读体上限（字节）。默认入口走 [`DEFAULT_MAX_BODY_BYTES`]。
pub(crate) fn proto_router_with_limit(state: GatewayState, max_body_bytes: usize) -> Router {
    let st = Arc::new(ProtoState {
        gateway: state,
        max_body_bytes,
    });
    Router::new()
        .route(
            "/v1/magpie/translate/request",
            post(translate_request),
        )
        .route(
            "/v1/magpie/translate/response",
            post(translate_response),
        )
        .route("/v1/magpie/translate/stream", post(translate_stream))
        .route(
            "/v1/magpie/translate/protocols",
            get(protocols_handler),
        )
        .with_state(st)
}

// ---------------------------------------------------------------------------
// 响应信封
// ---------------------------------------------------------------------------

/// 成功 JSON：`{ "ok": true, ... }`。
fn success(payload: Value) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        payload.to_string(),
    )
        .into_response()
}

/// 失败 JSON：`{ "ok": false, "error": { "code": ..., "message": ... } }`。
fn err_response(status: StatusCode, code: &str, message: &str) -> Response {
    let body = json!({
        "ok": false,
        "error": {
            "code": code,
            "message": sanitize(message),
        },
    });
    (
        status,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        body.to_string(),
    )
        .into_response()
}

fn bad_request(code: &str, message: &str) -> Response {
    err_response(StatusCode::BAD_REQUEST, code, message)
}

fn json_413() -> Response {
    err_response(
        StatusCode::PAYLOAD_TOO_LARGE,
        "payload_too_large",
        "请求体超过网关转换端面的字节上限",
    )
}

/// 错误消息脱敏：截断到 [`ERROR_MESSAGE_LIMIT`]，并把 `sk-...` 形式的密钥串替换为占位符。
fn sanitize(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(idx) = rest.find("sk-") {
        out.push_str(&rest[..idx]);
        let tail = &rest[idx..];
        // 密钥字符集：字母数字、点、下划线、连字符。
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-'))
            .unwrap_or(tail.len());
        out.push_str("[redacted]");
        rest = &tail[end..];
    }
    out.push_str(rest);
    if out.chars().count() > ERROR_MESSAGE_LIMIT {
        out = out.chars().take(ERROR_MESSAGE_LIMIT).collect();
    }
    out
}

// ---------------------------------------------------------------------------
// 安全护栏：CSRF / 鉴权 / 对端解析
// ---------------------------------------------------------------------------

fn effective_peer(req: &Request) -> Option<SocketAddr> {
    req.extensions()
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0)
        .or_else(crate::socket_stats::current_peer_addr)
}

/// 同源 CSRF 守卫：仅约束非 GET / HEAD / OPTIONS。
///
/// - `Sec-Fetch-Site: cross-site`（忽略大小写）→ 403；
/// - `Origin: null` → 403；
/// - `Origin` authority 与 `Host` 头不一致（回环对除外）→ 403；
/// - 不带 `Origin` / `Sec-Fetch-Site` 的纯服务端调用（curl / SDK）放行进入鉴权。
fn csrf_refusal(method: &Method, headers: &HeaderMap) -> Option<Response> {
    if matches!(method, &Method::GET | &Method::HEAD | &Method::OPTIONS) {
        return None;
    }

    let site = headers
        .get(HeaderName::from_static("sec-fetch-site"))
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase());
    if site.as_deref() == Some("cross-site") {
        return Some(err_response(
            StatusCode::FORBIDDEN,
            "cross_site",
            "跨站网页调用被拒绝（Sec-Fetch-Site: cross-site）",
        ));
    }

    let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim())
    else {
        return None;
    };

    if origin.eq_ignore_ascii_case("null") {
        return Some(err_response(
            StatusCode::FORBIDDEN,
            "origin_null",
            "Origin: null 被拒绝",
        ));
    }

    let Ok(uri) = origin.parse::<Uri>() else {
        return None;
    };
    let ohost = uri.authority().map(|a| a.as_str().to_ascii_lowercase());
    let hhost = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(|h| h.trim().to_ascii_lowercase());
    if let (Some(ohost), Some(hhost)) = (ohost, hhost) {
        if ohost != hhost && !loopback_pair(&ohost, &hhost) {
            return Some(err_response(
                StatusCode::FORBIDDEN,
                "cross_origin",
                "Origin 与 Host 不一致，跨站调用被拒绝",
            ));
        }
    }
    None
}

/// 回环对 authority 对：localhost / 127.0.0.1 / [::1] 互为同源回环。
fn loopback_pair(a: &str, b: &str) -> bool {
    let lb = |x: &str| {
        x.starts_with("localhost:")
            || x.starts_with("127.0.0.1:")
            || x.starts_with("[::1]:")
            || x == "localhost"
            || x == "127.0.0.1"
    };
    lb(a) && lb(b)
}

fn bearer_or_x_api_key(headers: &HeaderMap) -> Option<String> {
    if let Some(v) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        let t = v.trim();
        if t.len() > 7 && t[..7].eq_ignore_ascii_case("bearer ") {
            let token = t[7..].trim();
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
    }
    headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// 鉴权：回环对端免 Key；非回环必须携带有效网关 Key（或有效子 Key）。
///
/// `peer == None`（进程内 merge / oneshot 测试）时，按主仓既有本地测试语义对齐：
/// 配置绑定回环且未开 `allow_non_loopback` 视为本机，否则保守视为非本机。
fn authenticate(gateway: &GatewayState, peer: Option<SocketAddr>, headers: &HeaderMap) -> Option<Response> {
    let local = match peer {
        Some(p) => p.ip().is_loopback(),
        None => {
            let (bind_loop, allow_non_loop) = match gateway.config.try_read() {
                Ok(cfg) => (
                    cfg.bind_addr.eq_ignore_ascii_case("localhost")
                        || cfg
                            .bind_addr
                            .parse::<IpAddr>()
                            .map(|ip| ip.is_loopback())
                            .unwrap_or(false),
                    cfg.allow_non_loopback,
                ),
                Err(_) => (false, true),
            };
            bind_loop && !allow_non_loop
        }
    };

    let presented = bearer_or_x_api_key(headers);
    let valid = match &presented {
        Some(tok) => {
            if gateway.keys.verify(tok).is_some() {
                true
            } else if tok.starts_with(crate::fusion_child_key_auth::CHILD_KEY_SECRET_PREFIX) {
                crate::fusion_child_key_auth::try_authenticate_child(gateway, tok)
                    .ok()
                    .flatten()
                    .is_some()
            } else {
                false
            }
        }
        None => false,
    };

    if !local && !valid {
        return Some(err_response(
            StatusCode::UNAUTHORIZED,
            "authentication_error",
            "需要有效的网关 Bearer Key（Authorization: Bearer <key> 或 x-api-key: <key>）",
        ));
    }
    None
}

// ---------------------------------------------------------------------------
// 请求解析
// ---------------------------------------------------------------------------

/// 解析 `from` / `to` 协议标识；未知协议返回 400（错误消息列出全部支持标识）。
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
            &format!("未知协议 `{s}`；支持：{}", PROTOCOL_IDS.join(", ")),
        )
    })
}

/// 抽取 `body` 字段：JSON 对象原样取；JSON 字符串先 `from_str` 解析；其余形状 400。
fn extract_body(payload: &Value) -> Result<Value, Response> {
    let Some(b) = payload.get("body") else {
        return Err(bad_request("missing_body", "缺少 `body` 字段"));
    };
    match b {
        Value::String(s) => serde_json::from_str(s).map_err(|_| {
            bad_request("invalid_body_json", "`body` 为字符串时必须是合法 JSON")
        }),
        Value::Object(_) => Ok(b.clone()),
        Value::Array(_) | Value::Null | Value::Number(_) | Value::Bool(_) => Err(bad_request(
            "invalid_body",
            "`body` 必须是 JSON 对象（或可解析为 JSON 对象的字符串）",
        )),
    }
}

/// 非流式转换共享流程：解析协议 → 抽取 body → 调内核 → 200 / 400。
fn translate_body<F>(from_core: F, payload: Value) -> Response
where
    F: Fn(WireFormat, WireFormat, &Value) -> Result<Value, TranslateError>,
{
    let from = match parse_protocol(&payload, "from") {
        Ok(v) => v,
        Err(r) => return r,
    };
    let to = match parse_protocol(&payload, "to") {
        Ok(v) => v,
        Err(r) => return r,
    };
    let body = match extract_body(&payload) {
        Ok(v) => v,
        Err(r) => return r,
    };
    match from_core(from, to, &body) {
        Ok(out) => success(json!({
            "ok": true,
            "from": from.as_str(),
            "to": to.as_str(),
            "body": out,
        })),
        Err(e) => err_response(StatusCode::BAD_REQUEST, "translate_error", &e.message),
    }
}

async fn translate_request(State(st): State<Arc<ProtoState>>, req: Request) -> Response {
    let bytes = match prepare_post(&st, req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let payload: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => return bad_request("invalid_json", "请求体必须是合法 JSON"),
    };
    translate_body(convert_request, payload)
}

async fn translate_response(State(st): State<Arc<ProtoState>>, req: Request) -> Response {
    let bytes = match prepare_post(&st, req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let payload: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => return bad_request("invalid_json", "请求体必须是合法 JSON"),
    };
    translate_body(convert_response, payload)
}

// ---------------------------------------------------------------------------
// 流转换
// ---------------------------------------------------------------------------

/// POST 前置流程：CSRF 守卫 → 鉴权 → 有界读体。返回原始字节。
async fn prepare_post(st: &Arc<ProtoState>, req: Request) -> Result<Vec<u8>, Response> {
    let (parts, body) = req.into_parts();
    let peer = parts
        .extensions
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0)
        .or_else(crate::socket_stats::current_peer_addr);

    if let Some(r) = csrf_refusal(&parts.method, &parts.headers) {
        return Err(r);
    }
    if let Some(r) = authenticate(&st.gateway, peer, &parts.headers) {
        return Err(r);
    }

    let limit = st.max_body_bytes.saturating_add(1);
    let bytes = match axum::body::to_bytes(body, limit).await {
        Ok(b) => b,
        Err(_) => return Err(json_413()),
    };
    if bytes.len() > st.max_body_bytes {
        return Err(json_413());
    }
    Ok(bytes.to_vec())
}

/// 流事件列表输入项：`{ "event": "<可选事件名>", "data": "<JSON 字符串>" }`。
struct StreamEventInput {
    event: Option<String>,
    data: String,
}

async fn translate_stream(State(st): State<Arc<ProtoState>>, req: Request) -> Response {
    let bytes = match prepare_post(&st, req).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let payload: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => return bad_request("invalid_json", "请求体必须是合法 JSON"),
    };

    let from = match parse_protocol(&payload, "from") {
        Ok(v) => v,
        Err(r) => return r,
    };
    let to = match parse_protocol(&payload, "to") {
        Ok(v) => v,
        Err(r) => return r,
    };

    let events = match payload.get("events") {
        Some(Value::Array(arr)) => {
            let mut evs = Vec::with_capacity(arr.len());
            for e in arr {
                let event = e
                    .get("event")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                let Some(data) = e.get("data").and_then(|v| v.as_str()) else {
                    return bad_request("invalid_event", "流事件必须包含字符串字段 `data`");
                };
                evs.push(StreamEventInput {
                    event,
                    data: data.to_string(),
                });
            }
            evs
        }
        Some(_) => {
            return bad_request("invalid_events", "`events` 必须是事件对象数组");
        }
        None => {
            let Some(text) = payload.get("sseText").and_then(|v| v.as_str()) else {
                return bad_request(
                    "missing_events",
                    "需要 `events` 事件数组或 `sseText` SSE 文本",
                );
            };
            match parse_sse_text(text) {
                Ok(evs) => evs,
                Err(r) => return r,
            }
        }
    };

    let finish = payload.get("finish").and_then(|v| v.as_bool()).unwrap_or(true);

    let mut translator = StreamTranslator::new(from, to);
    let mut out: Vec<StreamOutEvent> = Vec::new();
    for ev in &events {
        match translator.push_event(ev.event.as_deref(), &ev.data) {
            Ok(mut produced) => out.append(&mut produced),
            Err(e) => return err_response(StatusCode::BAD_REQUEST, "stream_error", &e.message),
        }
    }
    if finish {
        match translator.finish() {
            Ok(mut produced) => out.append(&mut produced),
            Err(e) => return err_response(StatusCode::BAD_REQUEST, "stream_error", &e.message),
        }
    }

    let events_json: Vec<Value> = out
        .iter()
        .map(|e| json!({ "event": e.event, "data": e.data }))
        .collect();
    let sse_text = render_sse(&out);
    success(json!({
        "ok": true,
        "from": from.as_str(),
        "to": to.as_str(),
        "events": events_json,
        "eventCount": out.len(),
        "sseText": sse_text,
    }))
}

/// 把输出事件列表拼成 SSE 文本：有名事件输出 `event: ...\n`，`data` 按行拆 `data: ...\n`，
/// 帧尾空行。
fn render_sse(events: &[StreamOutEvent]) -> String {
    let mut b = String::new();
    for e in events {
        if let Some(name) = &e.event {
            b.push_str("event: ");
            b.push_str(name);
            b.push('\n');
        }
        for line in e.data.lines() {
            b.push_str("data: ");
            b.push_str(line);
            b.push('\n');
        }
        if e.data.is_empty() {
            b.push_str("data: \n");
        }
        b.push('\n');
    }
    b
}

/// 干净的 SSE 文本分块解析：按空行分帧；忽略 `:` 注释 / 心跳行；`data:` 多行拼接（`\n` 连接）；
/// 兼容 CRLF / LF。
fn parse_sse_text(text: &str) -> Result<Vec<StreamEventInput>, Response> {
    let mut events = Vec::new();
    let mut cur_event: Option<String> = None;
    let mut data_lines: Vec<String> = Vec::new();
    let mut in_block = false;

    for raw in text.split('\n') {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() {
            if in_block {
                events.push(StreamEventInput {
                    event: cur_event.take(),
                    data: data_lines.join("\n"),
                });
                data_lines.clear();
                in_block = false;
            }
            continue;
        }
        in_block = true;
        if line.starts_with(':') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("event:") {
            cur_event = Some(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.trim_start().to_string());
        }
    }
    if in_block {
        events.push(StreamEventInput {
            event: cur_event.take(),
            data: data_lines.join("\n"),
        });
    }
    Ok(events)
}

// ---------------------------------------------------------------------------
// 协议自省
// ---------------------------------------------------------------------------

async fn protocols_handler(State(st): State<Arc<ProtoState>>, req: Request) -> Response {
    let peer = effective_peer(&req);
    let headers = req.headers().clone();
    if let Some(r) = authenticate(&st.gateway, peer, &headers) {
        return r;
    }

    let matrix: Vec<[String; 2]> = ALL_FORMATS
        .iter()
        .flat_map(|&from| {
            ALL_FORMATS.iter().filter(move |&&to| to != from).map(move |&to| {
                [from.as_str().to_string(), to.as_str().to_string()]
            })
        })
        .collect();

    success(json!({
        "ok": true,
        "protocols": PROTOCOL_IDS,
        "matrix": matrix,
    }))
}

#[cfg(test)]
mod tests;
