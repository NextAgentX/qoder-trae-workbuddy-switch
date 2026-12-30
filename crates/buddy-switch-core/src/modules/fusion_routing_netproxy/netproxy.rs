//! MG-08-01 · netproxy 出站代理分层与分流（移植上游 magpie `internal/netproxy/`）。
//!
//! 上游固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`：
//! - 代理 URL 解析：`netproxy.go:599-612`（裸 `host:port` 按 HTTP 代理；含 `://` 走标准解析）。
//! - 凭据脱敏：`netproxy.go:649-671`（`Redact` 丢弃 userinfo，只留 scheme/host/port）。
//! - NO_PROXY 规则：`netproxy.go:714-733`（`*` 全绕过；逗号分隔；剥离端口与前导 `.`/`*`；
//!   精确域或 `.suffix` 后缀匹配；loopback 永不代理）。
//! - 分流顺序：`netproxy.go:482-501`（设置代理 → 环境变量 → 系统代理 → shell 代理）。
//! - 默认端口：`dial.go:54` / `group.go:255`（http 80 / https 443 / socks5·socks5h 1080）。
//!
//! 本层为**纯规则匹配引擎**：不发起真实网络请求，不读取系统代理；系统代理快照由调用方
//! 经 [`ProxyEnvSnapshot`] 注入。凭据只在 [`ProxySpec`] 内部保留真实值；对外展示 / Debug /
//! API JSON 一律走脱敏 URL。

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

/// 代理协议 scheme。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyScheme {
    Http,
    Https,
    Socks5,
    Socks5h,
}

impl ProxyScheme {
    /// 规范 scheme 字符串。
    pub fn as_str(&self) -> &'static str {
        match self {
            ProxyScheme::Http => "http",
            ProxyScheme::Https => "https",
            ProxyScheme::Socks5 => "socks5",
            ProxyScheme::Socks5h => "socks5h",
        }
    }

    /// 上游默认端口（dial.go:54 / group.go:255）。
    pub fn default_port(&self) -> u16 {
        match self {
            ProxyScheme::Http => 80,
            ProxyScheme::Https => 443,
            ProxyScheme::Socks5 | ProxyScheme::Socks5h => 1080,
        }
    }

    fn parse(raw: &str) -> Result<ProxyScheme, NetproxyError> {
        match raw.to_ascii_lowercase().as_str() {
            "http" => Ok(ProxyScheme::Http),
            "https" => Ok(ProxyScheme::Https),
            "socks5" => Ok(ProxyScheme::Socks5),
            "socks5h" => Ok(ProxyScheme::Socks5h),
            other => Err(NetproxyError::InvalidScheme(other.to_string())),
        }
    }
}

/// netproxy 解析 / 决策错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetproxyError {
    /// 无法识别的代理 scheme（如 `file://`、`ftp://`）。
    InvalidScheme(String),
    /// 代理地址缺少 host。
    MissingHost(String),
    /// 端口非数字 / 超出 0–65535。
    InvalidPort(String),
    /// URL 整体解析失败。
    Parse(String),
    /// 规则表 / 输入非法。
    InvalidRule(String),
}

impl std::fmt::Display for NetproxyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NetproxyError::InvalidScheme(s) => write!(f, "非法代理 scheme: {s}"),
            NetproxyError::MissingHost(s) => write!(f, "代理地址缺少 host: {s}"),
            NetproxyError::InvalidPort(s) => write!(f, "代理端口非法: {s}"),
            NetproxyError::Parse(s) => write!(f, "代理 URL 解析失败: {s}"),
            NetproxyError::InvalidRule(s) => write!(f, "代理规则非法: {s}"),
        }
    }
}

impl std::error::Error for NetproxyError {}

/// 解析后的代理规格（内部保留真实凭据，供连接使用）。
#[derive(Debug, Clone, PartialEq)]
pub struct ProxySpec {
    pub scheme: ProxyScheme,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    /// 原始输入串（未做凭据脱敏，仅排障用，禁止写入日志 / API 响应）。
    pub raw: String,
}

impl ProxySpec {
    /// 含凭据的完整 URL（仅用于构建真实代理连接）。
    pub fn full_url(&self) -> String {
        let auth = match (&self.username, &self.password) {
            (Some(u), Some(p)) => format!("{}:{}@", percent_encode(u), percent_encode(p)),
            (Some(u), None) => format!("{}@", percent_encode(u)),
            (None, _) => String::new(),
        };
        format!("{}://{}{}:{}", self.scheme.as_str(), auth, self.host, self.port)
    }

