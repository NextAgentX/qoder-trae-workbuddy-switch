//! 统一出站客户端工厂（Provider / Upstream 共用）。
//!
//! 行为与 `GATEWAY-ALL-SOURCES.md` §6.4 / §10 一致：
//! - 代理选择：显式 URL（http/https/socks5/socks5h）→ 直连（`direct`，显式 `.no_proxy()`）→ 系统默认；
//! - 默认不设总超时（长 SSE 合法），只设连接 / 读间隔超时；需要总超时的探测由调用方传入；
//! - 按（代理模式 + 超时 + 重定向策略）缓存 `reqwest::Client` 复用连接池。
//!
//! 统一工厂只负责构造；错误文案由调用方按各自来源映射成稳定错误码。

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// 代理选择结果。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ProxyMode {
    /// 跟随环境 / 系统代理（不显式 no_proxy）。
    Default,
    /// 显式直连：调用 `.no_proxy()`。
    Direct,
    /// 显式代理 URL。
    Url(String),
}

impl ProxyMode {
    /// 解析配置字符串：空 / `global` / `system` → 默认；`direct` → 直连；其余视作 URL。
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).unwrap_or("") {
            "" | "global" | "system" => Self::Default,
            value if value.eq_ignore_ascii_case("direct") => Self::Direct,
            value => Self::Url(value.to_string()),
        }
    }

    fn cache_tag(&self) -> String {
        match self {
            Self::Default => "default".to_string(),
            Self::Direct => "direct".to_string(),
            Self::Url(url) => format!("url:{url}"),
        }
    }
}

/// 重定向策略选择（两家上游语义不同，用枚举显式区分）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RedirectMode {
    /// 不跟随重定向（Provider）。
    None,
    /// 同主机最多 3 跳、拒绝跨主机（Upstream 既有上游安全策略）。
    UpstreamSafe,
}

/// 客户端超时配置。
#[derive(Debug, Clone, Copy)]
pub struct ClientTimeouts {
    pub connect: Duration,
    pub read: Duration,
    /// `Some` = 整个请求的总超时（探测用）；`None` = 长流式（默认）。
    pub total: Option<Duration>,
}

impl ClientTimeouts {
    pub const DEFAULT_CONNECT_SECS: u64 = 15;
    pub const DEFAULT_READ_SECS: u64 = 300;

    pub fn from_ms(connect_ms: Option<u64>, read_ms: Option<u64>, total: Option<Duration>) -> Self {
        let connect = connect_ms
            .filter(|ms| *ms > 0)
            .map(Duration::from_millis)
            .unwrap_or(Duration::from_secs(Self::DEFAULT_CONNECT_SECS));
        let read = read_ms
            .filter(|ms| *ms > 0)
            .map(Duration::from_millis)
            .unwrap_or(Duration::from_secs(Self::DEFAULT_READ_SECS));
        Self { connect, read, total }
    }
}

static CLIENT_CACHE: OnceLock<Mutex<HashMap<String, reqwest::Client>>> = OnceLock::new();

/// P4 `transport.*` 的客户端开关（`insecureTls` / `http1` / 自定义 TLS 证书）；默认全关，与旧行为一致。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientOptions {
    pub insecure_tls: bool,
    pub http1: bool,
    /// `transport.serverCa`：PEM 自定义根证书（None / 空白 = 系统根证书）。
    pub server_ca: Option<String>,
    /// `transport.clientCert` + `transport.clientKey`：PEM 客户端证书链与私钥（必须成对配置）。
    pub client_cert: Option<String>,
    pub client_key: Option<String>,
    /// `transport.serverPin`：leaf 证书 DER 的 SHA-256 指纹（`sha256:<64hex>` / 裸 hex / 冒号 hex）。
    /// 非空时出站连接开启证书扩展（`tls_info`），回包前由调用方比对指纹（见
    /// [`crate::upstream_tls::check_response_server_pin`]）。
    pub server_pin: Option<String>,
    /// P6 `transport.resolve`：host → 地址列表（`IP[:port]` 或 `dns:<name>`；等价 curl `--resolve`）。
    /// 仅在无显式代理（`ProxyMode::Default` / `Direct`）时挂载；显式代理下按 curl 语义不生效。
    pub resolve: BTreeMap<String, Vec<String>>,
}

