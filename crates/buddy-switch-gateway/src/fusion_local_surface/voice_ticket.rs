//! 上游 `internal/gateway/codex_voice.go` 的 `takeVoiceCall` 一次性语音票据外层剥离中间件。
//!
//! 上游机制（`codex_voice.go:365-420` 与 `gateway.go:1487` 中间件包裹顺序）：
//! - `/v1/live/<id>`（或 `/live/<id>` 经 `/v1` 前缀剥离匹配）→ 把路径末尾的 `/<id>` 从 URL path 剥掉
//!   （改写后的 `r.URL.Path` 为 `/v1/live`），票据 `id` 存入请求上下文（Rust 侧放 `req.extensions_mut()` 的
//!   [`VoiceCallTicket`]），后续 access log / 错误日志 / handler 打印 `req.uri()` 都只见到 `/v1/live`；
//! - `/v1/realtime`（或 `/realtime`）→ 从 query 中移除所有解码后键名为 `call_id` 的项，保留其余 query 项顺序，
//!   把最后一个 `call_id` 的 URL 解码值作为票据存入上下文；
//! - 剥离发生在所有内层日志中间件与路由匹配**之前**（`axum::Router::layer` 后加的是外层），
//!   因此 access log 与错误日志中 **grep 不到一次性票据**（COMP-15 验收第 3 条）。

use std::net::SocketAddr;

use axum::extract::{ConnectInfo, Request};
use axum::http::{
    header, HeaderMap, HeaderValue, StatusCode, Uri,
};
use axum::middleware::Next;
use axum::response::Response;
use buddy_switch_core::modules::fusion_diag_prof::{is_local, CallerContext};
use serde_json::json;

use crate::fusion_diag_api::json_response_with_headers;

/// 剥离后保存在 `Request::extensions()` 中的一次性通话票据，供下游语音 handler 取用。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceCallTicket(pub String);

/// 上游 `voiceCallID(id)`：非空、字节长度 ≤ 256、只含 ASCII 字母数字 / `-` / `_`。
pub fn voice_call_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// 上游 `voiceUnprefixed`：剥去可选 `/v1` 前缀供路由族判断（如 `/v1/live/...` → `/live/...`，`/live/...` 亦匹配）。
fn unprefixed_path(path: &str) -> &str {
    if let Some(rest) = path.strip_prefix("/v1") {
        if rest.starts_with('/') {
            return rest;
        }
    }
    path
}

fn url_decode_form(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| -> Option<u8> {
                match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                }
            };
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 上游 `takeVoiceCall` 纯逻辑等价实现：返回 `(新 path, 新 raw_query, Option<票据值>)`。
/// 返回的新 query 若与输入完全一致则原样回填（`/live/` 路径不动 query；`/realtime` 总是重新 join query）。
pub fn take_voice_call_from_parts(
    path: &str,
    raw_query: Option<&str>,
) -> (String, Option<String>, Option<String>) {
    let unp = unprefixed_path(path);

    if let Some(after_live) = unp.strip_prefix("/live/") {
        let id = after_live.trim_end_matches('/');
        if !id.is_empty() {
            // 上游：strings.TrimSuffix(r.URL.Path, "/"+id)
            let suffix = format!("/{id}");
            let new_path = path
                .strip_suffix(&suffix)
                .map(|p| p.to_string())
                .unwrap_or_else(|| path.trim_end_matches('/').to_string());
            // 保留 `/` 根兜底
            let new_path = if new_path.is_empty() { "/".to_string() } else { new_path };
            return (new_path, raw_query.map(|q| q.to_string()), Some(id.to_string()));
        }
    }

    if unp == "/realtime" {
        if let Some(q) = raw_query {
            let mut kept: Vec<&str> = Vec::new();
            let mut last_call_id: Option<String> = None;
            let mut found = false;
            for part in q.split('&') {
                if part.is_empty() {
                    continue;
                }
                let (k_raw, v_raw) = match part.split_once('=') {
                    Some((k, v)) => (k, v),
                    None => (part, ""),
                };
                if url_decode_form(k_raw) == "call_id" {
                    last_call_id = Some(url_decode_form(v_raw));
                    found = true;
                } else {
                    kept.push(part);
                }
            }
            if found {
                return (path.to_string(), Some(kept.join("&")), last_call_id);
            }
        }
    }

    (path.to_string(), raw_query.map(|q| q.to_string()), None)
}

