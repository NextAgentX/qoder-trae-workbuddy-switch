//! P4 B7 · 浏览器来源守卫（本地网关防网页调用 + DNS rebinding）。
//!
//! ## 为什么需要
//!
//! 网关默认监听回环地址。回环地址上的 HTTP 服务对**本机浏览器里的任意网页**是可达的：
//! 网页只要 `fetch('http://127.0.0.1:57892/v1/chat/completions')` 就能消耗用户额度
//! （即使带了 Key，Key 也可能被同一台机器上的恶意页面读到）。DNS rebinding 则让公网
//! 域名解析到 127.0.0.1 绕过浏览器同源限制。
//!
//! ## 判据（按顺序）
//!
//! 1. **浏览器来源**：出现 `Origin` / `Referer` / `Sec-Fetch-Site` / `Sec-Fetch-Mode`
//!    任一请求头即拒绝 —— CLI / SDK 不发这些头，浏览器一定会发；
//! 2. **DNS rebinding**：`Host` 必须是回环名（`localhost` / `127.x.x.x` / `[::1]`，
//!    可带端口）。显式 `allow_non_loopback = true` 时跳过本项（用户已确认风险）。
//!
//! 拒绝体沿用网关错误信封 `{error:{message,type,code}}`，客户端可编程识别。
//!
//! ## 边界
//!
//! - 只挂在四个网关的 LLM 路由上；管理面（Tauri 命令 / webui `/api/*`）不走这里。
//! - 不校验 `Authorization`：鉴权仍由各路由自己的密钥校验负责，本守卫只挡「来源」。
//! - 非法 `Host` 头整体拒绝（HTTP/1.1 必须带 Host；缺失视为异常）。

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// 浏览器来源拒绝码。
pub const CODE_BROWSER_ORIGIN: &str = "err.browser_origin.blocked";
/// 非回环 Host（疑似 DNS rebinding）拒绝码。
pub const CODE_HOST_NOT_LOOPBACK: &str = "err.host_not_loopback";
/// 来源 IP 不在白名单内拒绝码（移植 magpie allow.go）。
pub const CODE_IP_NOT_ALLOWED: &str = "err.ip_not_allowed";

/// 一次拒绝：状态码 + 机器码 + 可读文案。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

impl Rejection {
    fn into_response(self) -> Response {
        let body = serde_json::json!({
            "error": {
                "message": self.message,
                "type": "permission_error",
                "code": self.code,
            }
        });
        (
            self.status,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            body.to_string(),
        )
            .into_response()
    }
}

/// 纯判定：浏览器来源 + DNS rebinding。`allow_non_loopback` 为真时跳过 Host 校验。
pub fn check(headers: &HeaderMap, allow_non_loopback: bool) -> Result<(), Rejection> {
    // 1. 浏览器来源：任一「只会在浏览器里出现」的头都拒绝。
    let browser_headers = [
        header::ORIGIN,
        header::REFERER,
        header::HeaderName::from_static("sec-fetch-site"),
        header::HeaderName::from_static("sec-fetch-mode"),
    ];
    for name in browser_headers {
        if headers.contains_key(&name) {
            return Err(Rejection {
                status: StatusCode::FORBIDDEN,
                code: CODE_BROWSER_ORIGIN,
                message: format!(
                    "拒绝网页来源调用本地网关（检测到 `{}` 头）。请用 CLI / SDK 直连；\
                     浏览器页面不应访问本端口。",
                    name.as_str()
                ),
            });
        }
    }

    // 2. DNS rebinding：Host 必须是回环名。
    //
    // 缺失 Host 不按 rebinding 处理：浏览器（含攻击页面）一定发 Host，缺 Host 只会是
    // HTTP/1.0 或进程内直连（测试 / 内置探针）。空 Host 头则按非法处理。
    if !allow_non_loopback {
        if let Some(host) = headers.get(header::HOST).and_then(|value| value.to_str().ok()) {
            if !host_is_loopback(host) {
                return Err(Rejection {
                    status: StatusCode::FORBIDDEN,
                    code: CODE_HOST_NOT_LOOPBACK,
                    message: format!(
                        "Host `{host}` 不是回环地址（疑似 DNS rebinding），已拒绝。\
                         如确需非回环监听，请在配置中显式开启 `allow_non_loopback`。"
                    ),
                });
            }
        }
    }

    Ok(())
}