fn fnv1a(text: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn non_blank(value: Option<&String>) -> Option<&str> {
    value.map(String::as_str).map(str::trim).filter(|text| !text.is_empty())
}

impl ClientOptions {
    /// 解析后的 serverPin（失败时返回中文错误）；`None` = 未配置。
    pub fn resolved_server_pin(&self) -> Result<Option<crate::upstream_tls::ServerPin>, String> {
        crate::upstream_tls::parse_server_pin(self.server_pin.as_deref())
    }

    fn cache_tag(&self) -> String {
        // 自定义 PEM 原文只以 FNV 哈希进缓存键（避免明文/PEM 长串进全局表键）。
        let pem_tag = |value: Option<&String>| non_blank(value).map(fnv1a).unwrap_or(0);
        // serverPin 用归一化后的指纹 hex 进缓存键；不同指纹不共用连接池。
        let pin_tag = self
            .resolved_server_pin()
            .ok()
            .flatten()
            .map(|pin| fnv1a(&pin.as_hex()))
            .unwrap_or(0);
        // P6 transport.resolve：BTreeMap Debug 序确定，哈希进缓存键（不同映射不共用连接池）。
        let resolve_tag = if self.resolve.is_empty() {
            0
        } else {
            fnv1a(&format!("{:?}", self.resolve))
        };
        format!(
            "tls{}h1{}ca{:x}cc{:x}ck{:x}pin{:x}resolve{:x}",
            u8::from(self.insecure_tls),
            u8::from(self.http1),
            pem_tag(self.server_ca.as_ref()),
            pem_tag(self.client_cert.as_ref()),
            pem_tag(self.client_key.as_ref()),
            pin_tag,
            resolve_tag,
        )
    }
}

/// 构造（或从缓存取）出站客户端（默认传输选项，兼容既有调用方）。
pub fn client(
    proxy: ProxyMode,
    timeouts: ClientTimeouts,
    redirect: RedirectMode,
) -> Result<reqwest::Client, String> {
    client_with_options(proxy, timeouts, redirect, ClientOptions::default())
}

/// 粗略校验 PEM 块形态（reqwest 的 `from_pem` 会把任意字节当 DER 兜底，这里先把明显非法输入拦下）。
fn has_pem_block(text: &str, label: &str) -> bool {
    text.contains(&format!("-----BEGIN {label}-----")) && text.contains(&format!("-----END {label}-----"))
}

/// P6 `transport.resolve` 的单条地址：静态 `IP[:port]` 或 `dns:<name>`（回退系统解析，等价 GaiResolver）。
#[derive(Debug, Clone)]
enum ResolveEntry {
    Addr(SocketAddr),
    DnsName(String),
}

#[derive(Debug, Clone)]
struct StaticResolver {
    /// host（小写）→ 地址项；未命中的 host 走系统 DNS。
    overrides: HashMap<String, Vec<ResolveEntry>>,
}

fn parse_resolve_entry(raw: &str) -> Result<ResolveEntry, String> {
    let trimmed = raw.trim();
    if let Some(name) = trimmed.strip_prefix("dns:") {
        let name = name.trim();
        if name.is_empty() {
            return Err(format!("transport.resolve 地址非法：{raw:?}（dns: 后缺主机名）"));
        }
        return Ok(ResolveEntry::DnsName(name.to_string()));
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        // 未写端口：port 0 由 reqwest 按 URL scheme 补默认端口（或由 URL 显式端口覆盖）。
        return Ok(ResolveEntry::Addr(SocketAddr::new(ip, 0)));
    }
    if let Ok(addr) = trimmed.parse::<SocketAddr>() {
        if addr.port() == 0 {
            return Err(format!("transport.resolve 地址非法：{raw:?}（显式端口须为 1..=65535）"));
        }
        return Ok(ResolveEntry::Addr(addr));
    }
    Err(format!(
        "transport.resolve 地址非法：{raw:?}（仅支持 IP[:port] 或 dns:<name>）"
    ))
}

fn build_static_resolver(resolve: &BTreeMap<String, Vec<String>>) -> Result<StaticResolver, String> {
    let mut overrides = HashMap::new();
    for (host, addrs) in resolve {
        let key = host.trim().to_ascii_lowercase();
        if key.is_empty() {
            return Err("transport.resolve 的 host 不能为空".to_string());
        }
        let mut entries = Vec::with_capacity(addrs.len());
        for addr in addrs {
            entries.push(parse_resolve_entry(addr)?);
        }
        overrides.insert(key, entries);
    }
    Ok(StaticResolver { overrides })
}

async fn system_lookup_addrs(
    host: &str,
) -> Result<Vec<SocketAddr>, Box<dyn std::error::Error + Send + Sync>> {
    // 等价 GaiResolver：走系统 getaddrinfo；port 0 交给 reqwest 按 scheme 填默认端口。
    let iter = tokio::net::lookup_host((host, 0))
        .await
        .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)?;
    Ok(iter.collect())
}