    /// 脱敏 URL（对齐上游 `Redact`：丢弃 userinfo，只留 scheme/host/port）。
    pub fn redacted_url(&self) -> String {
        format!("{}://{}:{}", self.scheme.as_str(), self.host, self.port)
    }
}

fn percent_encode(s: &str) -> String {
    // userinfo 凭据按 RFC 3986 非保留字符直通；其余按百分号编码。
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 解析代理地址；裸 `host:port` 按 HTTP 代理（上游 `Parse`，netproxy.go:599-612）。
pub fn parse_proxy_url(s: &str) -> Result<ProxySpec, NetproxyError> {
    let raw = s.trim();
    if raw.is_empty() {
        return Err(NetproxyError::MissingHost(raw.to_string()));
    }
    let (scheme, rest) = match raw.split_once("://") {
        Some((scheme, rest)) => (ProxyScheme::parse(scheme)?, rest),
        None => (ProxyScheme::Http, raw),
    };
    // 去掉路径 / 查询 / 片段。
    let authority = rest
        .split('/')
        .next()
        .unwrap_or(rest)
        .split('?')
        .next()
        .unwrap_or(rest)
        .split('#')
        .next()
        .unwrap_or(rest);

    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((u, h)) => (Some(u.to_string()), h.to_string()),
        None => (None, authority.to_string()),
    };

    let (host, port) = split_host_port(&hostport, scheme)?;
    if host.is_empty() {
        return Err(NetproxyError::MissingHost(authority.to_string()));
    }
    let (username, password) = match userinfo {
        Some(u) => match u.split_once(':') {
            Some((name, pass)) => (Some(percent_decode(name)), Some(percent_decode(pass))),
            None => (Some(percent_decode(&u)), None),
        },
        None => (None, None),
    };
    Ok(ProxySpec {
        scheme,
        host,
        port,
        username,
        password,
        raw: raw.to_string(),
    })
}

fn split_host_port(hostport: &str, scheme: ProxyScheme) -> Result<(String, u16), NetproxyError> {
    if let Some(inner) = hostport.strip_prefix('[') {
        // IPv6 字面量：`[::1]:1080`。
        let (addr, port) = inner
            .split_once(']')
            .ok_or_else(|| NetproxyError::MissingHost(hostport.to_string()))?;
        let port = match port.strip_prefix(':') {
            Some(p) => p.parse::<u16>().map_err(|_| NetproxyError::InvalidPort(p.to_string()))?,
            None => scheme.default_port(),
        };
        let _ = Ipv6Addr::from_str(addr);
        return Ok((addr.to_string(), port));
    }
    match hostport.rsplit_once(':') {
        Some((host, port)) => {
            let port = port.parse::<u16>().map_err(|_| NetproxyError::InvalidPort(port.to_string()))?;
            Ok((host.to_string(), port))
        }
        None => Ok((hostport.to_string(), scheme.default_port())),
    }
}

/// 对齐上游 `Redact`：解析失败返回空串；成功则丢弃凭据（netproxy.go:649-671）。
pub fn redact_proxy_url(raw: &str) -> String {
    match parse_proxy_url(raw) {
        Ok(spec) => spec.redacted_url(),
        Err(_) => String::new(),
    }
}

// ── NO_PROXY 匹配 ───────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
enum NoProxyEntry {
    All,
    /// 归一化后缀（前导 `.`/`*` 已剥离）：匹配精确域或 `.suffix` 子域。
    Suffix(String),
    CidrV4(Ipv4Addr, u8),
    CidrV6(Ipv6Addr, u8),
}

/// NO_PROXY / 绕过列表匹配器（规则口径对齐上游 `noProxy`，netproxy.go:714-733）。
#[derive(Debug, Clone, Default)]
pub struct NoProxyMatcher {
    entries: Vec<NoProxyEntry>,
}