/// `Host` 是否为回环（支持 `localhost` / `127.x.x.x` / `[::1]`，可带端口）。
pub fn host_is_loopback(host: &str) -> bool {
    let host = host.trim();
    if host.is_empty() {
        return false;
    }
    let hostname = if let Some(rest) = host.strip_prefix('[') {
        match rest.split_once(']') {
            Some((inner, _)) => inner,
            None => return false,
        }
    } else {
        match host.rsplit_once(':') {
            Some((name, port)) if !port.is_empty() && port.chars().all(|ch| ch.is_ascii_digit()) => {
                name
            }
            _ => host,
        }
    };
    let lowered = hostname.to_ascii_lowercase();
    if lowered == "localhost" || lowered == "::1" || lowered == "0:0:0:0:0:0:0:1" {
        return true;
    }
    // IPv4 回环必须严格是 127.0.0.0/8 四段数字；只按 `127.` 前缀放行会接受
    // `127.evil.com` / `127.0.0.1.evil.com` 这类可由攻击者解析到 127.0.0.1 的主机名
    // （DNS rebinding 绕过 Host 校验）。
    if let Some(mapped) = lowered.strip_prefix("::ffff:") {
        return is_ipv4_loopback(mapped);
    }
    is_ipv4_loopback(&lowered)
}

fn is_ipv4_loopback(host: &str) -> bool {
    let mut count = 0usize;
    for part in host.split('.') {
        count += 1;
        if count > 4 || part.is_empty() || part.len() > 3 {
            return false;
        }
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
        let Ok(octet) = part.parse::<u16>() else {
            return false;
        };
        if octet > 255 || (count == 1 && octet != 127) {
            return false;
        }
    }
    count == 4
}

/// 解析一条白名单项：单个 IP（v4 / v6）或 CIDR（`10.0.0.0/8`、`fd00::/8`）。
pub fn parse_allow_entry(entry: &str) -> Option<(std::net::IpAddr, u8)> {
    let trimmed = entry.trim();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.split_once('/') {
        Some((address, bits)) => {
            let ip: std::net::IpAddr = address.trim().parse().ok()?;
            let prefix: u8 = bits.trim().parse().ok()?;
            let max = if ip.is_ipv4() { 32 } else { 128 };
            (prefix <= max).then_some((ip, prefix))
        }
        None => {
            let ip: std::net::IpAddr = trimmed.parse().ok()?;
            let max = if ip.is_ipv4() { 32 } else { 128 };
            Some((ip, max))
        }
    }
}

/// 规范化地址：IPv4-mapped IPv6（`::ffff:127.0.0.1`）还原成 IPv4。
fn normalize_ip(ip: std::net::IpAddr) -> std::net::IpAddr {
    match ip {
        std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => std::net::IpAddr::V4(v4),
            None => std::net::IpAddr::V6(v6),
        },
        other => other,
    }
}

fn ip_matches(peer: std::net::IpAddr, network: std::net::IpAddr, prefix: u8) -> bool {
    let peer = normalize_ip(peer);
    let network = normalize_ip(network);
    match (peer, network) {
        (std::net::IpAddr::V4(a), std::net::IpAddr::V4(b)) => {
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - u32::from(prefix))
            };
            (u32::from(a) & mask) == (u32::from(b) & mask)
        }
        (std::net::IpAddr::V6(a), std::net::IpAddr::V6(b)) => {
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - u32::from(prefix))
            };
            (u128::from(a) & mask) == (u128::from(b) & mask)
        }
        _ => false,
    }
}