impl reqwest::dns::Resolve for StaticResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().trim().to_ascii_lowercase();
        let entries = self.overrides.get(&host).cloned();
        Box::pin(async move {
            let Some(entries) = entries else {
                let addrs = system_lookup_addrs(&host).await?;
                return Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs);
            };
            let mut addrs: Vec<SocketAddr> = Vec::new();
            let mut dns_names: Vec<String> = Vec::new();
            for entry in entries {
                match entry {
                    ResolveEntry::Addr(addr) => addrs.push(addr),
                    ResolveEntry::DnsName(dns_name) => dns_names.push(dns_name),
                }
            }
            let mut last_error: Option<Box<dyn std::error::Error + Send + Sync>> = None;
            for dns_name in dns_names {
                match system_lookup_addrs(&dns_name).await {
                    Ok(found) => addrs.extend(found),
                    Err(error) => last_error = Some(error),
                }
            }
            if addrs.is_empty() {
                if let Some(error) = last_error {
                    return Err(error);
                }
            }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// 构造（或从缓存取）出站客户端；`options` 参与缓存键，不同传输选项不共用连接池。
pub fn client_with_options(
    proxy: ProxyMode,
    timeouts: ClientTimeouts,
    redirect: RedirectMode,
    options: ClientOptions,
) -> Result<reqwest::Client, String> {
    // P4 `transport.serverPin`：先解析指纹（非法直接报中文错误），赶在连接池缓存查找之前，
    // 避免与默认选项同键时被既有客户端兜底、跳过校验。
    let server_pin = options.resolved_server_pin()?;
    let redirect_tag = match redirect {
        RedirectMode::None => "none",
        RedirectMode::UpstreamSafe => "upstream-safe",
    };
    let key = format!(
        "{}|c{}|r{}|t{}|{redirect_tag}|{}",
        proxy.cache_tag(),
        timeouts.connect.as_millis(),
        timeouts.read.as_millis(),
        timeouts
            .total
            .map(|d| d.as_millis().to_string())
            .unwrap_or_else(|| "none".to_string()),
        options.cache_tag(),
    );
    let cache = CLIENT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(existing) = guard.get(&key) {
            return Ok(existing.clone());
        }
    }

    let mut builder = reqwest::Client::builder()
        .connect_timeout(timeouts.connect)
        .read_timeout(timeouts.read)
        .redirect(match redirect {
            RedirectMode::None => reqwest::redirect::Policy::none(),
            RedirectMode::UpstreamSafe => crate::upstream_http::upstream_redirect_policy(),
        });
    match &proxy {
        ProxyMode::Default => {}
        ProxyMode::Direct => builder = builder.no_proxy(),
        ProxyMode::Url(url) => builder = builder.proxy(build_proxy(url)?),
    }
    // P6 `transport.resolve`：仅在无显式代理（Default / Direct）时挂载；显式代理下按 curl `--resolve` 语义不生效。
    if !options.resolve.is_empty() && !matches!(proxy, ProxyMode::Url(_)) {
        let resolver = build_static_resolver(&options.resolve)?;
        builder = builder.dns_resolver(Arc::new(resolver));
    }
    if let Some(total) = timeouts.total {
        builder = builder.timeout(total);
    }
    if options.insecure_tls {
        builder = builder.danger_accept_invalid_certs(true);
    }
    if options.http1 {
        builder = builder.http1_only();
    }
    // P4 `transport.serverPin`：非空时开启 TLS 证书扩展，
    // 让回包能拿到 leaf 证书 DER 做指纹比对（比对动作见 `check_response_server_pin`）。
    if server_pin.is_some() {
        builder = builder.tls_info(true);
    }
    // P4 `transport.serverCa`：PEM 自定义 CA 追加进信任根（不替换系统根）。
    if let Some(pem) = non_blank(options.server_ca.as_ref()) {
        if !has_pem_block(pem, "CERTIFICATE") {
            return Err("serverCa 证书解析失败：缺少 PEM 证书块（-----BEGIN CERTIFICATE-----）".to_string());
        }
        let cert = reqwest::Certificate::from_pem(pem.as_bytes())
            .map_err(|error| format!("serverCa 证书解析失败：{error}"))?;
        builder = builder.add_root_certificate(cert);
    }
    // P4 `transport.clientCert` / `transport.clientKey`：必须成对；拼成 PEM 交给 reqwest（rustls）解析。
    match (
        non_blank(options.client_cert.as_ref()),
        non_blank(options.client_key.as_ref()),
    ) {
        (Some(cert), Some(key)) => {
            if !has_pem_block(cert, "CERTIFICATE") {
                return Err("clientCert/clientKey 解析失败：clientCert 缺少 PEM 证书块".to_string());
            }
            if !(key.contains("-----BEGIN ") && key.contains("PRIVATE KEY-----")) {
                return Err("clientCert/clientKey 解析失败：clientKey 缺少 PEM 私钥块".to_string());
            }
            let mut chain = cert.as_bytes().to_vec();
            chain.push(b'\n');
            chain.extend_from_slice(key.as_bytes());
            let identity = reqwest::Identity::from_pem(&chain)
                .map_err(|error| format!("clientCert/clientKey 解析失败：{error}"))?;
            builder = builder.identity(identity);
        }
        (Some(_), None) | (None, Some(_)) => {
            return Err("clientCert 与 clientKey 必须成对配置".to_string());
        }
        (None, None) => {}
    }
    let built = builder
        .build()
        .map_err(|error| format!("HTTP 客户端初始化失败：{error}"))?;
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, built.clone());
    }
    Ok(built)
}