fn rewrite_request_uri(uri: &Uri, new_path: &str, new_query: Option<&str>) -> Option<Uri> {
    let pq = match new_query {
        Some(q) if !q.is_empty() => format!("{new_path}?{q}"),
        _ => new_path.to_string(),
    };
    let mut parts = uri.clone().into_parts();
    parts.path_and_query = Some(pq.parse().ok()?);
    Uri::from_parts(parts).ok()
}

/// axum 最外层中间件：在 access log / 错误日志 / 路由匹配之前剥离一次性语音票据 URL 参数。
pub async fn take_voice_call_mw(mut req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let raw_query = req.uri().query().map(|s| s.to_string());
    let (new_path, new_query, ticket) = take_voice_call_from_parts(&path, raw_query.as_deref());

    if let Some(ref t) = ticket {
        req.extensions_mut().insert(VoiceCallTicket(t.clone()));
    }
    if new_path != path || new_query.as_deref() != raw_query.as_deref() {
        if let Some(u) = rewrite_request_uri(req.uri(), &new_path, new_query.as_deref()) {
            *req.uri_mut() = u;
        }
    }

    let mut resp = next.run(req).await;
    // 语音握手响应禁止 Referer 回传
    resp.headers_mut()
        .insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    resp
}

/// 上游 `fromCodex`（`gateway.go:10413-10451`）：`codexNamed` 或 `hostedCodex`。
pub fn from_codex(headers: &HeaderMap) -> bool {
    const CODEX_NAMES: [&str; 3] = ["codex", "acp-extension-codex", "@agentclientprotocol/codex-acp"];
    for k in ["user-agent", "originator"] {
        if let Some(v) = headers.get(k).and_then(|v| v.to_str().ok()) {
            let v = v.trim().to_ascii_lowercase();
            if CODEX_NAMES.iter().any(|n| v.starts_with(n)) || v.starts_with("vscode_agent_host") {
                return true;
            }
        }
    }
    false
}

fn request_peer(req: &Request) -> Option<SocketAddr> {
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0)
        .or_else(crate::socket_stats::current_peer_addr)
}

fn local_caller(req: &Request) -> CallerContext {
    let headers = req.headers();
    let via_proxy = ["forwarded", "x-forwarded-for", "x-real-ip", "cf-connecting-ip"]
        .iter()
        .any(|k| headers.get(*k).map(|v| !v.is_empty()).unwrap_or(false));
    CallerContext {
        remote_addr: request_peer(req).map(|p| p.ip()),
        via_proxy,
        host: headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string(),
        origin: headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()).map(str::to_string),
        sec_fetch_site: None,
        sec_fetch_mode: None,
        user_agent: headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(str::to_string),
    }
}

/// 上游 `voiceRefused` 前两道与身份/客户端守卫（纯函数，便于测试；返回 `(status, message)` 或 `Ok(())`）。
pub fn voice_refused_checks(peer: Option<SocketAddr>, via_proxy: bool, headers: &HeaderMap, agent_header: Option<&str>) -> Result<(), (StatusCode, String)> {
    let cc = CallerContext {
        remote_addr: peer.map(|p| p.ip()),
        via_proxy,
        host: String::new(),
        origin: None,
        sec_fetch_site: None,
        sec_fetch_mode: None,
        user_agent: None,
    };
    if !is_local(&cc) {
        return Err((
            StatusCode::FORBIDDEN,
            "a voice call is joined with the ChatGPT sign-in Codex has on the computer magpie runs on, so only Codex on that computer may ask magpie to join one".to_string(),
        ));
    }
    if !from_codex(headers) && agent_header != Some("codex") {
        return Err((
            StatusCode::FORBIDDEN,
            "magpie joins a voice call for Codex only, on Codex's own ChatGPT sign-in. For a realtime model, open GET /v1/realtime?model=<provider>/<model>".to_string(),
        ));
    }
    Ok(())
}