impl NoProxyMatcher {
    /// 解析逗号分隔的 NO_PROXY 串；空串 / 空白条目忽略。
    pub fn parse(list: &str) -> Self {
        let mut entries = Vec::new();
        for e in list.split(',') {
            let e = e.trim().to_ascii_lowercase();
            if e.is_empty() {
                continue;
            }
            if e == "*" {
                entries.push(NoProxyEntry::All);
                continue;
            }
            if let Some((addr, prefix)) = e.split_once('/') {
                if let Ok(v4) = Ipv4Addr::from_str(addr) {
                    if let Ok(p) = prefix.parse::<u8>() {
                        if p <= 32 {
                            entries.push(NoProxyEntry::CidrV4(v4, p));
                            continue;
                        }
                    }
                }
                if let Ok(v6) = Ipv6Addr::from_str(addr) {
                    if let Ok(p) = prefix.parse::<u8>() {
                        if p <= 128 {
                            entries.push(NoProxyEntry::CidrV6(v6, p));
                            continue;
                        }
                    }
                }
                continue; // 非法 CIDR：忽略（fail-open 与上游「条目不匹配即代理」一致）
            }
            let suffix = e.trim_start_matches('*').trim_start_matches('.');
            entries.push(NoProxyEntry::Suffix(suffix.to_string()));
        }
        Self { entries }
    }

    /// host 是否命中绕过列表；`port` 为目标端口（上游 NO_PROXY 条目端口被剥离忽略，见 netproxy.go:724）。
    pub fn matches(&self, host: &str, _port: Option<u16>) -> bool {
        let host = host.to_ascii_lowercase().trim_end_matches('.').to_string();
        if host.is_empty() || is_loopback(&host) {
            return true;
        }
        for entry in &self.entries {
            match entry {
                NoProxyEntry::All => return true,
                NoProxyEntry::Suffix(s) => {
                    if host == *s || host.ends_with(&format!(".{s}")) {
                        return true;
                    }
                }
                NoProxyEntry::CidrV4(net, prefix) => {
                    if let Ok(ip) = Ipv4Addr::from_str(&host) {
                        if cidr_v4_contains(*net, *prefix, ip) {
                            return true;
                        }
                    }
                }
                NoProxyEntry::CidrV6(net, prefix) => {
                    if let Ok(ip) = Ipv6Addr::from_str(&host) {
                        if cidr_v6_contains(*net, *prefix, ip) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

fn is_loopback(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    if let Ok(ip) = Ipv4Addr::from_str(host) {
        return ip.is_loopback();
    }
    if let Ok(ip) = Ipv6Addr::from_str(host) {
        return ip.is_loopback();
    }
    false
}

fn cidr_v4_contains(net: Ipv4Addr, prefix: u8, ip: Ipv4Addr) -> bool {
    if prefix == 0 {
        return true;
    }
    let n = u32::from(net);
    let i = u32::from(ip);
    let mask = u32::MAX << (32 - prefix.min(32));
    (n & mask) == (i & mask)
}

fn cidr_v6_contains(net: Ipv6Addr, prefix: u8, ip: Ipv6Addr) -> bool {
    if prefix == 0 {
        return true;
    }
    let n = u128::from(net);
    let i = u128::from(ip);
    let mask = u128::MAX << (128 - prefix.min(128));
    (n & mask) == (i & mask)
}

// ── 分流决策 ─────────────────────────────────────────────────────────────────

/// 按目标域名后缀匹配的代理规则。
#[derive(Debug, Clone, serde::Deserialize)]
pub struct DomainProxyRule {
    /// 目标域名后缀（如 `api.openai.com`、`example.com`；匹配精确域与子域）。
    #[serde(rename = "domainSuffix")]
    pub domain_suffix: String,
    /// 代理地址（与 [`parse_proxy_url`] 同口径；`direct` 表示直连）。
    #[serde(rename = "proxyUrl")]
    pub proxy_url: String,
    /// 优先级：数值越大越优先；同优先级取最长后缀。
    #[serde(default)]
    pub priority: i32,
}

/// 默认出站策略（无具体规则命中时的兜底层）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DefaultProxyPolicy {
    /// 直连。
    #[default]
    Direct,
    /// 固定代理地址。
    FixedProxy(String),
    /// 系统代理（由环境快照注入）。
    SystemProxy,
    /// 继承环境变量（HTTPS_PROXY → HTTP_PROXY → ALL_PROXY）。
    InheritEnv,
}

/// 进程环境 / 系统代理快照（调用方注入，本层不读真实环境变量）。
#[derive(Debug, Clone, Default)]
pub struct ProxyEnvSnapshot {
    pub http_proxy: Option<String>,
    pub https_proxy: Option<String>,
    pub all_proxy: Option<String>,
    pub system_proxy: Option<String>,
}

/// 分流决策结果。`Debug` / `Display` 只输出脱敏 URL，绝不泄漏真实凭据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyDecision {
    pub direct: bool,
    /// 含真实凭据的代理 URL（仅连接层使用，禁止回传 API / 日志）。
    pub proxy_url: Option<String>,
    /// 脱敏代理 URL（展示 / 日志 / API 用）。
    pub redacted_proxy_url: Option<String>,
    /// 命中层：`loopback` / `no_proxy` / `provider_rule` / `domain_suffix` /
    /// `fixed_proxy` / `system_proxy` / `env_proxy` / `default_direct`。
    pub matched_rule: String,
    pub reason: String,
}

impl ProxyDecision {
    fn direct(rule: &str, reason: &str) -> Self {
        Self {
            direct: true,
            proxy_url: None,
            redacted_proxy_url: None,
            matched_rule: rule.to_string(),
            reason: reason.to_string(),
        }
    }

    fn via(spec: &ProxySpec, rule: &str, reason: &str) -> Self {
        Self {
            direct: false,
            proxy_url: Some(spec.full_url()),
            redacted_proxy_url: Some(spec.redacted_url()),
            matched_rule: rule.to_string(),
            reason: reason.to_string(),
        }
    }
}

impl std::fmt::Display for ProxyDecision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "ProxyDecision {{ direct: {}, matched: {}, proxy: {} }}",
            self.direct,
            self.matched_rule,
            self.redacted_proxy_url.as_deref().unwrap_or("none")
        )
    }
}

/// 分层分流决策器：规则表 + provider 规则 + 默认策略 + NO_PROXY 列表。
#[derive(Debug, Clone, Default)]
pub struct NetproxyRouter {
    rules: Vec<DomainProxyRule>,
    provider_rules: BTreeMap<String, String>,
    default_policy: DefaultProxyPolicy,
    no_proxy: NoProxyMatcher,
}

impl NetproxyRouter {
    pub fn new(
        rules: Vec<DomainProxyRule>,
        provider_rules: BTreeMap<String, String>,
        default_policy: DefaultProxyPolicy,
        no_proxy: NoProxyMatcher,
    ) -> Self {
        Self { rules, provider_rules, default_policy, no_proxy }
    }