/// 构造 reqwest 代理：支持 `http://` / `https://` / `socks5://` / `socks5h://`。
pub fn build_proxy(raw: &str) -> Result<reqwest::Proxy, String> {
    let url = raw.trim();
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("代理地址无效：{e}"))?;
    match parsed.scheme() {
        "http" | "https" | "socks5" | "socks5h" => {}
        other => {
            return Err(format!(
                "代理协议 {other} 不支持（仅 http/https/socks5/socks5h）"
            ))
        }
    }
    reqwest::Proxy::all(url).map_err(|e| format!("代理配置无效：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_mode_parses_special_values() {
        assert_eq!(ProxyMode::parse(None), ProxyMode::Default);
        assert_eq!(ProxyMode::parse(Some("  ")), ProxyMode::Default);
        assert_eq!(ProxyMode::parse(Some("global")), ProxyMode::Default);
        assert_eq!(ProxyMode::parse(Some("direct")), ProxyMode::Direct);
        assert_eq!(
            ProxyMode::parse(Some(" socks5h://127.0.0.1:1080 ")),
            ProxyMode::Url("socks5h://127.0.0.1:1080".into())
        );
    }

    #[test]
    fn client_reuses_cached_instance_and_rejects_bad_proxy() {
        let timeouts = ClientTimeouts::from_ms(Some(1000), Some(2000), None);
        let a = client(ProxyMode::Direct, timeouts, RedirectMode::None).unwrap();
        let b = client(ProxyMode::Direct, timeouts, RedirectMode::None).unwrap();
        // 缓存返回同一个连接池（reqwest::Client clone 共享内部状态）。
        let _ = (a, b);
        assert!(client(
            ProxyMode::Url("ftp://127.0.0.1:21".into()),
            timeouts,
            RedirectMode::None
        )
        .is_err());
    }

    #[test]
    fn client_options_build_with_insecure_tls_and_http1() {
        let timeouts = ClientTimeouts::from_ms(Some(1000), Some(2000), None);
        let opts = ClientOptions { insecure_tls: true, http1: true, ..Default::default() };
        let tag = opts.cache_tag();
        assert!(client_with_options(ProxyMode::Direct, timeouts, RedirectMode::None, opts).is_ok());
        assert_ne!(tag, ClientOptions::default().cache_tag());
        // 默认选项与旧 client() 共用同一缓存键前缀（行为不变）。
        assert!(client(ProxyMode::Direct, timeouts, RedirectMode::None).is_ok());
    }

    #[test]
    fn tls_extra_options_validate_pem_pairs_and_cache_tags() {
        let timeouts = ClientTimeouts::from_ms(Some(1000), Some(2000), None);
        // 非法 serverCa PEM：清晰报错。
        let bad_ca = ClientOptions {
            server_ca: Some("not a pem".into()),
            ..Default::default()
        };
        let error = client_with_options(ProxyMode::Direct, timeouts, RedirectMode::None, bad_ca.clone())
            .expect_err("非法 serverCa 应报错");
        assert!(error.contains("serverCa"), "{error}");
        // clientCert / clientKey 必须成对。
        let only_cert = ClientOptions {
            client_cert: Some("-----BEGIN CERTIFICATE-----\nx\n-----END CERTIFICATE-----".into()),
            ..Default::default()
        };
        let error = client_with_options(ProxyMode::Direct, timeouts, RedirectMode::None, only_cert)
            .expect_err("缺 clientKey 应报错");
        assert!(error.contains("成对"), "{error}");
        // 成对但非法 PEM：报 clientCert/clientKey 解析失败。
        let bad_pair = ClientOptions {
            client_cert: Some("not a cert".into()),
            client_key: Some("not a key".into()),
            ..Default::default()
        };
        let error = client_with_options(ProxyMode::Direct, timeouts, RedirectMode::None, bad_pair.clone())
            .expect_err("非法客户端证书应报错");
        assert!(error.contains("clientCert/clientKey"), "{error}");
        // 空白 PEM 等价未配置（不报错也不改缓存键）。
        let blank = ClientOptions {
            server_ca: Some("   \n".into()),
            client_cert: Some("".into()),
            client_key: Some("  ".into()),
            ..Default::default()
        };
        assert_eq!(blank.cache_tag(), ClientOptions::default().cache_tag());
        assert!(client_with_options(ProxyMode::Direct, timeouts, RedirectMode::None, blank).is_ok());
        // 非空 PEM 进缓存键（与默认客户端不共用连接池）。
        assert_ne!(bad_ca.cache_tag(), ClientOptions::default().cache_tag());
        assert_ne!(bad_pair.cache_tag(), ClientOptions::default().cache_tag());
    }

    #[test]
    fn server_pin_rejects_invalid_and_participates_in_cache_tag() {
        let timeouts = ClientTimeouts::from_ms(Some(1000), Some(2000), None);
        // 非法指纹：构建期即报中文错误，不进连接池。
        let bad_pin = ClientOptions {
            server_pin: Some("not-a-fingerprint".into()),
            ..Default::default()
        };
        let error = client_with_options(ProxyMode::Direct, timeouts, RedirectMode::None, bad_pin)
            .expect_err("非法 serverPin 必须报错");
        assert!(error.contains("指纹"), "{error}");
        // 合法指纹：解析成功，且与默认 / 另一指纹分属不同缓存键。
        let digest = sha256_digest_hex(b"mock-leaf-cert-der-bytes");
        let pin_opts = ClientOptions {
            server_pin: Some(format!("sha256:{digest}")),
            ..Default::default()
        };
        assert!(pin_opts.resolved_server_pin().expect("应解析成功").is_some());
        assert_ne!(pin_opts.cache_tag(), ClientOptions::default().cache_tag());
        let other = ClientOptions {
            server_pin: Some("0".repeat(64)),
            ..Default::default()
        };
        assert_ne!(pin_opts.cache_tag(), other.cache_tag());
        // 合法指纹客户端可离线构建（不发起连接）。
        assert!(client_with_options(ProxyMode::Direct, timeouts, RedirectMode::None, pin_opts).is_ok());
        // 空白等价未配置，缓存键与默认一致。
        let blank = ClientOptions {
            server_pin: Some("   ".into()),
            ..Default::default()
        };
        assert_eq!(blank.cache_tag(), ClientOptions::default().cache_tag());
    }

    #[test]
    fn resolve_entries_parse_and_participate_in_cache_tag() {
        assert!(matches!(parse_resolve_entry("127.0.0.1"), Ok(ResolveEntry::Addr(addr)) if addr.port() == 0));
        assert!(matches!(
            parse_resolve_entry("127.0.0.1:8443"),
            Ok(ResolveEntry::Addr(addr)) if addr.port() == 8443
        ));
        assert!(matches!(
            parse_resolve_entry("[::1]:443"),
            Ok(ResolveEntry::Addr(addr)) if addr.port() == 443
        ));
        assert!(matches!(parse_resolve_entry("dns:api.example.com"), Ok(ResolveEntry::DnsName(name)) if name == "api.example.com"));
        for bad in ["", "not-an-ip", "dns:", "127.0.0.1:0", "127.0.0.1:70000"] {
            assert!(parse_resolve_entry(bad).is_err(), "{bad:?} 应非法");
        }

        let map = BTreeMap::from([(
            "api.example.com".to_string(),
            vec!["127.0.0.1".to_string(), "dns:api.example.com".to_string()],
        )]);
        let opts = ClientOptions { resolve: map.clone(), ..Default::default() };
        assert_ne!(opts.cache_tag(), ClientOptions::default().cache_tag());
        let other = ClientOptions {
            resolve: BTreeMap::from([("api.example.com".to_string(), vec!["127.0.0.2".to_string()])]),
            ..Default::default()
        };
        assert_ne!(opts.cache_tag(), other.cache_tag());
        let blank = ClientOptions { resolve: BTreeMap::new(), ..Default::default() };
        assert_eq!(blank.cache_tag(), ClientOptions::default().cache_tag());

        let timeouts = ClientTimeouts::from_ms(Some(1000), Some(2000), None);
        // 非法地址在构建期报错，不进连接池。
        let bad = ClientOptions {
            resolve: BTreeMap::from([("api.example.com".to_string(), vec!["not-an-ip".to_string()])]),
            ..Default::default()
        };
        let error = client_with_options(ProxyMode::Direct, timeouts, RedirectMode::None, bad)
            .expect_err("非法 resolve 应报错");
        assert!(error.contains("transport.resolve"), "{error}");
    }

    async fn spawn_ok_server() -> (SocketAddr, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = socket.read(&mut buf).await;
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await;
            let _ = socket.shutdown().await;
        });
        (addr, handle)
    }

    #[tokio::test]
    async fn resolve_override_maps_host_to_ip_and_port() {
        let (addr, server) = spawn_ok_server().await;
        let timeouts = ClientTimeouts::from_ms(Some(2000), Some(2000), Some(Duration::from_secs(5)));
        let opts = ClientOptions {
            resolve: BTreeMap::from([(
                "mock.invalid".to_string(),
                vec![format!("127.0.0.1:{}", addr.port())],
            )]),
            ..Default::default()
        };
        let client = client_with_options(ProxyMode::Direct, timeouts, RedirectMode::None, opts).unwrap();
        let response = client
            .get("http://mock.invalid/ping")
            .send()
            .await
            .expect("transport.resolve 应把 mock.invalid 指到本地 mock");
        assert_eq!(response.status(), 200);
        assert_eq!(response.text().await.unwrap(), "ok");
        let _ = server.await;
    }

    #[tokio::test]
    async fn resolve_dns_name_entry_falls_back_to_system_resolver() {
        let (addr, server) = spawn_ok_server().await;
        let timeouts = ClientTimeouts::from_ms(Some(2000), Some(2000), Some(Duration::from_secs(5)));
        let opts = ClientOptions {
            resolve: BTreeMap::from([(
                "mock.invalid".to_string(),
                vec!["dns:localhost".to_string()],
            )]),
            ..Default::default()
        };
        let client = client_with_options(ProxyMode::Direct, timeouts, RedirectMode::None, opts).unwrap();
        // URL 显式端口：dns:localhost 只提供地址，端口由 URL 决定。
        let response = client
            .get(format!("http://mock.invalid:{}/ping", addr.port()))
            .send()
            .await
            .expect("dns:localhost 应回退系统解析并命中本地 mock");
        assert_eq!(response.status(), 200);
        assert_eq!(response.text().await.unwrap(), "ok");
        let _ = server.await;
    }

    fn sha256_digest_hex(bytes: &[u8]) -> String {
        let hash = <sha2::Sha256 as sha2::Digest>::digest(bytes);
        hash.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}