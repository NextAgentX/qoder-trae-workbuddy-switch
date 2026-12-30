//! 本地管理面来源守卫（移植 magpie `internal/gateway/lan.go` 的 `local()` / `fromBrowser()`）。
//!
//! 规则与上游对齐：
//! - [`peer_is_loopback`]：对端 IP 是回环地址；无连接上下文（进程内 oneshot / 测试）放行，
//!   与本仓 `browser_guard` 的约定一致。
//! - [`looks_browser_origin`]：出现 `Origin` / `Sec-Fetch-Site` / `Sec-Fetch-Mode` 任一头，
//!   或 `User-Agent` 以 `Mozilla/` 开头，视为浏览器来源（magpie `fromBrowser`）。
//! - [`allow_local_admin`]：回环对端放行；非回环对端且呈浏览器来源 → 403。
//!
//! 本模块只做纯判定，不读 `GatewayState`；密钥鉴权由各路由自己负责。

use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use std::net::SocketAddr;

/// 浏览器来源拒绝码（错误信封 `error.code`）。
pub const CODE_COMPAT_BROWSER_ORIGIN: &str = "err.compat.browser_origin";
/// 非回环对端拒绝码。
pub const CODE_COMPAT_NOT_LOCAL: &str = "err.compat.not_local";

/// 守卫判定结果：`Ok(())` 放行；`Err` 为可直接映射为响应的拒绝原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardRejection {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

/// 对端是否回环地址。`None`（无连接上下文）按回环放行。
pub fn peer_is_loopback(peer: Option<SocketAddr>) -> bool {
    match peer {
        Some(addr) => addr.ip().is_loopback(),
        None => true,
    }
}

/// 请求头是否呈现浏览器来源（magpie `fromBrowser`，`lan.go:993`）。
pub fn looks_browser_origin(headers: &HeaderMap) -> bool {
    let has = |name: HeaderName| headers.contains_key(&name);
    has(axum::http::header::ORIGIN)
        || has(axum::http::header::HeaderName::from_static("sec-fetch-site"))
        || has(axum::http::header::HeaderName::from_static("sec-fetch-mode"))
        || headers
            .get(axum::http::header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .map(|ua| ua.starts_with("Mozilla/"))
            .unwrap_or(false)
}

/// 本地管理面准入：回环放行；非回环且呈浏览器来源拒绝。
pub fn allow_local_admin(
    peer: Option<SocketAddr>,
    headers: &HeaderMap,
) -> Result<(), GuardRejection> {
    if peer_is_loopback(peer) {
        return Ok(());
    }
    if looks_browser_origin(headers) {
        return Err(GuardRejection {
            status: StatusCode::FORBIDDEN,
            code: CODE_COMPAT_BROWSER_ORIGIN,
            message: "拒绝网页来源调用本地兼容管理面".to_string(),
        });
    }
    Err(GuardRejection {
        status: StatusCode::FORBIDDEN,
        code: CODE_COMPAT_NOT_LOCAL,
        message: "仅本机回环可访问该兼容端点".to_string(),
    })
}

/// 把拒绝原因渲染成错误信封响应（`{error:{message,type,code}}`）。
pub fn rejection_response(rejection: GuardRejection) -> axum::response::Response {
    let body = serde_json::json!({
        "error": {
            "message": rejection.message,
            "type": "permission_error",
            "code": rejection.code,
        }
    });
    (
        rejection.status,
        [
            (
                axum::http::header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ),
        ],
        body.to_string(),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderMap;

    #[test]
    fn loopback_peer_allowed() {
        let peer: SocketAddr = "127.0.0.1:57891".parse().unwrap();
        assert!(allow_local_admin(Some(peer), &HeaderMap::default()).is_ok());
        // 无连接上下文（测试/进程内）放行。
        assert!(allow_local_admin(None, &HeaderMap::default()).is_ok());
    }

    #[test]
    fn non_loopback_browser_origin_rejected() {
        let peer: SocketAddr = "203.0.113.7:57891".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(axum::http::header::ORIGIN, HeaderValue::from_static("http://evil.example"));
        let err = allow_local_admin(Some(peer), &headers).unwrap_err();
        assert_eq!(err.status, StatusCode::FORBIDDEN);
        assert_eq!(err.code, CODE_COMPAT_BROWSER_ORIGIN);
    }

    #[test]
    fn non_loopback_cli_agent_rejected_as_not_local() {
        let peer: SocketAddr = "203.0.113.7:57891".parse().unwrap();
        let err = allow_local_admin(Some(peer), &HeaderMap::default()).unwrap_err();
        assert_eq!(err.code, CODE_COMPAT_NOT_LOCAL);
    }

    #[test]
    fn browser_detection_via_ua() {
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::USER_AGENT,
            HeaderValue::from_static("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)"),
        );
        assert!(looks_browser_origin(&headers));
        let cli = HeaderMap::new();
        assert!(!looks_browser_origin(&cli));
    }
}