/// 纯判定：来源 IP 白名单。移植 magpie `allow.go` 的语义：
///
/// - 列表为空 ⇒ 不限制（老行为）；
/// - 回环地址始终放行；无连接上下文（进程内 oneshot / 测试）放行；
/// - 列表中有非法项 ⇒ 忽略该行但仍视为「已开启白名单」（拼错不会意外敞开）；
/// - 判定只看真实连接远端地址（task_local），**绝不读取 X-Forwarded-For**。
pub fn check_ip(peer: Option<std::net::IpAddr>, allow_ips: &[String]) -> Result<(), Rejection> {
    if allow_ips.iter().all(|entry| entry.trim().is_empty()) {
        return Ok(());
    }
    let Some(peer) = peer else {
        return Ok(());
    };
    let peer = normalize_ip(peer);
    if peer.is_loopback() {
        return Ok(());
    }
    for entry in allow_ips {
        if let Some((network, prefix)) = parse_allow_entry(entry) {
            if ip_matches(peer, network, prefix) {
                return Ok(());
            }
        }
    }
    Err(Rejection {
        status: StatusCode::FORBIDDEN,
        code: CODE_IP_NOT_ALLOWED,
        message: format!(
            "来源地址 {peer} 不在网关的来源 IP 白名单内，已拒绝。请在被放行的机器上访问，\
             或在网关配置的 allow_ips 中添加该地址 / 网段（如 {peer}/32）。"
        ),
    })
}

/// 守卫需要读取的状态：四个网关 state 都提供「是否允许非回环」与来源 IP 白名单。
pub trait GuardState: Clone + Send + Sync + 'static {
    fn allow_non_loopback(&self) -> impl std::future::Future<Output = bool> + Send;
    fn allow_ips(&self) -> impl std::future::Future<Output = Vec<String>> + Send {
        async { Vec::new() }
    }
}

impl GuardState for crate::state::GatewayState {
    async fn allow_non_loopback(&self) -> bool {
        self.config.read().await.allow_non_loopback
    }
    async fn allow_ips(&self) -> Vec<String> {
        self.config.read().await.allow_ips.clone()
    }
}

impl GuardState for crate::trae::TraeGatewayState {
    async fn allow_non_loopback(&self) -> bool {
        self.config.read().await.allow_non_loopback
    }
    async fn allow_ips(&self) -> Vec<String> {
        self.config.read().await.allow_ips.clone()
    }
}

impl GuardState for crate::qoder::QoderGatewayState {
    async fn allow_non_loopback(&self) -> bool {
        self.config.read().await.allow_non_loopback
    }
    async fn allow_ips(&self) -> Vec<String> {
        self.config.read().await.allow_ips.clone()
    }
}

impl GuardState for crate::unified::state::UnifiedGatewayState {
    async fn allow_non_loopback(&self) -> bool {
        self.config.read().await.allow_non_loopback
    }
    async fn allow_ips(&self) -> Vec<String> {
        self.config.read().await.allow_ips.clone()
    }
}

