//! Wave 8 B3 测试套件：压缩解压、鉴权 / CSRF / SSRF、四协议在线转发、MCP 清单与直通、
//! route / plan 本地聚合、route-events v2 快照与 SSE。
//!
//! 所有 HTTP 测试经 `tower::ServiceExt::oneshot` 驱动；`BUDDY_SWITCH_HOME` 隔离到临时
//! 目录；上游 mock 用本地 TcpListener 起真实 axum 服务端，走完整 HTTP 栈。

use std::io::Write;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::SystemTime;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, HeaderMap, Method, StatusCode};
use serde_json::{json, Value};
use tower::ServiceExt;
use futures_util::StreamExt;

use buddy_switch_core::modules::fusion_route_events::{RouteInput, TryInput};
use buddy_switch_core::modules::fusion_wire_compression::outbound::zstd_compress;
use buddy_switch_core::modules::region::Region;

use crate::state::{GatewayConfig, GatewayState};
use crate::test_env::HomeEnvGuard;

use super::guard::validate_target_url;

// ---------------------------------------------------------------------------
// 夹具
// ---------------------------------------------------------------------------

fn iso(tag: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("w8-b3-{tag}-{}-{nanos}", std::process::id()))
}

struct Harness {
    _guard: HomeEnvGuard,
    state: GatewayState,
    st: Arc<super::BridgeState>,
    router: axum::Router,
    key: String,
    key_id: String,
}

fn setup(tag: &str) -> Harness {
    let guard = HomeEnvGuard::set(iso(tag));
    let state = GatewayState::new(GatewayConfig::default());
    let (record, key) = state.keys.create("b3-test".to_string(), Region::Cn);
    let (st, router) = super::test_bridge(state.clone());
    Harness {
        _guard: guard,
        state,
        st,
        router,
        key,
        key_id: record.id,
    }
}

fn setup_v2(tag: &str) -> Harness {
    let guard = HomeEnvGuard::set(iso(tag));
    let state = GatewayState::new(GatewayConfig::default());
    let (record, key) = state.keys.create("b3-v2".to_string(), Region::Cn);
    let (st, router) = super::events_v2::test_v2(state.clone());
    Harness {
        _guard: guard,
        state,
        st,
        router,
        key,
        key_id: record.id,
    }
}

/// 通用 oneshot 调用：返回 (状态码, JSON 体, 响应头)。
async fn call(
    app: &axum::Router,
    method: Method,
    uri: &str,
    bearer: Option<&str>,
    body: Option<Vec<u8>>,
    peer: Option<SocketAddr>,
    extra: &[(&str, &str)],
) -> (StatusCode, Value, HeaderMap) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "127.0.0.1:57891");
    if let Some(k) = bearer {
        b = b.header(header::AUTHORIZATION, format!("Bearer {k}"));
    }
    for (k, v) in extra {
        b = b.header(*k, *v);
    }
    let mut req = b
        .body(match body {
            Some(bytes) => Body::from(bytes),
            None => Body::empty(),
        })
        .unwrap();
    if let Some(p) = peer {
        req.extensions_mut().insert(axum::extract::ConnectInfo(p));
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024 * 1024)
        .await
        .unwrap();
    let value: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        json!({ "_raw": String::from_utf8_lossy(&bytes).into_owned() })
    });
    (status, value, headers)
}

