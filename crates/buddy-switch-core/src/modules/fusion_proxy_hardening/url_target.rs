//! 出站目标 URL 解析与 SSRF 守卫（CC-PRX-29 出站回环/私网/元数据拦截 + COMP-15 复用）。
//!
//! 规则对齐上游两份基准：
//! - Magpie `1161d7fa` `internal/gateway/image_fetch_guard.go` + `internal/netguard/netguard.go`：
//!   公网才放行；回环/RFC1918/链路本地（云元数据）/CGNAT/组播/未指定/保留段拒绝；
//!   DNS 解析出的**每个**地址都必须通过（防 rebinding）；`fetchPrivate` 命名主机/CIDR
//!   作为显式放行白名单；最多 5 跳重定向，每跳重新过同一守卫。
//! - cc-switch `c4c6674d` `src-tauri/src/proxy/upstream_guard.rs` / `http_client.rs`：
//!   仅 http/https scheme；回环别名（`localhost`、`*.localhost`、`127.x`、`::1`、
//!   `::ffff:127.0.0.1`）统一识别；错误信息不得泄露 URL 内的 userinfo/query 密钥。
//!
//! 本 crate 无 `url` / `regex` 依赖，URL 为手写解析。

use std::fmt;

use super::ip::{classify, parse_host_literal, AddressClass, ParsedIp};

/// 跟随重定向的最大跳数（对齐 Magpie `imageRedirects = 5`）。
pub const MAX_REDIRECTS: usize = 5;

/// 允许的出站 scheme。
pub const ALLOWED_SCHEMES: [&str; 2] = ["http", "https"];

/// 解析后的目标 URL（不含凭证明文暴露在 Debug 之外的字段；userinfo 单独标记）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    pub scheme: String,
    /// URL 中是否带 userinfo（`http://user:pass@host`）。
    pub has_userinfo: bool,
    pub host: String,
    pub port: Option<u16>,
    pub path: String,
    pub raw_query: String,
}

/// v4 CIDR 显式放行段（对齐 Magpie `fetchPrivate` 的 CIDR 条目）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CidrV4 {
    pub net: [u8; 4],
    pub prefix: u8,
}

impl CidrV4 {
    pub fn contains(&self, addr: &[u8; 4]) -> bool {
        let prefix = self.prefix.min(32);
        if prefix == 0 {
            return true;
        }
        let mask = (!0u32).checked_shl(32 - prefix as u32).unwrap_or(0);
        let net = u32::from_be_bytes(self.net) & mask;
        let v = u32::from_be_bytes(*addr) & mask;
        net == v
    }
}

/// SSRF 守卫策略。默认保守：回环/私网/链路本地/组播全部拒绝，仅显式白名单放行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardPolicy {
    pub allow_loopback: bool,
    pub allow_private: bool,
    pub allow_link_local: bool,
    pub allow_multicast: bool,
    /// 显式放行主机名（小写，`name` 或 `name:port`，对齐 `fetchAllow.hosts`）。
    pub allow_hosts: Vec<String>,
    /// 显式放行 v4 CIDR。
    pub allow_v4_nets: Vec<CidrV4>,
    /// 一律拒绝的主机名（小写，含子串精确匹配）。
    pub deny_hosts: Vec<String>,
}

impl Default for GuardPolicy {
    fn default() -> Self {
        Self {
            allow_loopback: false,
            allow_private: false,
            allow_link_local: false,
            allow_multicast: false,
            allow_hosts: Vec::new(),
            allow_v4_nets: Vec::new(),
            deny_hosts: Vec::new(),
        }
    }
}

impl GuardPolicy {
    /// 保守默认：仅公网出站（Magpie `publicTransport` 默认形态）。
    pub fn public_only() -> Self {
        Self::default()
    }

    /// 允许回环（本机代理自身/本机推理服务场景），其余仍保守。
    pub fn with_loopback_allowed(mut self) -> Self {
        self.allow_loopback = true;
        self
    }
}

/// DNS 解析扩展点。测试注入静态解析器；宿主接线时接系统 resolver。
pub trait DnsResolver {
    fn resolve(&self, host: &str) -> Result<Vec<ParsedIp>, ResolveError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveError {
    pub message: String,
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "dns resolve failed: {}", self.message)
    }
}

/// 守卫失败原因分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardErrorKind {
    InvalidUrl,
    BadScheme,
    MissingHost,
    EmbeddedCredentials,
    BadPort,
    BlockedAddress,
    BlockedHost,
    ResolveFailed,
    NoAllowedAddress,
    RedirectTooMany,
}

