//! 诊断/剖析端面的调用面守卫（Rust 等价上游 Magpie `internal/gateway/lan.go`
//! 的 `local` / `fromBrowser` / `loopbackHost` 与 `profileRefused` 组合判定）。
//!
//! 上游对齐（只读固定 SHA `1161d7fa`）：
//! - `internal/gateway/lan.go`：`local(r)` 要求连接来自回环地址、未经代理转发、
//!   未经 web 页面端口；`fromBrowser(r)` 以 `Origin` / `Sec-Fetch-Site` /
//!   `Sec-Fetch-Mode` 头存在或 `Mozilla/` UA 前缀判定；
//! - `internal/gateway/heap.go` / `cpu.go` / `goroutines.go` / `restart.go`：
//!   `profileRefused` / `restartRefused` 三件套 = 本机回环 + 非浏览器标记 + 回环 Host。
//!
//! 本模块只做纯逻辑判定，不绑定任何 HTTP server；宿主层把请求描述成
//! [`CallerContext`] 传入即可。

use std::net::IpAddr;

/// 上游识别的容器运行时宿主名（`host.docker.internal` 等），这些 Host 名与
/// 回环 IP 一样视为「本机」。取自 `internal/gateway/lan.go` `containerHostNames`。
const CONTAINER_HOST_NAMES: &[&str] = &[
    "host.docker.internal",
    "gateway.docker.internal",
    "host.containers.internal",
    "host.orb.internal",
    "docker.for.mac.localhost",
];

/// 一次诊断/剖析请求的调用面描述（宿主层从连接与请求头填充）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallerContext {
    /// 对端地址；`None` 表示无法取得（按非本机处理，fail-closed）。
    pub remote_addr: Option<IpAddr>,
    /// 是否带代理/隧道转发头（`Forwarded` / `X-Forwarded-For` / `Cf-Connecting-IP`
    /// 等）。上游 `proxied(r)` 命中即不算本机。
    pub via_proxy: bool,
    /// `Host` 头原值（可带端口）。
    pub host: String,
    /// `Origin` 头（浏览器页面标记）。
    pub origin: Option<String>,
    /// `Sec-Fetch-Site` 头。
    pub sec_fetch_site: Option<String>,
    /// `Sec-Fetch-Mode` 头。
    pub sec_fetch_mode: Option<String>,
    /// `User-Agent` 头。
    pub user_agent: Option<String>,
}

/// 去掉 Host 的端口与方括号，小写归一。
fn normalize_host(host: &str) -> String {
    let trimmed = host.trim_matches('[').trim_matches(']');
    let without_port = match trimmed.rsplit_once(':') {
        Some((h, _)) => h,
        None => trimmed,
    };
    without_port
        .trim_matches('[')
        .trim_matches(']')
        .to_ascii_lowercase()
        .trim_end_matches('.')
        .to_string()
}

/// Host 名是否指向本机（localhost / 回环 IP / 容器宿主名）。
///
/// 等价上游 `ownHost`（`lan.go`）：注意 `*.localhost` 子域名不算本机（Safari/WebKit
/// DNS 重绑定风险，#2256），这里不做后缀匹配。
pub fn is_loopback_host(host: &str) -> bool {
    let h = normalize_host(host);
    if h.is_empty() {
        return false;
    }
    if h == "localhost" || CONTAINER_HOST_NAMES.contains(&h.as_str()) {
        return true;
    }
    match h.parse::<IpAddr>() {
        Ok(ip) => ip.is_loopback(),
        Err(_) => false,
    }
}

/// 连接是否来自本机：回环地址 + 未走代理（等价上游 `local(r)`）。
pub fn is_local(c: &CallerContext) -> bool {
    match c.remote_addr {
        Some(ip) => ip.is_loopback() && !c.via_proxy,
        None => false,
    }
}

/// 请求是否携带浏览器标记（等价上游 `fromBrowser(r)`）。
pub fn from_browser(c: &CallerContext) -> bool {
    c.origin.as_ref().map(|v| !v.is_empty()).unwrap_or(false)
        || c.sec_fetch_site.as_ref().map(|v| !v.is_empty()).unwrap_or(false)
        || c.sec_fetch_mode.as_ref().map(|v| !v.is_empty()).unwrap_or(false)
        || c.user_agent.as_ref().map(|v| v.starts_with("Mozilla/")).unwrap_or(false)
}