/// `GET/POST /v1/live` 本机端面（上游 `s.codexVoice` 的票据守卫入口段）。
/// - 若外层中间件尚未运行（如直接单测 handler），先自行运行 `take_voice_call_from_parts` 并从剥离后的 URI 取票据；
/// - 过 `voiceRefused` 守卫：非本机/代理 403、非 Codex 403；
/// - 票据已接收并剥离，但本机尚未配置上游 ChatGPT WebRTC 桥接，如实返回 **503**（绝不伪造语音接入成功，
///   且 503 响应 body / 错误信息中绝不包含一次性票据值本身）。
pub async fn voice_live_handler(req: Request) -> Response {
    let headers = req.headers().clone();
    let cc = local_caller(&req);
    let peer = cc.remote_addr.map(|ip| SocketAddr::new(ip, 0));
    let agent_h = headers.get("x-magpie-agent").and_then(|v| v.to_str().ok());
    if let Err((code, msg)) = voice_refused_checks(peer, cc.via_proxy, &headers, agent_h) {
        return json_response_with_headers(
            code,
            &json!({"error": {"message": msg, "type": "permission_error"}}),
            &[("cache-control".to_string(), "no-store".to_string())],
        );
    }

    // 提取票据：优先外层中间件存入的 Extension；若独立调用则直接本地剥离兜底
    let existing_ticket = req.extensions().get::<VoiceCallTicket>().map(|t| t.0.clone());
    let path = req.uri().path().to_string();
    let query = req.uri().query().map(|s| s.to_string());
    let (_clean_path, _clean_q, local_ticket) = take_voice_call_from_parts(&path, query.as_deref());
    let ticket = existing_ticket.or(local_ticket);

    match ticket {
        Some(t) if !t.is_empty() => {
            // 票据有效进入上下文但桥接未配置：诚实 503，且不把票据 t 拼进任何响应字段
            let _keep_ticket_alive_in_memory_only = t.len();
            json_response_with_headers(
                StatusCode::SERVICE_UNAVAILABLE,
                &json!({
                    "error": {
                        "message": "voice call ticket was taken from the URL before routing, but this host has no ChatGPT WebRTC bridge configured",
                        "type": "voice_bridge_unavailable",
                        "code": "voice_bridge_not_configured",
                        "ticket_received": true,
                    }
                }),
                &[
                    ("cache-control".to_string(), "no-store".to_string()),
                    ("referrer-policy".to_string(), "no-referrer".to_string()),
                ],
            )
        }
        _ => json_response_with_headers(
            StatusCode::BAD_REQUEST,
            &json!({
                "error": {
                    "message": "a live voice join needs its call ticket (e.g. GET /v1/live/<call_id> or /v1/realtime?call_id=...)",
                    "type": "invalid_request_error",
                    "code": "voice_call_ticket_missing",
                }
            }),
            &[("cache-control".to_string(), "no-store".to_string())],
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body};
    use axum::routing::get;
    use axum::Router;
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;

    #[test]
    fn voice_call_id_charset_and_length() {
        assert!(voice_call_id("abc-123_DEF"));
        assert!(!voice_call_id(""));
        assert!(!voice_call_id("has space"));
        assert!(!voice_call_id("slash/inside"));
        assert!(!voice_call_id("中文字符"));
        assert!(!voice_call_id(&"a".repeat(257)));
        assert!(voice_call_id(&"a".repeat(256)));
    }

    #[test]
    fn take_from_parts_live_and_realtime_and_unrelated() {
        let (p, q, t) = take_voice_call_from_parts("/v1/live/call_abc123", Some("model=gpt-realtime"));
        assert_eq!(p, "/v1/live");
        assert_eq!(q.as_deref(), Some("model=gpt-realtime"));
        assert_eq!(t.as_deref(), Some("call_abc123"));

        let (p2, _q2, t2) = take_voice_call_from_parts("/live/xyz-9", None);
        assert_eq!(p2, "/live");
        assert_eq!(t2.as_deref(), Some("xyz-9"));

        let (p3, q3, t3) = take_voice_call_from_parts(
            "/v1/realtime",
            Some("model=foo&call_id=first%2Bticket&call_id=second%20ticket&extra=1"),
        );
        assert_eq!(p3, "/v1/realtime");
        assert_eq!(q3.as_deref(), Some("model=foo&extra=1"), "保留其它 query 顺序且不保留 call_id");
        assert_eq!(t3.as_deref(), Some("second ticket"), "取最后一个 call_id 且做 URL 解码");

        let (p4, q4, t4) = take_voice_call_from_parts("/v1/chat/completions", Some("call_id=keep"));
        assert_eq!(p4, "/v1/chat/completions");
        assert_eq!(q4.as_deref(), Some("call_id=keep"));
        assert!(t4.is_none());
    }

    #[tokio::test]
    async fn middleware_strips_ticket_before_access_log_and_handler_sees_it() {
        let ticket = "vc_ticket_SECRET_9f8e7d6c5b";
        let access_log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let error_log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let handler_seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

        let log_clone = access_log.clone();
        let log_path = format!("/v1/live/{ticket}");
        let seen_clone = handler_seen.clone();

        // MethodRouter::layer 顺序：最后 .layer 的 take_voice_call_mw 最先执行 → 内层 access log → handler。
        let app = Router::new().route(
            "/v1/live/:call_id",
            get(move |req: Request| {
                let seen_c = seen_clone.clone();
                async move {
                    let uri_str = req.uri().to_string();
                    assert_eq!(uri_str, "/v1/live", "handler 内 URI 已剥去票据");
                    let t = req.extensions().get::<VoiceCallTicket>().expect("票据已在 extensions");
                    seen_c.lock().unwrap().push(t.0.clone());
                    (StatusCode::SERVICE_UNAVAILABLE, format!("bridge unavailable path={}", req.uri().path()))
                }
            })
            .layer(axum::middleware::from_fn(move |req: Request, next: Next| {
                let log_c = log_clone.clone();
                async move {
                    log_c.lock().unwrap().push(format!("ACCESS {} {}", req.method(), req.uri()));
                    next.run(req).await
                }
            }))
            .layer(axum::middleware::from_fn(take_voice_call_mw)),
        );

        let resp = app
            .oneshot(Request::builder().method("GET").uri(log_path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = String::from_utf8(to_bytes(resp.into_body(), 4096).await.unwrap().to_vec()).unwrap();
        assert_eq!(body, "bridge unavailable path=/v1/live");
        assert!(!body.contains(ticket));

        let access_str = access_log.lock().unwrap().join("\n");
        let error_str = error_log.lock().unwrap().join("\n");
        let all_logs = format!("{access_str}\n{error_str}");
        assert!(all_logs.contains("/v1/live"), "access log 正常记录了端点: {all_logs}");
        assert!(!all_logs.contains(ticket), "access log / error log 绝不能 grep 到一次性票据: {all_logs}");
        assert_eq!(handler_seen.lock().unwrap().as_slice(), &[ticket.to_string()]);
    }

    #[test]
    fn voice_refused_lan_and_non_codex_guards() {
        let lan: SocketAddr = "192.168.1.20:1234".parse().unwrap();
        let mut h = HeaderMap::new();
        h.insert(header::USER_AGENT, HeaderValue::from_static("codex_cli_rs/0.1"));
        let (c1, m1) = voice_refused_checks(Some(lan), false, &h, None).unwrap_err();
        assert_eq!(c1, StatusCode::FORBIDDEN);
        assert!(m1.contains("only Codex on that computer"));

        let local: SocketAddr = "127.0.0.1:1234".parse().unwrap();
        let h2 = HeaderMap::new(); // 无 Codex UA/originator
        let (c2, m2) = voice_refused_checks(Some(local), false, &h2, None).unwrap_err();
        assert_eq!(c2, StatusCode::FORBIDDEN);
        assert!(m2.contains("magpie joins a voice call for Codex only"));

        assert!(voice_refused_checks(Some(local), false, &h, None).is_ok());
        // hosted codex 头与 ACP codex 名
        let mut h3 = HeaderMap::new();
        h3.insert("originator", HeaderValue::from_static("@agentclientprotocol/codex-acp"));
        assert!(voice_refused_checks(Some(local), false, &h3, None).is_ok());
        assert!(voice_refused_checks(Some(local), false, &HeaderMap::new(), Some("codex")).is_ok());
        // 代理头拒绝本机身份
        assert!(voice_refused_checks(Some(local), true, &h, None).is_err());
    }
}