/// 守卫错误。`Display` 不包含原始 URL（userinfo/query 可能带密钥，对齐 cc-switch
/// `reject_self_forwarding` 的保密纪律）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardError {
    pub kind: GuardErrorKind,
    pub message: String,
}

impl GuardError {
    pub fn new(kind: GuardErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl fmt::Display for GuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for GuardError {}

/// 通过守卫后的出站目标（记录首个被允许的地址，供连接钉住防 rebinding）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedTarget {
    pub scheme: String,
    pub host: String,
    pub port: Option<u16>,
    pub pinned: Option<ParsedIp>,
    pub address_class: AddressClass,
}

/// 解析手写 URL。不做策略判定，只做结构解析。
pub fn parse_url(raw: &str) -> Result<ParsedUrl, GuardError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(GuardError::new(GuardErrorKind::InvalidUrl, "empty URL"));
    }
    let (scheme, rest) = match raw.split_once("://") {
        Some((s, r)) => (s.to_ascii_lowercase(), r),
        None => {
            return Err(GuardError::new(
                GuardErrorKind::InvalidUrl,
                "URL has no scheme separator",
            ))
        }
    };
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
    {
        return Err(GuardError::new(GuardErrorKind::BadScheme, "invalid scheme"));
    }
    //  authority 与 path/query 的分界：第一个 /、?、#。
    let authority_end = rest
        .find(['/', '?', '#'])
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let after = &rest[authority_end..];
    let (path, raw_query) = match after.find('?') {
        Some(q) => (after[..q].to_string(), after[q + 1..].to_string()),
        None => (after.to_string(), String::new()),
    };

    let (has_userinfo, host_port) = match authority.rsplit_once('@') {
        Some((userinfo, host_port)) => {
            if userinfo.is_empty() {
                return Err(GuardError::new(
                    GuardErrorKind::InvalidUrl,
                    "malformed userinfo",
                ));
            }
            (true, host_port)
        }
        None => (false, authority),
    };

    let (host, port) = split_host_port(host_port)?;
    Ok(ParsedUrl {
        scheme,
        has_userinfo,
        host,
        port,
        path,
        raw_query,
    })
}

fn split_host_port(host_port: &str) -> Result<(String, Option<u16>), GuardError> {
    let host_port = host_port.trim();
    if host_port.is_empty() {
        return Ok(("".to_string(), None));
    }
    if let Some(bracketed) = host_port.strip_prefix('[') {
        let close = bracketed.find(']').ok_or_else(|| {
            GuardError::new(GuardErrorKind::InvalidUrl, "unclosed IPv6 bracket")
        })?;
        let host = bracketed[..close].to_string();
        let tail = &bracketed[close + 1..];
        let port = match tail.strip_prefix(':') {
            Some(p) => Some(parse_port(p)?),
            None if tail.is_empty() => None,
            _ => return Err(GuardError::new(GuardErrorKind::InvalidUrl, "bad IPv6 port")),
        };
        return Ok((host, port));
    }
    // 裸 IPv6（含 ':'）不允许不带括号。
    if host_port.matches(':').count() > 1 {
        return Err(GuardError::new(
            GuardErrorKind::InvalidUrl,
            "IPv6 host must be bracketed",
        ));
    }
    match host_port.split_once(':') {
        Some((h, p)) => Ok((h.to_string(), Some(parse_port(p)?))),
        None => Ok((host_port.to_string(), None)),
    }
}

fn parse_port(p: &str) -> Result<u16, GuardError> {
    let p = p.trim();
    let n: u16 = p
        .parse()
        .map_err(|_| GuardError::new(GuardErrorKind::BadPort, "port not a number"))?;
    Ok(n)
}

fn host_in_list(list: &[String], host: &str, port: Option<u16>) -> bool {
    let host = host.to_ascii_lowercase();
    let port_s = port.map(|p| p.to_string()).unwrap_or_default();
    list.iter().any(|entry| {
        let e = entry.to_ascii_lowercase();
        e == host || (!port_s.is_empty() && e == format!("{host}:{port_s}"))
    })
}

fn class_allowed(class: AddressClass, policy: &GuardPolicy) -> bool {
    match class {
        AddressClass::Public => true,
        AddressClass::Loopback => policy.allow_loopback,
        AddressClass::Private => policy.allow_private,
        AddressClass::LinkLocal => policy.allow_link_local,
        AddressClass::Multicast => policy.allow_multicast,
        AddressClass::Unspecified | AddressClass::Cgnat | AddressClass::ReservedSpecial => false,
    }
}