/// 诊断/剖析/重启端面的统一放行判定。返回 `Err(reason)` 时宿主层应回 403，
/// `reason` 即上游风格的拒绝文案；`Ok(())` 表示放行。
///
/// 等价上游 `profileRefused(r, what, cmd)`：
/// 1. 非本机回环 → 拒绝；
/// 2. 携带浏览器标记 → 拒绝；
/// 3. Host 不是本机/回环名 → 拒绝。
pub fn diagnose_profile_allowed(c: &CallerContext, what: &str, cmd: &str) -> Result<(), String> {
    if !is_local(c) {
        return Err(format!(
            "magpie hands its {what} only to a program on this computer, over loopback: run {cmd} there"
        ));
    }
    if from_browser(c) {
        return Err(format!(
            "magpie doesn't hand its {what} to a web page: run {cmd} in a terminal"
        ));
    }
    if !is_loopback_host(&c.host) {
        return Err(format!(
            "magpie hands its {what} only to a call to localhost or a loopback address, not {host}: run {cmd}",
            host = c.host
        ));
    }
    Ok(())
}

/// 重启端面的拒绝判定（等价上游 `restartRefused`，文案与 `heapRefused` 同源）。
pub fn restart_allowed(c: &CallerContext) -> Result<(), String> {
    diagnose_profile_allowed(c, "gateway to update", "magpie update")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn loopback_caller() -> CallerContext {
        CallerContext {
            remote_addr: Some(Ipv4Addr::LOCALHOST.into()),
            via_proxy: false,
            host: "127.0.0.1:3425".to_string(),
            origin: None,
            sec_fetch_site: None,
            sec_fetch_mode: None,
            user_agent: Some("magpie-agent/1.0".to_string()),
        }
    }

    #[test]
    fn loopback_host_recognizes_localhost_and_ips() {
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("localhost:3425"));
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("[::1]:3425"));
        assert!(is_loopback_host("host.docker.internal"));
    }

    #[test]
    fn loopback_host_rejects_lan_and_subdomain() {
        assert!(!is_loopback_host("10.42.0.7"));
        assert!(!is_loopback_host("magpie.local"));
        assert!(!is_loopback_host("app.localhost"));
        assert!(!is_loopback_host(""));
    }

    #[test]
    fn local_callers_pass_plain_agent() {
        let c = loopback_caller();
        assert!(is_local(&c));
        assert!(!from_browser(&c));
        assert!(diagnose_profile_allowed(&c, "heap profile", "magpie heap").is_ok());
    }

    #[test]
    fn remote_lan_address_is_refused() {
        let mut c = loopback_caller();
        c.remote_addr = Some(Ipv4Addr::new(10, 42, 0, 7).into());
        let err = diagnose_profile_allowed(&c, "heap profile", "magpie heap").unwrap_err();
        assert!(err.contains("only to a program on this computer"));
    }

    #[test]
    fn browser_origin_is_refused() {
        let mut c = loopback_caller();
        c.origin = Some("https://example.com".to_string());
        let err = diagnose_profile_allowed(&c, "CPU profile", "magpie cpu").unwrap_err();
        assert!(err.contains("web page"));
    }

    #[test]
    fn browser_sec_fetch_marks_and_ua_refused() {
        let mut c = loopback_caller();
        c.sec_fetch_site = Some("same-origin".to_string());
        assert!(from_browser(&c));
        let mut c2 = loopback_caller();
        c2.user_agent = Some("Mozilla/5.0 (Windows NT 10.0)".to_string());
        assert!(from_browser(&c2));
    }

    #[test]
    fn non_loopback_host_is_refused() {
        let mut c = loopback_caller();
        c.host = "10.42.0.7:3425".to_string();
        let err = diagnose_profile_allowed(&c, "goroutine dump", "magpie goroutines").unwrap_err();
        assert!(err.contains("not 10.42.0.7:3425"));
    }

    #[test]
    fn proxy_forwarded_loopback_is_not_local() {
        let mut c = loopback_caller();
        c.via_proxy = true;
        assert!(!is_local(&c));
        assert!(restart_allowed(&c).is_err());
    }

    #[test]
    fn missing_remote_addr_fails_closed() {
        let mut c = loopback_caller();
        c.remote_addr = None;
        assert!(!is_local(&c));
        assert!(diagnose_profile_allowed(&c, "heap profile", "magpie heap").is_err());
    }
}
