//! Library MCP 清单与 `/mcp/{name}` 直通。
//!
//! - 清单只回显名称 / 标题 / 路径 / 传输方式，**不**回显 headers / env / command / args；
//! - 直通仅放行 HTTP / SSE 传输；stdio 服务器不在本端面暴露；
//! - 出站过 SSRF 守卫，不跟随重定向，不回传调用方 Authorization / Cookie；
//! - 保留 `Mcp-Session-Id` 请求 / 响应头。

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use axum::extract::Request;
use serde_json::{json, Value};

use buddy_switch_core::modules::mcp::{load_mcp_library, McpTransport};

use super::guard::{
    authenticate, bad_gateway, csrf_refusal, forbidden, not_found, read_bounded_body,
    success, validate_target_url, UPSTREAM_TIMEOUT_SECS,
};
use super::BridgeState;

/// 直通时允许转发的请求头（其余浏览器 / 凭据头一律剥离）。
const FORWARD_REQUEST_HEADERS: &[&str] = &[
    "content-type",
    "accept",
    "accept-encoding",
    "user-agent",
    "mcp-session-id",
    "mcp-protocol-version",
];
/// 直通时允许回传的响应头。
const FORWARD_RESPONSE_HEADERS: &[&str] = &["content-type", "mcp-session-id", "mcp-protocol-version"];

/// `GET /v1/magpie/mcp`：Library MCP 服务器清单。
pub(crate) async fn list(State(st): State<Arc<BridgeState>>, req: Request) -> Response {
    let peer = super::guard::effective_peer(&req);
    let headers = req.headers().clone();
    let record = match authenticate(&st.gateway, peer, &headers) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    let mcp_list = super::guard::key_mcp_scope(&record.id);

    let library = load_mcp_library();
    let servers: Vec<Value> = library
        .servers
        .iter()
        .filter(|s| s.enabled)
        .filter(|s| matches!(s.transport, McpTransport::Http | McpTransport::Sse))
        .filter(|s| super::guard::mcp_acl_allows(&record, &s.name, &mcp_list))
        .map(|s| {
            let slug = if !s.id.is_empty() { &s.id } else { &s.name };
            json!({
                "id": s.id,
                "name": s.name,
                "title": s.name,
                "description": s.description,
                "path": format!("/mcp/{slug}"),
                "transport": s.transport.as_str(),
                "enabled": s.enabled,
            })
        })
        .collect();

    success(json!({
        "version": library.version,
        "servers": servers,
    }))
}

/// `GET/POST/DELETE /mcp/:name`：MCP HTTP/SSE 服务器直通。
pub(crate) async fn proxy(
    State(st): State<Arc<BridgeState>>,
    Path(name): Path<String>,
    req: Request,
) -> Response {
    let method = req.method().clone();
    let headers = req.headers().clone();
    let peer = super::guard::effective_peer(&req);

    if !matches!(method, Method::GET | Method::HEAD | Method::POST | Method::DELETE) {
        return super::guard::err_response(
            StatusCode::METHOD_NOT_ALLOWED,
            "method_not_allowed",
            "仅 GET / HEAD / POST / DELETE 可直通 MCP 服务器",
        );
    }
    if let Some(rejection) = csrf_refusal(&method, &headers) {
        return rejection;
    }
    let record = match authenticate(&st.gateway, peer, &headers) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    let library = load_mcp_library();
    let Some(server) = library
        .servers
        .iter()
        .find(|s| s.name == name || s.id == name)
    else {
        return not_found("mcp_server_not_found", &format!("未找到 MCP 服务器 `{name}`"));
    };

    if !server.enabled {
        return forbidden("mcp_disabled", &format!("MCP 服务器 `{name}` 已禁用"));
    }
    match server.transport {
        McpTransport::Http | McpTransport::Sse => {}
        McpTransport::Stdio => {
            return not_found(
                "mcp_stdio_not_exposed",
                &format!("MCP 服务器 `{name}` 为 stdio 传输，不在 HTTP 端面暴露"),
            );
        }
    }
    let mcp_list = super::guard::key_mcp_scope(&record.id);
    if !super::guard::mcp_acl_allows(&record, &server.name, &mcp_list) {
        return forbidden(
            "mcp_key_scope_refused",
            "当前网关 Key 无权使用该 MCP 服务器",
        );
    }
    if let Err(resp) = validate_target_url(&server.url) {
        return resp;
    }

    let body = match read_bounded_body(req, st.max_body_bytes).await {
        Ok(b) => b,
        Err(resp) => return resp,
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

    let mut builder = client.request(reqwest_method(&method), &server.url);
    // 透传白名单请求头。
    for (k, v) in headers.iter() {
        if FORWARD_REQUEST_HEADERS.contains(&k.as_str()) {
            builder = builder.header(k.as_str(), v.as_bytes());
        }
    }
    // 注入服务器静态配置头（不覆盖调用方白名单头之外的凭据；配置头由库文件提供）。
    for (k, v) in &server.headers {
        builder = builder.header(k.as_str(), v.as_bytes());
    }
    if !body.is_empty() {
        builder = builder.body(body.to_vec());
    }

    let upstream = match builder.send().await {
        Ok(r) => r,
        Err(e) => {
            let reason = if e.is_timeout() { "MCP 上游响应超时" } else { "MCP 上游不可达" };
            return bad_gateway("mcp_upstream_unreachable", &format!("{reason}：{e}"));
        }
    };

    let status = upstream.status();
    let upstream_headers = upstream.headers().clone();
    let resp_bytes = match upstream.bytes().await {
        Ok(b) => b,
        Err(e) => return bad_gateway("mcp_upstream_body", &format!("MCP 上游响应体读取失败：{e}")),
    };

    let mut response_headers = HeaderMap::new();
    for (k, v) in upstream_headers.iter() {
        if FORWARD_RESPONSE_HEADERS.contains(&k.as_str()) {
            if let Ok(val) = HeaderValue::from_bytes(v.as_bytes()) {
                response_headers.insert(k.clone(), val);
            }
        }
    }
    // 上游未回写时，把请求侧会话 ID 原样带回，保持 MCP 会话关联。
    if !response_headers.contains_key("mcp-session-id") {
        if let Some(sid) = headers.get("mcp-session-id").and_then(|v| v.to_str().ok()) {
            if let Ok(val) = HeaderValue::from_str(sid) {
                response_headers.insert("mcp-session-id", val);
            }
        }
    }

    let mut builder = Response::builder().status(status);
    for (k, v) in response_headers.iter() {
        builder = builder.header(k.as_str(), v.as_bytes());
    }
    builder
        .body(axum::body::Body::from(resp_bytes))
        .map_err(|e| bad_gateway("response_build_failed", &format!("响应构造失败：{e}")))
        .unwrap_or_else(|e| e)
}

fn reqwest_method(method: &Method) -> reqwest::Method {
    reqwest::Method::from_bytes(method.as_str().as_bytes())
        .unwrap_or(reqwest::Method::POST)
}