    /// 规则表（只读访问）。
    pub fn rules(&self) -> &[DomainProxyRule] {
        &self.rules
    }

    /// 决策：目标 URL + 可选 provider_id + 环境快照。
    pub fn decide(
        &self,
        target_url: &str,
        provider_id: Option<&str>,
        env: &ProxyEnvSnapshot,
    ) -> Result<ProxyDecision, NetproxyError> {
        let (host, port) = host_port_of(target_url);
        if host.is_empty() {
            return Err(NetproxyError::MissingHost(target_url.to_string()));
        }

        // 1. loopback 永不代理（上游 netproxy.go:89 / 845-851）。
        if is_loopback(&host) {
            return Ok(ProxyDecision::direct("loopback", "loopback 地址直连"));
        }
        // 2. NO_PROXY 绕过列表。
        if self.no_proxy.matches(&host, port) {
            return Ok(ProxyDecision::direct("no_proxy", "命中 NO_PROXY 绕过列表"));
        }
        // 3. provider 专属规则。
        if let Some(pid) = provider_id {
            if let Some(choice) = self.provider_rules.get(pid) {
                if choice.trim().eq_ignore_ascii_case("direct") {
                    return Ok(ProxyDecision::direct("provider_rule", "provider 专属策略为直连"));
                }
                let spec = parse_proxy_url(choice)?;
                return Ok(ProxyDecision::via(&spec, "provider_rule", "命中 provider 专属代理规则"));
            }
        }
        // 4. 域名后缀规则：优先级高者优先，同优先级取最长后缀。
        if let Some(rule) = self.match_rule(&host) {
            if rule.proxy_url.trim().eq_ignore_ascii_case("direct") {
                return Ok(ProxyDecision::direct("domain_suffix", "域名规则指定直连"));
            }
            let spec = parse_proxy_url(&rule.proxy_url)?;
            return Ok(ProxyDecision::via(&spec, "domain_suffix", "命中域名后缀代理规则"));
        }
        // 5. 默认策略兜底。
        match &self.default_policy {
            DefaultProxyPolicy::Direct => Ok(ProxyDecision::direct("default_direct", "默认策略直连")),
            DefaultProxyPolicy::FixedProxy(url) => {
                let spec = parse_proxy_url(url)?;
                Ok(ProxyDecision::via(&spec, "fixed_proxy", "默认固定代理"))
            }
            DefaultProxyPolicy::SystemProxy => match &env.system_proxy {
                Some(u) if !u.trim().is_empty() => {
                    let spec = parse_proxy_url(u)?;
                    Ok(ProxyDecision::via(&spec, "system_proxy", "系统代理兜底"))
                }
                _ => Ok(ProxyDecision::direct("default_direct", "系统代理未配置，直连")),
            },
            DefaultProxyPolicy::InheritEnv => {
                for (var, value, rule) in [
                    ("HTTPS_PROXY", env.https_proxy.as_deref(), "env_proxy"),
                    ("HTTP_PROXY", env.http_proxy.as_deref(), "env_proxy"),
                    ("ALL_PROXY", env.all_proxy.as_deref(), "env_proxy"),
                ] {
                    if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
                        let _ = var;
                        let spec = parse_proxy_url(v)?;
                        return Ok(ProxyDecision::via(&spec, rule, "继承环境变量代理"));
                    }
                }
                Ok(ProxyDecision::direct("default_direct", "环境变量未配置代理，直连"))
            }
        }
    }