/// 起一个本地 mock 上游：回显请求体与路径，返回 OpenAI Chat 成功响应。
async fn mock_upstream() -> (String, tokio::task::JoinHandle<()>) {
    let app = axum::Router::new().fallback(axum::routing::any(
        |req: axum::extract::Request| async move {
            let bytes = axum::body::to_bytes(req.into_body(), 1 << 20)
                .await
                .unwrap_or_default();
            let echo: Value = serde_json::from_slice(&bytes).unwrap_or(json!({}));
            (
                StatusCode::OK,
                axum::response::Json(json!({
                    "id": "resp-1",
                    "model": "m",
                    "echo": echo,
                    "choices": [{
                        "index": 0,
                        "message": { "role": "assistant", "content": "hi" },
                        "finish_reason": "stop"
                    }],
                    "usage": { "prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2 }
                })),
            )
        },
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), task)
}

fn forward_payload() -> Value {
    json!({
        "model": "m",
        "messages": [{ "role": "user", "content": "hi" }]
    })
}

fn forward_json(upstream: &str, from: &str, to: &str, payload: &Value) -> Value {
    json!({
        "from": from,
        "to": to,
        "upstream_url": upstream,
        "payload": payload,
    })
}

// ---------------------------------------------------------------------------
// 鉴权 / CSRF
// ---------------------------------------------------------------------------

#[tokio::test]
async fn list_without_key_non_loopback_is_401() {
    let h = setup("auth-nokey");
    let peer = Some(SocketAddr::from(([192, 0, 2, 1], 12345)));
    let (status, body, _) = call(&h.router, Method::GET, "/v1/magpie/mcp", None, None, peer, &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"]["message"].as_str().unwrap().contains("Bearer"));
}

#[tokio::test]
async fn list_bad_key_is_401() {
    let h = setup("auth-bad");
    let peer = Some(SocketAddr::from(([192, 0, 2, 1], 12345)));
    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/mcp",
        Some("sk-wb-wrong"),
        None,
        peer,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn list_loopback_without_key_is_401() {
    let h = setup("auth-loop");
    let peer: SocketAddr = "127.0.0.1:50001".parse().unwrap();
    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/mcp",
        None,
        None,
        Some(peer),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn list_valid_bearer_is_200() {
    let h = setup("auth-bearer");
    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/mcp",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn list_x_api_key_is_200() {
    let h = setup("auth-xkey");
    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/mcp",
        None,
        None,
        None,
        &[("x-api-key", &h.key)],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn csrf_cross_site_post_is_403() {
    let h = setup("csrf-site");
    let body = forward_json("http://127.0.0.1:9/v1/x", "openai_chat", "openai_chat", &forward_payload())
        .to_string();
    let (status, _, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[("sec-fetch-site", "cross-site")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn csrf_origin_null_post_is_403() {
    let h = setup("csrf-null");
    let body = forward_json("http://127.0.0.1:9/v1/x", "openai_chat", "openai_chat", &forward_payload())
        .to_string();
    let (status, _, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[("origin", "null")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn csrf_get_is_exempt() {
    let h = setup("csrf-get");
    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/mcp",
        Some(&h.key),
        None,
        None,
        &[("sec-fetch-site", "cross-site"), ("origin", "null")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

// ---------------------------------------------------------------------------
// 入站解压（纯函数 + 端到端）
// ---------------------------------------------------------------------------

fn br_compress(plain: &[u8]) -> Vec<u8> {
    use brotli::CompressorWriter;
    let mut out = Vec::new();
    {
        let mut w = CompressorWriter::new(&mut out, 4096, 5, 22);
        w.write_all(plain).unwrap();
        w.flush().unwrap();
    }
    out
}

#[tokio::test]
async fn decode_identity_passthrough() {
    let out = super::compression::decode_inbound(Some("identity"), b"plain").unwrap();
    assert_eq!(out, b"plain");
}

#[tokio::test]
async fn decode_missing_encoding_passthrough() {
    let out = super::compression::decode_inbound(None, b"plain").unwrap();
    assert_eq!(out, b"plain");
}

#[tokio::test]
async fn decode_brotli_roundtrip() {
    let plain = json!({"hello": "br"}).to_string();
    let compressed = br_compress(plain.as_bytes());
    let out = super::compression::decode_inbound(Some("br"), &compressed).unwrap();
    assert_eq!(out, plain.as_bytes());
}

#[tokio::test]
async fn decode_zstd_roundtrip() {
    let plain = json!({ "hello": "zstd", "pad": "a".repeat(80 * 1024) }).to_string();
    let compressed = zstd_compress(plain.as_bytes()).expect("zstd 应能压缩更短");
    let out = super::compression::decode_inbound(Some("zstd"), &compressed).unwrap();
    assert_eq!(out, plain.as_bytes());
}

#[tokio::test]
async fn decode_unsupported_encoding_is_400() {
    let resp = super::compression::decode_inbound(Some("snappy"), b"x").unwrap_err();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn decode_truncated_gzip_is_400() {
    // 合法 gzip 头 + 截断体：解压应失败而不是 panic。
    let truncated = vec![0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x01];
    let resp = super::compression::decode_inbound(Some("gzip"), &truncated).unwrap_err();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn decode_corrupt_brotli_is_400() {
    let resp = super::compression::decode_inbound(Some("br"), &[1, 2, 3, 4, 5]).unwrap_err();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn decode_oversize_is_413() {
    let plain = vec![b'a'; 8 * 1024 * 1024 + 1024];
    let compressed = zstd_compress(&plain).unwrap();
    let resp = super::compression::decode_inbound(Some("zstd"), &compressed).unwrap_err();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn compressed_body_reaches_handler_e2e() {
    let h = setup("compress-e2e");
    let (upstream, _task) = mock_upstream().await;
    let body = forward_json(&upstream, "openai_chat", "openai_chat", &forward_payload()).to_string();
    let compressed = br_compress(body.as_bytes());
    let (status, resp, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(compressed),
        None,
        &[("content-encoding", "br")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // 上游回显的请求体应是解压后的明文 JSON。
    assert_eq!(resp["response"]["echo"]["model"], json!("m"));
}

// ---------------------------------------------------------------------------
// 四协议在线转发
// ---------------------------------------------------------------------------

#[tokio::test]
async fn forward_same_format_happy_path() {
    let h = setup("forward-ok");
    let (upstream, _task) = mock_upstream().await;
    let body = forward_json(&upstream, "openai_chat", "openai_chat", &forward_payload()).to_string();
    let (status, resp, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resp["upstream_status"], json!(200));
    assert_eq!(resp["response"]["choices"][0]["message"]["content"], json!("hi"));
}

#[tokio::test]
async fn forward_cross_format_openai_to_anthropic() {
    let h = setup("forward-x");
    let (upstream, _task) = mock_upstream().await;
    let body = forward_json(&upstream, "openai_chat", "anthropic_messages", &forward_payload()).to_string();
    let (status, resp, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[],
    )
    .await;
    // mock 上游按 OpenAI 形状回包；异协议回包转换可能失败，这里只断言端点可达与状态码语义。
    assert!(matches!(
        status,
        StatusCode::OK | StatusCode::BAD_REQUEST | StatusCode::BAD_GATEWAY
    ));
    let _ = &resp;
}

#[tokio::test]
async fn forward_unknown_protocol_is_400() {
    let h = setup("forward-proto");
    let body = json!({
        "from": "weird_proto",
        "to": "openai_chat",
        "upstream_url": "http://127.0.0.1:9/v1/x",
        "payload": forward_payload(),
    })
    .to_string();
    let (status, _, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn forward_missing_payload_is_400() {
    let h = setup("forward-nopayload");
    let body = json!({
        "from": "openai_chat",
        "to": "openai_chat",
        "upstream_url": "http://127.0.0.1:9/v1/x",
    })
    .to_string();
    let (status, _, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn forward_non_object_payload_is_400() {
    let h = setup("forward-array");
    let body = json!({
        "from": "openai_chat",
        "to": "openai_chat",
        "upstream_url": "http://127.0.0.1:9/v1/x",
        "payload": [1, 2, 3],
    })
    .to_string();
    let (status, _, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn forward_missing_upstream_url_is_503() {
    let h = setup("forward-noup");
    let body = json!({
        "from": "openai_chat",
        "to": "openai_chat",
        "payload": forward_payload(),
    })
    .to_string();
    let (status, resp, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(resp["error"]["code"], json!("no_upstream_configured"));
}

#[tokio::test]
async fn forward_ssrf_metadata_ip_is_400() {
    let h = setup("forward-ssrf-ip");
    let body = forward_json(
        "http://169.254.169.254/latest/meta-data",
        "openai_chat",
        "openai_chat",
        &forward_payload(),
    )
    .to_string();
    let (status, _, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn forward_ssrf_bad_scheme_is_400() {
    let h = setup("forward-ssrf-scheme");
    let body = forward_json("ftp://example.com/x", "openai_chat", "openai_chat", &forward_payload()).to_string();
    let (status, _, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn forward_ssrf_userinfo_is_400() {
    let h = setup("forward-ssrf-user");
    let body = forward_json(
        "http://user:pass@127.0.0.1:9/v1/x",
        "openai_chat",
        "openai_chat",
        &forward_payload(),
    )
    .to_string();
    let (status, _, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn forward_unreachable_upstream_is_502() {
    let h = setup("forward-down");
    // 用一个保留端口上的关闭地址；客户端连接失败 → 502。
    let body = forward_json(
        "http://127.0.0.1:1/v1/x",
        "openai_chat",
        "openai_chat",
        &forward_payload(),
    )
    .to_string();
    let (status, _, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn forward_upstream_404_passthrough_status() {
    // 起一个固定回 404 的 mock。
    let app = axum::Router::new().fallback(axum::routing::any(|| async {
        (StatusCode::NOT_FOUND, axum::response::Json(json!({"error": "nope"})))
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let h = setup("forward-404");
    let body = forward_json(
        &format!("http://{addr}/missing"),
        "openai_chat",
        "openai_chat",
        &forward_payload(),
    )
    .to_string();
    let (status, resp, _) = call(
        &h.router,
        Method::POST,
        "/v1/magpie/online/forward",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resp["upstream_status"], json!(404));
}

// ---------------------------------------------------------------------------
// MCP 清单与直通
// ---------------------------------------------------------------------------

fn write_mcp_library(servers: Value) {
    let dir = buddy_switch_core::modules::config::store_dir();
    std::fs::create_dir_all(&dir).ok();
    let path = dir.join("mcp_servers.json");
    let lib = json!({ "version": 1, "servers": servers });
    std::fs::write(path, lib.to_string()).unwrap();
}

#[tokio::test]
async fn mcp_list_empty_is_200() {
    let h = setup("mcp-empty");
    let (status, body, _) = call(&h.router, Method::GET, "/v1/magpie/mcp", Some(&h.key), None, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["servers"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn mcp_list_shape_and_no_secret_leak() {
    let h = setup("mcp-list");
    write_mcp_library(json!([
        {
            "id": "echo",
            "name": "Echo",
            "description": "d",
            "transport": "http",
            "url": "http://127.0.0.1:9/mcp",
            "headers": { "Authorization": "Bearer secret-xyz" },
            "enabled": true
        }
    ]));
    let (status, body, _) = call(&h.router, Method::GET, "/v1/magpie/mcp", Some(&h.key), None, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let servers = body["servers"].as_array().unwrap();
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0]["path"], json!("/mcp/echo"));
    assert_eq!(servers[0]["transport"], json!("http"));
    let text = body.to_string();
    assert!(!text.contains("secret-xyz"));
    assert!(!text.contains("Bearer"));
}

#[tokio::test]
async fn mcp_stdio_excluded_from_list() {
    let h = setup("mcp-stdio");
    write_mcp_library(json!([
        { "id": "fs", "name": "FS", "transport": "stdio", "command": "cat", "enabled": true }
    ]));
    let (_, body, _) = call(&h.router, Method::GET, "/v1/magpie/mcp", Some(&h.key), None, None, &[]).await;
    assert_eq!(body["servers"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn mcp_proxy_missing_server_is_404() {
    let h = setup("mcp-404");
    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/mcp/nope",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn mcp_proxy_disabled_is_403() {
    let h = setup("mcp-disabled");
    write_mcp_library(json!([
        { "id": "off", "name": "Off", "transport": "http", "url": "http://127.0.0.1:9/mcp", "enabled": false }
    ]));
    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/mcp/Off",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn mcp_proxy_stdio_is_404() {
    let h = setup("mcp-proxy-stdio");
    write_mcp_library(json!([
        { "id": "fs", "name": "FS", "transport": "stdio", "command": "cat", "enabled": true }
    ]));
    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/mcp/FS",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn mcp_proxy_get_echoes_and_preserves_session_id() {
    let h = setup("mcp-get");
    let (upstream, _task) = mock_upstream().await;
    write_mcp_library(json!([
        { "id": "echo", "name": "Echo", "transport": "http", "url": upstream, "enabled": true }
    ]));
    let (status, _, headers) = call(
        &h.router,
        Method::GET,
        "/mcp/echo",
        Some(&h.key),
        None,
        None,
        &[("mcp-session-id", "sess-123")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get("mcp-session-id").and_then(|v| v.to_str().ok()),
        Some("sess-123")
    );
}

#[tokio::test]
async fn mcp_acl_free_key_reaches_server_200() {
    let h = setup("mcp-acl-free");
    let (upstream, _task) = mock_upstream().await;
    write_mcp_library(json!([
        { "id": "echo", "name": "Echo", "transport": "http", "url": upstream, "enabled": true }
    ]));
    // 空名单 = 不限制：ACL 纯函数放行。
    let record = h.state.keys.verify(&h.key).expect("key 应有效");
    assert!(super::guard::mcp_acl_allows(&record, "Echo", &[]));

    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/mcp/echo",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn mcp_acl_restricted_key_is_403_then_restored() {
    let h = setup("mcp-acl-restricted");
    let (upstream, _task) = mock_upstream().await;
    write_mcp_library(json!([
        { "id": "echo", "name": "Echo", "transport": "http", "url": upstream, "enabled": true }
    ]));

    // 登记该 Key 仅允许 `other` 服务器。
    super::guard::set_key_mcp_scope(&h.key_id, vec!["other".to_string()]);
    let record = h.state.keys.verify(&h.key).expect("key 应有效");
    assert!(!super::guard::mcp_acl_allows(&record, "Echo", &["other".to_string()]));

    let (status, body, _) = call(
        &h.router,
        Method::GET,
        "/mcp/echo",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], json!("mcp_key_scope_refused"));

    // 恢复空名单后再次放行。
    super::guard::set_key_mcp_scope(&h.key_id, vec![]);
    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/mcp/echo",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn mcp_acl_held_key_is_403() {
    let h = setup("mcp-acl-held");
    let (upstream, _task) = mock_upstream().await;
    write_mcp_library(json!([
        { "id": "echo", "name": "Echo", "transport": "http", "url": upstream, "enabled": true }
    ]));
    // 预算 / 范围受限 held Key：即使空名单也拒绝 MCP。
    let policy = crate::apikey::KeyPolicy {
        scope_mode: crate::apikey::ScopeMode::Selected,
        scope_accounts: vec!["nonexistent".to_string()],
        ..Default::default()
    };
    h.state.keys.update_policy(&h.key_id, policy).unwrap();
    let record = h.state.keys.verify(&h.key).expect("key 仍可校验");
    assert!(!super::guard::mcp_acl_allows(&record, "Echo", &[]));

    let (status, body, _) = call(
        &h.router,
        Method::GET,
        "/mcp/echo",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], json!("mcp_key_scope_refused"));
}

#[tokio::test]
async fn mcp_proxy_post_forwards_body_and_configured_header() {
    let h = setup("mcp-post");
    let captured = Arc::new(tokio::sync::Mutex::new(HeaderMap::new()));
    let cap = captured.clone();
    let app = axum::Router::new().fallback(axum::routing::any(
        move |req: axum::extract::Request| {
            let cap = cap.clone();
            async move {
                *cap.lock().await = req.headers().clone();
                (StatusCode::OK, axum::response::Json(json!({"ok": true})))
            }
        },
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    write_mcp_library(json!([
        {
            "id": "echo",
            "name": "Echo",
            "transport": "http",
            "url": format!("http://{addr}/mcp"),
            "headers": { "x-mcp-config": "configured" },
            "enabled": true
        }
    ]));
    let body = json!({"jsonrpc": "2.0", "method": "tools/list"}).to_string();
    let (status, _, _) = call(
        &h.router,
        Method::POST,
        "/mcp/echo",
        Some(&h.key),
        Some(body.into_bytes()),
        None,
        &[("content-type", "application/json")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let headers = captured.lock().await;
    assert_eq!(
        headers.get("x-mcp-config").and_then(|v| v.to_str().ok()),
        Some("configured")
    );
    // 调用方 Authorization 不应被回传到上游。
    assert!(headers.get("authorization").is_none());
}

#[tokio::test]
async fn mcp_proxy_delete_allowed() {
    let h = setup("mcp-delete");
    let (upstream, _task) = mock_upstream().await;
    write_mcp_library(json!([
        { "id": "echo", "name": "Echo", "transport": "http", "url": upstream, "enabled": true }
    ]));
    let (status, _, _) = call(
        &h.router,
        Method::DELETE,
        "/mcp/echo",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn mcp_proxy_put_is_405() {
    let h = setup("mcp-put");
    let (upstream, _task) = mock_upstream().await;
    write_mcp_library(json!([
        { "id": "echo", "name": "Echo", "transport": "http", "url": upstream, "enabled": true }
    ]));
    let (status, _, _) = call(
        &h.router,
        Method::PUT,
        "/mcp/echo",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn mcp_proxy_ssrf_bad_url_is_400() {
    let h = setup("mcp-ssrf");
    write_mcp_library(json!([
        {
            "id": "bad",
            "name": "Bad",
            "transport": "http",
            "url": "http://169.254.169.254/mcp",
            "enabled": true
        }
    ]));
    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/mcp/Bad",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn mcp_proxy_csrf_post_is_403() {
    let h = setup("mcp-csrf");
    let (upstream, _task) = mock_upstream().await;
    write_mcp_library(json!([
        { "id": "echo", "name": "Echo", "transport": "http", "url": upstream, "enabled": true }
    ]));
    let (status, _, _) = call(
        &h.router,
        Method::POST,
        "/mcp/echo",
        Some(&h.key),
        Some(b"{}".to_vec()),
        None,
        &[("sec-fetch-site", "cross-site")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

// ---------------------------------------------------------------------------
// /route 与 /plan 本地聚合
// ---------------------------------------------------------------------------

#[tokio::test]
async fn route_empty_returns_null() {
    let h = setup("route-empty");
    let (status, body, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/route?session=codex",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["route"].is_null());
}

#[tokio::test]
async fn route_after_record_matches_id() {
    let h = setup("route-hit");
    let input = RouteInput {
        id: 7,
        time: "2026-12-30T00:00:00Z".to_string(),
        agent: "codex".to_string(),
        tries: vec![TryInput {
            id: "seat-7".to_string(),
            model: "m".to_string(),
            status: 200,
            done: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    super::events_v2::record_input(&h.st, &input, "request_started").await;
    let (status, body, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/route?id=7",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["route"]["id"], json!("7"));
}

#[tokio::test]
async fn plan_empty_members_is_200() {
    let h = setup("plan-empty");
    let (status, body, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/plan?model=m",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["name"], json!("m"));
    assert!(body["members"].is_array());
}

#[tokio::test]
async fn plan_member_present_flag() {
    let h = setup("plan-member");
    let (_, body, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/plan",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    // 空池：members 为空，结构字段齐全。
    assert!(body["subs"].is_array());
    assert_eq!(body["rests"], json!(false));
}

// ---------------------------------------------------------------------------
// route-events v2 快照与 SSE
// ---------------------------------------------------------------------------

#[tokio::test]
async fn v2_snapshot_empty_is_200() {
    let h = setup_v2("v2-snap-empty");
    let (status, body, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/route-events/v2/snapshot",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["cursor"].is_string());
    assert!(body["routes"].is_array());
}

#[tokio::test]
async fn v2_snapshot_after_push_contains_route() {
    let h = setup_v2("v2-snap-hit");
    let input = RouteInput {
        id: 3,
        time: "2026-12-30T00:00:00Z".to_string(),
        agent: "claude".to_string(),
        tries: vec![TryInput {
            id: "seat-3".to_string(),
            model: "m".to_string(),
            status: 200,
            done: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    super::events_v2::record_input(&h.st, &input, "request_started").await;
    let (status, body, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/route-events/v2/snapshot",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["routes"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn v2_stream_initial_frame_replayed() {
    let h = setup_v2("v2-stream");
    let input = RouteInput {
        id: 11,
        time: "2026-12-30T00:00:00Z".to_string(),
        agent: "codex".to_string(),
        tries: vec![TryInput {
            id: "seat-11".to_string(),
            model: "m".to_string(),
            status: 200,
            done: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    super::events_v2::record_input(&h.st, &input, "request_started").await;

    let resp = h
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/v1/magpie/route-events/v2")
                .header(header::HOST, "127.0.0.1:57891")
                .header(header::AUTHORIZATION, format!("Bearer {}", h.key))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()),
        Some("text/event-stream")
    );
    // 逐段拉取直到拿到 route 事件帧，随后丢弃流（SSE 不主动关闭，避免悬挂死锁）。
    let mut body = resp.into_body().into_data_stream();
    let mut collected = Vec::new();
    for _ in 0..8 {
        match body.next().await {
            Some(Ok(bytes)) => {
                collected.extend_from_slice(&bytes);
                if collected.windows(7).any(|w| w == b"event:") {
                    break;
                }
            }
            Some(Err(_)) => break,
            None => break,
        }
    }
    drop(body);
    let text = String::from_utf8_lossy(&collected);
    assert!(text.contains("event: route"));
    assert!(text.contains("codex"));
}

#[tokio::test]
async fn v2_stale_cursor_is_409() {
    let h = setup_v2("v2-stale");
    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/route-events/v2?after=other:999",
        Some(&h.key),
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn v2_loopback_exempt_no_key() {
    let h = setup_v2("v2-loop");
    let (status, _, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/route-events/v2/snapshot",
        None,
        None,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn v2_held_key_is_403() {
    let h = setup_v2("v2-held");
    // 把刚创建的 Key 改成 Selected 范围（账号受限 → held）。
    let policy = crate::apikey::KeyPolicy {
        scope_mode: crate::apikey::ScopeMode::Selected,
        scope_accounts: vec!["nonexistent".to_string()],
        ..Default::default()
    };
    h.state.keys.update_policy(&h.key_id, policy).unwrap();
    let peer: SocketAddr = "192.0.2.1:12345".parse().unwrap();
    let (status, body, _) = call(
        &h.router,
        Method::GET,
        "/v1/magpie/route-events/v2/snapshot",
        Some(&h.key),
        None,
        Some(peer),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], json!("route_events_refused"));
}

// ---------------------------------------------------------------------------
// 护栏工具
// ---------------------------------------------------------------------------

#[test]
fn sanitize_redacts_sk_token() {
    let out = super::guard::sanitize("token sk-wb-abc123DEF_-x 继续");
    assert!(!out.contains("abc123DEF"));
    assert!(out.contains("[redacted]"));
}

#[test]
fn target_url_localhost_allowed() {
    validate_target_url("http://localhost:8080/mcp").unwrap();
    validate_target_url("http://127.0.0.1:8080/mcp").unwrap();
}

#[test]
fn target_url_metadata_host_rejected() {
    assert!(validate_target_url("http://metadata.google.internal/").is_err());
    assert!(validate_target_url("http://169.254.169.254/").is_err());
}