/// axum 中间件入口。
pub async fn guard<S: GuardState>(
    State(state): State<S>,
    request: Request,
    next: Next,
) -> Response {
    let allow_non_loopback = state.allow_non_loopback().await;
    if let Err(rejection) = check(request.headers(), allow_non_loopback) {
        return rejection.into_response();
    }
    let allow_ips = state.allow_ips().await;
    if !allow_ips.is_empty() {
        let peer = crate::socket_stats::current_peer_addr().map(|addr| addr.ip());
        if let Err(rejection) = check_ip(peer, &allow_ips) {
            return rejection.into_response();
        }
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(
                header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        map
    }

    #[test]
    fn loopback_hosts_are_accepted() {
        for host in [
            "localhost",
            "localhost:57892",
            "127.0.0.1",
            "127.0.0.1:57891",
            "127.1.2.3:9",
            "[::1]",
            "[::1]:57892",
        ] {
            assert!(host_is_loopback(host), "{host} 应视为回环");
        }
        for host in ["example.com", "10.0.0.2:57892", "", "[::2]"] {
            assert!(!host_is_loopback(host), "{host} 不应视为回环");
        }
    }

    #[test]
    fn host_prefix_does_not_bypass_dns_rebinding_check() {
        // 攻击者控制的域名可以以 127. 开头并解析到 127.0.0.1；不能只按前缀放行。
        for host in [
            "127.evil.com",
            "127.evil.com:57892",
            "127.0.0.1.evil.com:57892",
            "127.0.0.1.5",
            "127.0.0.256",
            "127.0.0",
        ] {
            assert!(!host_is_loopback(host), "{host} 不应视为回环");
            let error = check(&headers(&[("host", host)]), false)
                .expect_err("应以 DNS rebinding 拒绝");
            assert_eq!(error.code, CODE_HOST_NOT_LOOPBACK, "{host}");
        }
        assert!(host_is_loopback("[::ffff:127.0.0.1]:57892"));
    }

    #[test]
    fn browser_headers_are_rejected() {
        for (name, value) in [
            ("origin", "https://evil.example"),
            ("origin", "null"),
            ("referer", "https://evil.example/page"),
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "cors"),
        ] {
            let error = check(&headers(&[("host", "127.0.0.1:57892"), (name, value)]), false)
                .expect_err("浏览器头必须拒绝");
            assert_eq!(error.code, CODE_BROWSER_ORIGIN, "{name}: {error:?}");
            assert_eq!(error.status, StatusCode::FORBIDDEN);
        }
    }

    #[test]
    fn non_loopback_host_is_rejected_unless_allowed() {
        let map = headers(&[("host", "evil.example")]);
        let error = check(&map, false).expect_err("非回环 Host 必须拒绝");
        assert_eq!(error.code, CODE_HOST_NOT_LOOPBACK);
        assert!(check(&map, true).is_ok(), "显式允许非回环时跳过 Host 校验");
        // 即使允许非回环，浏览器来源仍拒绝。
        let browser = headers(&[("host", "evil.example"), ("origin", "https://evil.example")]);
        assert_eq!(
            check(&browser, true).expect_err("浏览器来源仍拒绝").code,
            CODE_BROWSER_ORIGIN
        );
    }

    #[test]
    fn allow_list_empty_or_loopback_or_no_peer_passes() {
        let empty: Vec<String> = vec![];
        assert!(check_ip(Some("203.0.113.9".parse().unwrap()), &empty).is_ok());
        assert!(check_ip(None, &["10.0.0.0/8".to_string()]).is_ok());
        assert!(check_ip(Some("127.0.0.1".parse().unwrap()), &["10.0.0.0/8".to_string()]).is_ok());
        assert!(check_ip(Some("::1".parse().unwrap()), &["10.0.0.0/8".to_string()]).is_ok());
    }

    #[test]
    fn allow_list_matches_exact_and_cidr_for_v4_and_v6() {
        let list = vec![
            "203.0.113.9".to_string(),
            "10.0.0.0/8".to_string(),
            "fd00::/8".to_string(),
        ];
        assert!(check_ip(Some("203.0.113.9".parse().unwrap()), &list).is_ok());
        assert!(check_ip(Some("10.20.30.40".parse().unwrap()), &list).is_ok());
        assert!(check_ip(Some("fd12::1".parse().unwrap()), &list).is_ok());
        assert!(check_ip(Some("::ffff:10.1.2.3".parse().unwrap()), &list).is_ok());
        let error = check_ip(Some("198.51.100.7".parse().unwrap()), &list)
            .expect_err("名单外地址必须拒绝");
        assert_eq!(error.code, CODE_IP_NOT_ALLOWED);
        assert_eq!(error.status, StatusCode::FORBIDDEN);
        assert!(error.message.contains("198.51.100.7"));
    }

    #[test]
    fn allow_list_typo_still_blocks_instead_of_opening_gateway() {
        // 拼错的条目被忽略，但白名单仍处于开启状态 ⇒ 陌生地址一律 403。
        let list = vec!["not-an-ip".to_string()];
        assert!(check_ip(Some("198.51.100.7".parse().unwrap()), &list).is_err());
        // 只有空白条目等同于未配置。
        let blanks = vec!["  ".to_string(), "".to_string()];
        assert!(check_ip(Some("198.51.100.7".parse().unwrap()), &blanks).is_ok());
        // 前缀越界视为非法项。
        assert!(parse_allow_entry("10.0.0.0/33").is_none());
    }

    #[test]
    fn cli_like_request_passes() {
        let map = headers(&[
            ("host", "127.0.0.1:57892"),
            ("authorization", "Bearer sk-uni-test"),
            ("content-type", "application/json"),
            ("user-agent", "curl/8.0"),
        ]);
        assert!(check(&map, false).is_ok());
        // 缺失 Host：HTTP/1.0 / 进程内直连，不按 rebinding 处理；空 Host 头仍拒绝。
        assert!(check(&HeaderMap::new(), false).is_ok());
        let empty_host = headers(&[("host", "")]);
        assert_eq!(
            check(&empty_host, false).expect_err("空 Host 必须拒绝").code,
            CODE_HOST_NOT_LOOPBACK
        );
    }
}
