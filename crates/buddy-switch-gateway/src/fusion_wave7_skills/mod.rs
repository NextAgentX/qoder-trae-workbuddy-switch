//! Wave 7 P4：远程技能 `skills.tar.gz` / `pull.sh` 网关端面。
//!
//! 移植上游 Magpie 固定 SHA `1161d7fa` 的 `internal/gateway/skills_pull.go` /
//! `hub_skills.go` 准入与响应：
//!
//! - `GET /v1/magpie/skills.tar.gz`：本机 Library 技能打成 `.tar.gz`，超限技能进
//!   `.magpie-skills` 清单并写 `X-Magpie-Skills-Left` 头，不进归档。
//! - `GET /v1/magpie/skills/pull.sh`：按请求 Host 渲染拉取脚本；Host 经
//!   [`render_pull_script`](buddy_switch_core::modules::fusion_skills_pull::render_pull_script)
//!   字符白名单校验，shell 注入字符直接 400，不反射进脚本。
//!
//! 准入矩阵对齐上游 `remoteSkillsFor`（`hub_skills.go:108`）：本机回环、网页来源、
//! 另一台 magpie 路由器、无 Key / 错 Key、受限（held）Key、网关未共享 —— 一律拒绝。
//! 本路由处于宿主 `browser_guard` 之外，鉴权与安全护栏在本模块内自完备。

use std::net::SocketAddr;
use std::sync::Arc;