fn ip_allowed(ip: &ParsedIp, policy: &GuardPolicy) -> bool {
    let class = classify(ip);
    if class_allowed(class, policy) {
        return true;
    }
    if let Some(v4) = ip.as_v4_mapped() {
        return policy.allow_v4_nets.iter().any(|c| c.contains(&v4));
    }
    false
}

/// 校验单个出站目标。
pub fn validate_target(
    raw: &str,
    resolver: &dyn DnsResolver,
    policy: &GuardPolicy,
) -> Result<ValidatedTarget, GuardError> {
    let url = parse_url(raw)?;
    if !ALLOWED_SCHEMES.contains(&url.scheme.as_str()) {
        return Err(GuardError::new(
            GuardErrorKind::BadScheme,
            format!("scheme {} is not http/https", url.scheme),
        ));
    }
    if url.host.is_empty() {
        return Err(GuardError::new(GuardErrorKind::MissingHost, "URL names no host"));
    }
    if url.has_userinfo {
        return Err(GuardError::new(
            GuardErrorKind::EmbeddedCredentials,
            "URL must not embed userinfo credentials",
        ));
    }
    if let Some(port) = url.port {
        if port == 0 {
            return Err(GuardError::new(
                GuardErrorKind::BadPort,
                "port 0 is not a valid outbound port",
            ));
        }
    }
    if host_in_list(&policy.deny_hosts, &url.host, url.port) {
        return Err(GuardError::new(
            GuardErrorKind::BlockedHost,
            "host is on the deny list",
        ));
    }

    if let Some(literal) = parse_host_literal(&url.host) {
        if !ip_allowed(&literal, policy) {
            return Err(GuardError::new(
                GuardErrorKind::BlockedAddress,
                format!("target address is {:?}, not allowed by policy", classify(&literal)),
            ));
        }
        return Ok(ValidatedTarget {
            scheme: url.scheme,
            host: url.host,
            port: url.port,
            pinned: Some(literal),
            address_class: classify(&literal),
        });
    }

    // 显式命名白名单（fetchAllow.hosts）：命中即放行，不解析其地址。
    if host_in_list(&policy.allow_hosts, &url.host, url.port) {
        return Ok(ValidatedTarget {
            scheme: url.scheme,
            host: url.host,
            port: url.port,
            pinned: None,
            address_class: AddressClass::Public,
        });
    }

    let addrs = resolver
        .resolve(&url.host)
        .map_err(|e| GuardError::new(GuardErrorKind::ResolveFailed, e.to_string()))?;
    if addrs.is_empty() {
        return Err(GuardError::new(
            GuardErrorKind::NoAllowedAddress,
            "host resolves to no address",
        ));
    }
    let mut first_allowed: Option<ParsedIp> = None;
    for ip in &addrs {
        if !ip_allowed(ip, policy) {
            return Err(GuardError::new(
                GuardErrorKind::BlockedAddress,
                format!("resolved address {:?} is {:?}, not allowed by policy", ip, classify(ip)),
            ));
        }
        if first_allowed.is_none() {
            first_allowed = Some(*ip);
        }
    }
    let pinned = first_allowed.expect("non-empty");
    Ok(ValidatedTarget {
        scheme: url.scheme,
        host: url.host,
        port: url.port,
        pinned: Some(pinned),
        address_class: classify(&pinned),
    })
}

/// 校验重定向链：每跳重新过守卫，跳数上限 `MAX_REDIRECTS`。
pub fn validate_redirect_chain(
    hops: &[&str],
    resolver: &dyn DnsResolver,
    policy: &GuardPolicy,
) -> Result<(), GuardError> {
    if hops.len() > MAX_REDIRECTS {
        return Err(GuardError::new(
            GuardErrorKind::RedirectTooMany,
            format!("redirect chain exceeds {MAX_REDIRECTS} hops"),
        ));
    }
    for hop in hops {
        validate_target(hop, resolver, policy)?;
    }
    Ok(())
}

/// 静态解析器测试夹具。
pub struct StaticResolver {
    pub answers: Vec<(String, Vec<ParsedIp>)>,
    pub fail: bool,
}

impl DnsResolver for StaticResolver {
    fn resolve(&self, host: &str) -> Result<Vec<ParsedIp>, ResolveError> {
        if self.fail {
            return Err(ResolveError {
                message: "synthetic resolver failure".to_string(),
            });
        }
        let host = host.to_ascii_lowercase();
        for (h, addrs) in &self.answers {
            if h.to_ascii_lowercase() == host {
                return Ok(addrs.clone());
            }
        }
        Ok(Vec::new())
    }
}
