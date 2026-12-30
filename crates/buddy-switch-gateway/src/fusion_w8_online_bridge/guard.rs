//! 本端面共用的护栏工具：响应信封、鉴权、CSRF、有界读体、出站 SSRF 校验。
//!
//! 安全默认：本端面统一校验有效网关 Bearer Key，不因回环免 Key（subtask-b3 安全拍板）；
//! 错误消息脱敏，不回显 `sk-...` 密钥串。

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{OnceLock, RwLock};

use axum::body::Bytes;
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::extract::Request;
use serde_json::{json, Value};

use buddy_switch_core::modules::fusion_proxy_hardening::{
    classify, parse_host_literal, parse_url, AddressClass,
};

use crate::apikey::ApiKeyRecord;
use crate::state::GatewayState;

/// 错误消息回显长度上限（字节）。
const ERROR_MESSAGE_LIMIT: usize = 256;
/// 出站目标默认超时（秒）。
pub const UPSTREAM_TIMEOUT_SECS: u64 = 30;

// ---------------------------------------------------------------------------
// 响应信封
// ---------------------------------------------------------------------------

/// 成功 JSON：`{ "ok": true, ... }`。
pub fn success(payload: Value) -> Response {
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

/// 失败 JSON：`{ "ok": false, "error": { "code", "message" } }`。
pub fn err_response(status: StatusCode, code: &str, message: &str) -> Response {
    let body = json!({
        "ok": false,
        "error": { "code": code, "message": sanitize(message) },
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

pub fn bad_request(code: &str, message: &str) -> Response {
    err_response(StatusCode::BAD_REQUEST, code, message)
}

pub fn not_found(code: &str, message: &str) -> Response {
    err_response(StatusCode::NOT_FOUND, code, message)
}

pub fn forbidden(code: &str, message: &str) -> Response {
    err_response(StatusCode::FORBIDDEN, code, message)
}

pub fn unauthorized(message: &str) -> Response {
    err_response(StatusCode::UNAUTHORIZED, "authentication_error", message)
}

pub fn bad_gateway(code: &str, message: &str) -> Response {
    err_response(StatusCode::BAD_GATEWAY, code, message)
}

pub fn unavailable(code: &str, message: &str) -> Response {
    err_response(StatusCode::SERVICE_UNAVAILABLE, code, message)
}

/// 错误消息脱敏：截断并把 `sk-...` 密钥串替换为占位符。
pub fn sanitize(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(idx) = rest.find("sk-") {
        out.push_str(&rest[..idx]);
        let tail = &rest[idx..];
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
// 对端 / 鉴权 / CSRF
// ---------------------------------------------------------------------------

/// 取请求对端地址（ConnectInfo 优先，回退进程内 peer 记录）。
pub fn effective_peer(req: &Request) -> Option<SocketAddr> {
    req.extensions()
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0)
        .or_else(crate::socket_stats::current_peer_addr)
}

fn bearer_or_x_api_key(headers: &HeaderMap) -> Option<String> {
    extract_token(headers)
}

/// 提取 Bearer / `x-api-key` 明文（供 route-events 门闸复查 Key 状态）。
pub fn extract_token(headers: &HeaderMap) -> Option<String> {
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

/// Key 是否受预算 / 模型 / 账号限制（held 口径对齐 core `route_events_access`）。
///
/// 本仓 Key 记录没有独立的 MCP 权限字段：Selected 账号范围与显式日 / 月预算视为受限。
pub fn key_is_held(record: &ApiKeyRecord) -> bool {
    record.budget_usd_daily.is_some()
        || record.budget_usd_monthly.is_some()
        || matches!(
            record.scope_mode,
            crate::apikey::ScopeMode::Selected
        )
}

/// 上游 `Key.MCP` 全拒占位常量（`internal/access/mcp.go:20` `const NoMCP = "-"`）。
const NO_MCP: &str = "-";

/// 旁路注册表：`key_id → 上游 Key.MCP 等价名单`。
///
/// 本仓 `ApiKeyRecord` 没有原生 `mcp` 字段（`apikey.rs:387–437`），宿主接线时经
/// [`set_key_mcp_scope`] 登记；无记录视为空名单 = 不限制全部 MCP。
static MCP_SCOPES: OnceLock<RwLock<BTreeMap<String, Vec<String>>>> = OnceLock::new();

fn mcp_scopes() -> &'static RwLock<BTreeMap<String, Vec<String>>> {
    MCP_SCOPES.get_or_init(|| RwLock::new(BTreeMap::new()))
}

/// 登记某 Key 的上游 `Key.MCP` 等价名单（`<server>` / `<server>/<tool>` / `-` 全拒）。
#[allow(dead_code)]
pub fn set_key_mcp_scope(key_id: &str, servers: Vec<String>) {
    if let Ok(mut map) = mcp_scopes().write() {
        map.insert(key_id.to_string(), servers);
    }
}

/// 取某 Key 的旁路 MCP 名单（无记录返回空 = 不限制）。
pub fn key_mcp_scope(key_id: &str) -> Vec<String> {
    mcp_scopes()
        .read()
        .ok()
        .and_then(|map| map.get(key_id).cloned())
        .unwrap_or_default()
}

/// MCP ACL：禁用 / held Key 一律拒绝；空名单放行；按 server 名或 `server/tool` 前缀匹配。
///
/// 对齐上游 `internal/access/mcp.go:65–80` `mcpServer`：空列表放行一切；`-` 单独存在全拒；
/// 列中出现整站条目或同站工具条目即放行该站。
pub fn mcp_acl_allows(record: &ApiKeyRecord, server_name: &str, mcp_list: &[String]) -> bool {
    if record.revoked_at.is_some() || key_is_held(record) {
        return false;
    }
    if mcp_list.is_empty() {
        return true;
    }
    if mcp_list.len() == 1 && mcp_list[0] == NO_MCP {
        return false;
    }
    mcp_list.iter().any(|e| {
        let s = e.split('/').next().unwrap_or(e.as_str());
        s == server_name
    })
}

/// 鉴权：安全默认统一校验有效网关 Bearer Key，不因回环对端免 Key。
///
/// 成功返回命中的 Key 记录；无 token 或验证失败一律返回 401。
pub fn authenticate(
    gateway: &GatewayState,
    _peer: Option<SocketAddr>,
    headers: &HeaderMap,
) -> Result<ApiKeyRecord, Response> {
    let presented = bearer_or_x_api_key(headers);
    match presented.as_ref().and_then(|t| gateway.keys.verify(t)) {
        Some(record) => Ok(record),
        None => Err(unauthorized(
            "需要有效的网关 Bearer Key（Authorization: Bearer <key> 或 x-api-key: <key>）",
        )),
    }
}

/// 同源 CSRF 守卫：仅约束非 GET / HEAD / OPTIONS。
///
/// - `Sec-Fetch-Site: cross-site` → 403；
/// - `Origin: null` → 403；
/// - `Origin` authority 与 `Host` 头不一致（回环对除外）→ 403；
/// - 不带 `Origin` / `Sec-Fetch-Site` 的纯服务端调用（curl / SDK）放行进入鉴权。
pub fn csrf_refusal(method: &Method, headers: &HeaderMap) -> Option<Response> {
    if matches!(method, &Method::GET | &Method::HEAD | &Method::OPTIONS) {
        return None;
    }

    let site = headers
        .get(HeaderName::from_static("sec-fetch-site"))
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase());
    if site.as_deref() == Some("cross-site") {
        return Some(forbidden(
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
        return Some(forbidden("origin_null", "Origin: null 被拒绝"));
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
            return Some(forbidden(
                "cross_origin",
                "Origin 与 Host 不一致，跨站调用被拒绝",
            ));
        }
    }
    None
}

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

// ---------------------------------------------------------------------------
// 有界读体
// ---------------------------------------------------------------------------

/// 有界读取请求体；超限 / 流中断返回可直接下发的拒绝响应。
pub async fn read_bounded_body(req: Request, limit: usize) -> Result<Bytes, Response> {
    match axum::body::to_bytes(req.into_body(), limit.saturating_add(1)).await {
        Ok(bytes) => {
            if bytes.len() > limit {
                return Err(err_response(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "payload_too_large",
                    "请求体超过本端面字节上限",
                ));
            }
            Ok(bytes)
        }
        Err(_) => Err(bad_request(
            "bad_request",
            "请求体读取失败：连接被中断或数据不完整",
        )),
    }
}

// ---------------------------------------------------------------------------
// 出站 SSRF 校验
// ---------------------------------------------------------------------------

/// 拒绝的元数据主机名（云元数据端点）。
fn is_metadata_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == "metadata.google.internal" || h == "metadata" || h.ends_with(".metadata.google.internal")
}

/// 校验出站目标 URL：仅 http/https、禁 userinfo、拒链路本地 / 元数据地址与主机。
///
/// 字面量 IP 按地址类别裁决；主机名仅放行回环别名与显式白名单（本端面不做 DNS 解析，
/// 防 rebinding：非字面量内网名一律拒绝，待生产接线接入配置白名单后放开）。
pub fn validate_target_url(raw: &str) -> Result<(), Response> {
    let url = parse_url(raw).map_err(|e| {
        bad_request("invalid_target_url", &format!("目标 URL 无法解析：{e}"))
    })?;
    if url.scheme != "http" && url.scheme != "https" {
        return Err(bad_request(
            "bad_scheme",
            "目标 URL 只允许 http/https",
        ));
    }
    if url.host.is_empty() {
        return Err(bad_request("missing_host", "目标 URL 缺少主机"));
    }
    if url.has_userinfo {
        return Err(bad_request(
            "embedded_credentials",
            "目标 URL 不允许内嵌 userinfo 凭据",
        ));
    }
    if is_metadata_host(&url.host) {
        return Err(bad_request(
            "blocked_host",
            "目标主机属于云元数据端点，已被拒绝",
        ));
    }

    if let Some(literal) = parse_host_literal(&url.host) {
        match classify(&literal) {
            AddressClass::Loopback | AddressClass::Private | AddressClass::Public => Ok(()),
            _ => Err(bad_request(
                "blocked_address",
                "目标地址属于链路本地 / 保留 / 组播等受限段，已被拒绝",
            )),
        }
    } else {
        // 主机名：放行回环别名；其余名称不解析即拒绝（本端面无 DNS 白名单）。
        let h = url.host.to_ascii_lowercase();
        if h == "localhost" || h.ends_with(".localhost") {
            Ok(())
        } else {
            Err(bad_request(
                "blocked_host",
                "目标主机名未在白名单内；仅回环字面量 / localhost 可直通",
            ))
        }
    }
}