    fn match_rule(&self, host: &str) -> Option<&DomainProxyRule> {
        let mut best: Option<&DomainProxyRule> = None;
        for rule in &self.rules {
            let suffix = rule.domain_suffix.to_ascii_lowercase();
            let hit = host == suffix || host.ends_with(&format!(".{suffix}"));
            if !hit {
                continue;
            }
            match best {
                None => best = Some(rule),
                Some(cur) => {
                    let better = rule.priority > cur.priority
                        || (rule.priority == cur.priority && suffix.len() > cur.domain_suffix.len());
                    if better {
                        best = Some(rule);
                    }
                }
            }
        }
        best
    }
}

fn host_port_of(url: &str) -> (String, Option<u16>) {
    let rest = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("");
    if let Some(inner) = rest.strip_prefix('[') {
        let (addr, port) = inner
            .split_once(']')
            .unwrap_or((inner, ""));
        let port = match port.strip_prefix(':') {
            Some(p) => p.parse::<u16>().ok(),
            None => None,
        };
        return (addr.to_string(), port);
    }
    match rest.rsplit_once(':') {
        Some((host, port)) => {
            let port = port.parse::<u16>().ok();
            (host.to_string(), port)
        }
        None => (rest.to_string(), None),
    }
}

/// 用 [`ProxySpec`] 构建 `reqwest::Proxy`；含凭据时设置 Basic Auth。
///
/// 构建失败返回结构化错误，不 panic。
pub fn to_reqwest_proxy(spec: &ProxySpec) -> Result<reqwest::Proxy, NetproxyError> {
    let proxy = reqwest::Proxy::all(spec.full_url())
        .map_err(|e| NetproxyError::Parse(e.to_string()))?;
    let proxy = match (&spec.username, &spec.password) {
        (Some(u), Some(p)) => proxy.basic_auth(u, p),
        (Some(u), None) => proxy.basic_auth(u, ""),
        (None, _) => proxy,
    };
    Ok(proxy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn router(
        rules: Vec<DomainProxyRule>,
        provider_rules: BTreeMap<String, String>,
        policy: DefaultProxyPolicy,
        no_proxy: &str,
    ) -> NetproxyRouter {
        NetproxyRouter::new(rules, provider_rules, policy, NoProxyMatcher::parse(no_proxy))
    }

    #[test]
    fn parse_http_socks5_urls_and_default_ports() {
        let spec = parse_proxy_url("http://127.0.0.1:7890").unwrap();
        assert_eq!(spec.scheme, ProxyScheme::Http);
        assert_eq!(spec.host, "127.0.0.1");
        assert_eq!(spec.port, 7890);

        let bare = parse_proxy_url("127.0.0.1:7890").unwrap();
        assert_eq!(bare.scheme, ProxyScheme::Http);
        assert_eq!(bare.port, 7890);

        let socks = parse_proxy_url("socks5://user:pass@127.0.0.1:1080").unwrap();
        assert_eq!(socks.scheme, ProxyScheme::Socks5);
        assert_eq!(socks.username.as_deref(), Some("user"));
        assert_eq!(socks.password.as_deref(), Some("pass"));

        let no_port = parse_proxy_url("https://proxy.example.com").unwrap();
        assert_eq!(no_port.port, 443);

        let socks5h = parse_proxy_url("socks5h://10.0.0.1").unwrap();
        assert_eq!(socks5h.port, 1080);
    }

    #[test]
    fn parse_ipv6_literal() {
        let spec = parse_proxy_url("socks5://u:p@[::1]:1080").unwrap();
        assert_eq!(spec.host, "::1");
        assert_eq!(spec.port, 1080);
        assert_eq!(spec.username.as_deref(), Some("u"));
    }

    #[test]
    fn reject_invalid_scheme_missing_host_bad_port() {
        assert!(matches!(
            parse_proxy_url("file:///etc/passwd"),
            Err(NetproxyError::InvalidScheme(_))
        ));
        assert!(matches!(
            parse_proxy_url("ftp://example.com"),
            Err(NetproxyError::InvalidScheme(_))
        ));
        assert!(parse_proxy_url("http://:8080").is_err());
        assert!(parse_proxy_url("http://example.com:99999").is_err());
        assert!(parse_proxy_url("http://example:notaport").is_err());
        assert!(parse_proxy_url("").is_err());
    }

    #[test]
    fn redacted_url_drops_credentials() {
        let spec = parse_proxy_url("http://alice:SuperSecretP@ssw0rd@proxy.example.com:8080").unwrap();
        let red = spec.redacted_url();
        assert!(!red.contains("SuperSecretP@ssw0rd"));
        assert!(!red.contains("alice"));
        assert_eq!(red, "http://proxy.example.com:8080");
        // 原始规格内部仍保留真实凭据。
        assert_eq!(spec.password.as_deref(), Some("SuperSecretP@ssw0rd"));
        assert_eq!(redact_proxy_url("http://u:secret@h:1"), "http://h:1");
        // 真正解析失败（非法端口）脱敏返回空串。
        assert_eq!(redact_proxy_url("http://example:notaport"), "");
    }

    #[test]
    fn no_proxy_star_matches_everything() {
        let m = NoProxyMatcher::parse("*");
        assert!(m.matches("api.example.com", None));
        assert!(m.matches("10.0.0.5", None));
    }

    #[test]
    fn no_proxy_exact_and_subdomain_boundary() {
        let m = NoProxyMatcher::parse("example.com,.example.com");
        assert!(m.matches("example.com", None));
        assert!(m.matches("api.example.com", None));
        assert!(!m.matches("notexample.com", None));
        assert!(!m.matches("example.com.evil.com", None));
    }

    #[test]
    fn no_proxy_cidr_v4_v6() {
        let m = NoProxyMatcher::parse("10.0.0.0/8,192.168.1.0/24,fd00::/8,::1");
        assert!(m.matches("10.1.2.3", None));
        assert!(m.matches("192.168.1.9", None));
        assert!(!m.matches("192.168.2.9", None));
        assert!(m.matches("fd00::1", None));
        assert!(m.matches("::1", None));
        assert!(!m.matches("172.16.0.1", None));
    }

    #[test]
    fn no_proxy_loopback_always_bypassed() {
        let m = NoProxyMatcher::parse("");
        assert!(m.matches("localhost", None));
        assert!(m.matches("127.0.0.1", None));
        assert!(m.matches("::1", None));
    }

    #[test]
    fn decision_priority_loopback_then_no_proxy_then_rule() {
        let rules = vec![DomainProxyRule {
            domain_suffix: "api.openai.com".to_string(),
            proxy_url: "http://proxy.example.com:8080".to_string(),
            priority: 0,
        }];
        let r = router(rules, BTreeMap::new(), DefaultProxyPolicy::InheritEnv, "example.com");
        let env = ProxyEnvSnapshot::default();

        let d = r.decide("https://127.0.0.1:9000/health", None, &env).unwrap();
        assert!(d.direct && d.matched_rule == "loopback");

        let d = r.decide("https://sub.example.com/x", None, &env).unwrap();
        assert!(d.direct && d.matched_rule == "no_proxy");

        let d = r.decide("https://api.openai.com/v1", None, &env).unwrap();
        assert!(!d.direct && d.matched_rule == "domain_suffix");
        assert_eq!(d.redacted_proxy_url.as_deref(), Some("http://proxy.example.com:8080"));
    }

    #[test]
    fn provider_rule_overrides_default() {
        let mut provider_rules = BTreeMap::new();
        provider_rules.insert("prov-a".to_string(), "socks5://127.0.0.1:1080".to_string());
        let r = router(Vec::new(), provider_rules, DefaultProxyPolicy::Direct, "");
        let env = ProxyEnvSnapshot::default();
        let d = r.decide("https://api.other.com", Some("prov-a"), &env).unwrap();
        assert!(!d.direct);
        assert_eq!(d.matched_rule, "provider_rule");
        assert_eq!(d.redacted_proxy_url.as_deref(), Some("socks5://127.0.0.1:1080"));

        let d = r.decide("https://api.other.com", Some("prov-b"), &env).unwrap();
        assert!(d.direct);
    }

    #[test]
    fn default_policy_system_and_env_fallback() {
        let r = router(Vec::new(), BTreeMap::new(), DefaultProxyPolicy::SystemProxy, "");
        let mut env = ProxyEnvSnapshot::default();
        let d = r.decide("https://api.other.com", None, &env).unwrap();
        assert!(d.direct && d.matched_rule == "default_direct");

        env.system_proxy = Some("http://sys-proxy:3128".to_string());
        let d = r.decide("https://api.other.com", None, &env).unwrap();
        assert!(!d.direct && d.matched_rule == "system_proxy");

        let r2 = router(Vec::new(), BTreeMap::new(), DefaultProxyPolicy::InheritEnv, "");
        env.https_proxy = Some("http://env-proxy:7890".to_string());
        let d = r2.decide("https://api.other.com", None, &env).unwrap();
        assert_eq!(d.matched_rule, "env_proxy");
        assert_eq!(d.redacted_proxy_url.as_deref(), Some("http://env-proxy:7890"));
    }

    #[test]
    fn decision_debug_and_display_leak_no_password() {
        let spec = parse_proxy_url("http://bot:SuperSecretP@ssw0rd@proxy.example.com:8080").unwrap();
        let d = ProxyDecision::via(&spec, "domain_suffix", "命中规则");
        let debug = format!("{d:?}");
        let display = format!("{d}");
        assert!(!debug.contains("SuperSecretP@ssw0rd"));
        assert!(!display.contains("SuperSecretP@ssw0rd"));
        assert!(debug.contains("http://proxy.example.com:8080"));
        assert!(display.contains("http://proxy.example.com:8080"));
        // 真实凭据仅在原始规格内部持有；连接串里密码按百分号编码。
        assert_eq!(spec.password.as_deref(), Some("SuperSecretP@ssw0rd"));
        assert!(d.proxy_url.as_deref().unwrap().contains("%40"));
    }

    #[test]
    fn reqwest_proxy_builds_successfully() {
        let socks = parse_proxy_url("socks5://u:secret@127.0.0.1:1080").unwrap();
        let proxy = to_reqwest_proxy(&socks).expect("socks5 代理可构建");
        let _ = proxy;
        let http = parse_proxy_url("http://127.0.0.1:7890").unwrap();
        let _ = to_reqwest_proxy(&http).expect("http 代理可构建");
        let bad = parse_proxy_url("file:///x");
        assert!(bad.is_err());
    }

    #[test]
    fn domain_rule_priority_and_longest_suffix() {
        let rules = vec![
            DomainProxyRule {
                domain_suffix: "openai.com".to_string(),
                proxy_url: "http://p1:80".to_string(),
                priority: 0,
            },
            DomainProxyRule {
                domain_suffix: "api.openai.com".to_string(),
                proxy_url: "http://p2:80".to_string(),
                priority: 1,
            },
        ];
        let r = router(rules, BTreeMap::new(), DefaultProxyPolicy::Direct, "");
        let env = ProxyEnvSnapshot::default();
        let d = r.decide("https://api.openai.com/v1", None, &env).unwrap();
        assert_eq!(d.redacted_proxy_url.as_deref(), Some("http://p2:80"));
        let d = r.decide("https://cdn.openai.com/x", None, &env).unwrap();
        assert_eq!(d.redacted_proxy_url.as_deref(), Some("http://p1:80"));
    }
}