use axum::{
    body::Body,
    extract::{ConnectInfo, State},
    http::{HeaderMap, HeaderName, HeaderValue, Request, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use buddy_switch_core::modules::fusion_ledger_honesty::{write_error_reply, KEY_HELD_CODE};
use buddy_switch_core::modules::fusion_skills_pull::{
    build_archive, render_pull_script, SKILLS_ARCHIVE_PATH, SKILLS_LEFT_HEADER, SKILLS_PULL_PATH,
};

use crate::apikey::{ApiKeyRecord, QuotaMode, ScopeMode};
use crate::fusion_child_key_auth::{try_authenticate_child, CHILD_KEY_SECRET_PREFIX};
use crate::state::GatewayState;

mod source;
#[cfg(test)]
mod tests;

pub use source::{GatewaySkillsSource, MockSkillsSource, SkillsSource};

/// 上游 `skillsPullRefused`（`skills_pull.go:57`）。
const REFUSED_MSG: &str = "magpie's skills are given only to another computer, with a gateway key of this magpie (Authorization: Bearer <key>), while it is shared (Settings → Share on local network); this computer's agents have them in their own folders";

/// 上游 `hubSkillsHeld`（`hub_skills.go:82`）。
const HELD_MSG: &str = "This gateway key is held to a budget, models or accounts, so it is given none of the skills in magpie's Library. A key of yours let use Magpie Memory from any computer is given them too: the key's ··· › Advanced › Magpie Memory in magpie's gateway keys, or `magpie gateway-key memory <id> on`.";

const NO_KEY_MSG: &str = "no API key was sent: send a magpie gateway key as Authorization: Bearer <key> (or x-api-key)";

struct SkillsApiState {
    gateway: GatewayState,
    source: Arc<dyn SkillsSource>,
}

/// 生产入口：签名与宿主 `lib.rs` 挂载点保持不变（返回已绑定状态的 `Router<()>`）。
pub fn skills_router(gateway: GatewayState) -> Router {
    let source = Arc::new(GatewaySkillsSource::new(Arc::new(gateway.clone())));
    skills_router_with(gateway, source)
}

/// 测试 / 预览入口：注入自定义 [`SkillsSource`]。
pub fn skills_router_with(gateway: GatewayState, source: Arc<dyn SkillsSource>) -> Router {
    let st = Arc::new(SkillsApiState { gateway, source });
    Router::new()
        .route(SKILLS_ARCHIVE_PATH, get(archive_handler))
        .route(SKILLS_PULL_PATH, get(script_handler))
        .with_state(st)
}

// ---------------------------------------------------------------------------
// 准入判定（对齐上游 remoteSkillsFor）
// ---------------------------------------------------------------------------

/// 转发 / 隧道标记头（上游 `forwardHeaders`，`lan.go:1249`）：经本机代理进来的回环
/// 请求按「另一台机器」对待，不享受本机放行。
const FORWARD_HEADERS: [&str; 11] = [
    "forwarded",
    "x-forwarded-for",
    "x-real-ip",
    "cf-connecting-ip",
    "true-client-ip",
    "tailscale-user-login",
    "cf-ray",
    "cdn-loop",
    "tailscale-funnel-request",
    "x-forwarded-host",
    "via",
];

fn proxied(headers: &HeaderMap) -> bool {
    FORWARD_HEADERS.iter().any(|h| {
        headers
            .get(HeaderName::from_static(h))
            .and_then(|v| v.to_str().ok())
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false)
    })
}

/// 上游 `local(r)`：回环对端、未经本机代理 / 隧道。本仓无 web 页面端口概念，
/// 后两项按回环 + 未带转发头判定。
fn is_local(peer: Option<SocketAddr>, headers: &HeaderMap) -> bool {
    let loopback = match peer {
        Some(addr) => addr.ip().is_loopback(),
        None => true,
    };
    loopback && !proxied(headers)
}

/// 上游 `hubFromPage`（`hub_mcp.go:332`）：Origin 在场即网页；否则仅当带
/// `Sec-Fetch-Site` 或 Mozilla UA 才判网页（`Sec-Fetch-Mode` 单独不算，Node fetch 会带）。
/// 本仓无 hub 入口 key 上下文（对齐上游 `hubKeyed=false`）。
fn hub_from_page(headers: &HeaderMap) -> bool {
    let origin = headers
        .get(axum::http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !origin.is_empty() {
        return true;
    }
    let sfs = headers
        .get(HeaderName::from_static("sec-fetch-site"))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let ua = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if sfs.is_empty() && !ua.starts_with("Mozilla/") {
        return false;
    }
    true
}

/// 读取调用方 Key：`Authorization: Bearer` → `x-api-key` → `x-goog-api-key` → `?key=`。
fn bearer_or_x_api_key(headers: &HeaderMap, query: Option<&str>) -> Option<String> {
    let auth = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let token = match auth.strip_prefix("Bearer ").or_else(|| auth.strip_prefix("bearer ")) {
        Some(rest) => rest.trim().to_string(),
        None if auth.eq_ignore_ascii_case("Bearer") => String::new(),
        None => auth.trim().to_string(),
    };
    if !token.is_empty() {
        return Some(token);
    }
    for name in ["x-api-key", "x-goog-api-key"] {
        if let Some(v) = headers
            .get(HeaderName::from_static(name))
            .and_then(|v| v.to_str().ok())
        {
            let t = v.trim().to_string();
            if !t.is_empty() {
                return Some(t);
            }
        }
    }
    if let Some(q) = query {
        if let Some(v) = q.split('&').find_map(|kv| kv.strip_prefix("key=")) {
            let t = v.trim().to_string();
            if !t.is_empty() {
                return Some(t);
            }
        }
    }
    None
}

fn verify_key(gateway: &GatewayState, presented: &str) -> Option<ApiKeyRecord> {
    if let Some(record) = gateway.keys.verify(presented) {
        return Some(record);
    }
    if presented.starts_with(CHILD_KEY_SECRET_PREFIX) {
        return try_authenticate_child(gateway, presented).ok().flatten();
    }
    None
}

/// 上游 `heldKey`：限额预算 / 模型 / 账号白名单受限的 Key 不给技能（用户自己的 Memory
/// 授权 Key 除外——本仓无 Memory 开关，按受限一律拒绝）。
fn is_held(record: &ApiKeyRecord) -> bool {
    let limited = record.budget_usd_daily.is_some()
        || record.budget_usd_monthly.is_some()
        || (record.quota_mode == QuotaMode::Limited && record.quota_limit > 0);
    let restricted = record.scope_mode == ScopeMode::Selected;
    limited || restricted
}

fn wrong_key_message(token: &str) -> String {
    let which = if token.len() >= 12 {
        format!("the API key ending in {}", &token[token.len() - 4..])
    } else {
        "the API key sent".to_string()
    };
    format!("{which} is not an enabled magpie gateway key: it is disabled, removed or mistyped (the magpie answering lists its keys under Gateway → Gateway keys)")
}

fn error_response(status: u16, message: &str, code: Option<&str>) -> Response {
    let reply = write_error_reply(status, message, code, None);
    let status_code =
        StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (
        status_code,
        [
            (
                axum::http::header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ),
            (
                axum::http::header::CACHE_CONTROL,
                HeaderValue::from_static("no-store"),
            ),
        ],
        reply.to_json_string(),
    )
        .into_response()
}

fn refused() -> Response {
    error_response(StatusCode::FORBIDDEN.as_u16(), REFUSED_MSG, None)
}

fn unauthorized(message: &str) -> Response {
    error_response(StatusCode::UNAUTHORIZED.as_u16(), message, None)
}

fn held() -> Response {
    error_response(StatusCode::FORBIDDEN.as_u16(), HELD_MSG, Some(KEY_HELD_CODE))
}

/// 准入判定：通过返回 `Ok(())`，否则直接返回拒绝响应。
fn authorize(
    st: &SkillsApiState,
    peer: Option<SocketAddr>,
    headers: &HeaderMap,
    query: Option<&str>,
) -> Result<(), Response> {
    // 另一台 magpie 的路由器（上游同时读 ctx 与 Header；本路由在 hub 链路之外，只读 Header）。
    if let Some(v) = headers.get(HeaderName::from_static("x-magpie-router")) {
        if !v.to_str().unwrap_or("").trim().is_empty() {
            return Err(refused());
        }
    }
    if hub_from_page(headers) {
        return Err(refused());
    }
    if is_local(peer, headers) {
        return Err(refused());
    }

    let Some(token) = bearer_or_x_api_key(headers, query) else {
        return Err(unauthorized(NO_KEY_MSG));
    };
    let Some(record) = verify_key(&st.gateway, &token) else {
        return Err(unauthorized(&wrong_key_message(&token)));
    };
    if is_held(&record) {
        return Err(held());
    }
    if !st.source.shared() {
        return Err(refused());
    }
    Ok(())
}

fn peer_of(req: &Request<Body>) -> Option<SocketAddr> {
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0)
        .or_else(crate::socket_stats::current_peer_addr)
}

// ---------------------------------------------------------------------------
// 端点
// ---------------------------------------------------------------------------

/// `GET /v1/magpie/skills.tar.gz`
async fn archive_handler(State(st): State<Arc<SkillsApiState>>, req: Request<Body>) -> Response {
    let peer = peer_of(&req);
    let (parts, _body) = req.into_parts();
    let query = parts.uri.query().map(|q| q.to_string());
    if let Err(resp) = authorize(&st, peer, &parts.headers, query.as_deref()) {
        return resp;
    }

    let skills = match st.source.skills() {
        Ok(skills) => skills,
        Err(err) => {
            return error_response(
                StatusCode::SERVICE_UNAVAILABLE.as_u16(),
                &format!("magpie couldn't read its Library: {err}"),
                None,
            );
        }
    };

    let built = match build_archive(&skills, st.source.max_total_bytes()) {
        Ok(built) => built,
        Err(err) => {
            return error_response(
                StatusCode::SERVICE_UNAVAILABLE.as_u16(),
                &err.to_string(),
                None,
            );
        }
    };

    let mut resp = Response::new(built.archive_bytes.into());
    resp.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("application/gzip"),
    );
    resp.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    if !built.left_out.is_empty() {
        if let Ok(value) = HeaderValue::from_str(&built.left_out.join(",")) {
            // axum `from_static` 拒绝大写 token；HTTP 头名大小写不敏感，存小写归一。
            if let Ok(name) = HeaderName::try_from(SKILLS_LEFT_HEADER) {
                resp.headers_mut().insert(name, value);
            }
        }
    }
    resp
}

/// `GET /v1/magpie/skills/pull.sh`
async fn script_handler(State(st): State<Arc<SkillsApiState>>, req: Request<Body>) -> Response {
    let peer = peer_of(&req);
    let (parts, _body) = req.into_parts();
    let query = parts.uri.query().map(|q| q.to_string());
    if let Err(resp) = authorize(&st, peer, &parts.headers, query.as_deref()) {
        return resp;
    }

    let host = parts
        .headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let base = format!("http://{}", host.trim_end_matches('/'));

    match render_pull_script(&base) {
        Ok(script) => {
            let mut resp = Response::new(script.into());
            resp.headers_mut().insert(
                axum::http::header::CONTENT_TYPE,
                HeaderValue::from_static("text/x-shellscript; charset=utf-8"),
            );
            resp.headers_mut().insert(
                axum::http::header::CACHE_CONTROL,
                HeaderValue::from_static("no-store"),
            );
            resp
        }
        // 固定文案：非法 Host 一律不回显原始头，避免注入字符进入任何响应体
        // （脚本与 JSON 错误信封都不反射 Host）。
        Err(_) => error_response(
            StatusCode::BAD_REQUEST.as_u16(),
            "invalid Host header",
            None,
        ),
    }
}
