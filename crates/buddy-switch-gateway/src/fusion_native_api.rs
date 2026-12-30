//! 双上游融合 COMP-15 网关 HTTP 端面（主 Agent 集成模块）：
//! `/v1/magpie/native/:provider/*path` 原生直通路由，把 Wave 3 G4 `fusion_proxy_hardening::native`
//! 的 `validate_native_request`（SSRF/方法/路径钉住纯函数）接入真实 axum 路由与真实 `reqwest` 出站转发。
//!
//! 上游对齐（Magpie `1161d7fa` `internal/gateway/native.go`、`gateway.go`）：
//! - 方法白名单 `GET/POST/PUT/PATCH/DELETE`（由 axum 方法路由保证，其余方法 405）；
//! - 路径取自 `req.uri().path()` 原始转义路径（等同上游 `r.URL.EscapedPath()`，不经二次解码）：
//!   `/v1/magpie/native/<provider>/<raw...>`，目标拼到 provider **自己的 base host** 上（不在 base 的
//!   `/v1` 或 `/api/v3` 子路径下，调用方写 `v2/...` 就去 `/<host>/v2/...`）；
//! - 守卫顺序：
//!   1. 远端无有效网关 Key → 401（与网关全局鉴权一致）；
//!   2. 受限 Key（`nativeHeld`：模型/账号/预算受限）→ 403 上游精确原文（引导使用 OpenAI 兼容路由）；
//!   3. 非 GET/HEAD/OPTIONS 跨站浏览器请求（`Sec-Fetch-Site: cross-site` / 跨源 `Origin`）→ 403；
//!   4. provider 不存在或未开启 → 404 `"magpie has no provider %q turned on"`；
//!   5. 非 API Key 供应商（订阅/OAuth/插件）或无 API Key → 403 上游 `nativeKeyed` 精确原文；
//!   6. 路径/主机钉住/SSRF 校验失败 → 400 错误详情，**绝不向目标发出任何字节**。
//! - 出站请求头剥离调用方的 `Authorization`/`X-Api-Key`/`Cookie`/`Origin`/`Host`/`Sec-*`/`x-magpie-*` 等
//!   （`is_dropped_native_header`），剥离查询串里的网关 `key=`（`strip_gateway_key`），
//!   再以服务端配置的 provider 自己的 Key 签名（`Authorization: Bearer` 或 `x-api-key`）。
//! - 响应回传上游状态码、非跳点头（剔除 `content-length`/`connection`/`transfer-encoding`/`set-cookie` 等）与
//!   流式响应体；传输失败返回 **502** `"<name> didn't answer: <err>"`。
//! - 额外云元数据防护：链路本地 `169.254.0.0/16`、未指定 `0.0.0.0`、组播、CGNAT、保留段地址**永不放行**
//!   （即使 provider base 被配错指向 `169.254.169.254` 也在本地拒绝）。
//!
//! 边界诚实说明：
//! - 当前 provider 来源为宿主通过 `register_native_provider` 注册或 `<store_dir>/native_providers.json`
//!   配置的 API Key 型供应商（本仓 `GatewayState.pool` 是 OAuth 订阅账号池，上游 native 明确拒绝订阅账号，
//!   故不把池内 OAuth 账号当 API Key 供应商硬套）。
//! - 未实现上游 `native_off`（按模型禁用词表）与 `maskStrings`（原生体脱敏回注）的在线分支：
//!   本仓全局入站隐私遮罩位于外层且不包裹本路由，避免把供应商原生字段改残；这两项如实记为未完成子项。

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};

use axum::extract::Request;
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
#[cfg(test)]
use axum::http::HeaderMap;
use axum::response::Response;
#[cfg(test)]
use axum::response::IntoResponse;
use buddy_switch_core::modules::fusion_proxy_hardening::{
    body_limit_envelope, classify, is_dropped_native_header, parse_host_literal, parse_url,
    validate_native_request, AddressClass, DnsResolver, GuardPolicy, NativeRequest, ParsedIp,
    ResolveError, MAX_REQUEST_BODY_BYTES,
};
use buddy_switch_core::modules::fusion_ledger_honesty::write_error_reply;
use serde::{Deserialize, Serialize};
#[cfg(test)]
use serde_json::json;

use crate::fusion_diag_api::{
    cross_site_rejection, http_reply_to_response, json_response_with_headers, DiagRuntime,
    shared_diag_runtime,
};
use crate::state::GatewayState;

pub const NATIVE_ROUTE_PREFIX: &str = "/v1/magpie/native/";

fn default_true() -> bool {
    true
}
fn default_bearer() -> String {
    "bearer".to_string()
}

/// 注册进网关原生直通能力的 API Key 型 provider 配置。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeProviderConfig {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub api_key: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub uses_api_key: bool,
    /// `"bearer"`（默认，`Authorization: Bearer <key>`）或 `"x-api-key"`（`x-api-key: <key>`）。
    #[serde(default = "default_bearer")]
    pub auth_style: String,
}

impl NativeProviderConfig {
    pub fn new_api_key(
        id: impl Into<String>,
        base_url: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Self {
        let id_s = id.into();
        Self {
            name: id_s.clone(),
            id: id_s,
            base_url: base_url.into(),
            api_key: Some(api_key.into()),
            enabled: true,
            uses_api_key: true,
            auth_style: default_bearer(),
        }
    }
}

pub trait NativeLookup: Send + Sync {
    fn find(&self, id: &str) -> Option<NativeProviderConfig>;
}

fn global_registry() -> &'static RwLock<HashMap<String, NativeProviderConfig>> {
    static REG: OnceLock<RwLock<HashMap<String, NativeProviderConfig>>> = OnceLock::new();
    REG.get_or_init(|| RwLock::new(HashMap::new()))
}

/// 宿主启动时注册 API Key provider（进程内即时生效；同名 id 覆盖旧注册）。
pub fn register_native_provider(cfg: NativeProviderConfig) {
    let mut g = global_registry().write().unwrap_or_else(|e| e.into_inner());
    g.insert(cfg.id.clone(), cfg);
}

pub fn unregister_native_provider(id: &str) {
    let mut g = global_registry().write().unwrap_or_else(|e| e.into_inner());
    g.remove(id);
}

fn read_file_registry() -> Vec<NativeProviderConfig> {
    let path = buddy_switch_core::modules::config::store_dir().join("native_providers.json");
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// 默认 provider 查找：进程注册表优先（宿主显式注入覆盖同名文件项），其次 `<store_dir>/native_providers.json`。
pub struct DefaultNativeLookup;

impl NativeLookup for DefaultNativeLookup {
    fn find(&self, id: &str) -> Option<NativeProviderConfig> {
        {
            let g = global_registry().read().unwrap_or_else(|e| e.into_inner());
            if let Some(c) = g.get(id) {
                return Some(c.clone());
            }
        }
        read_file_registry().into_iter().find(|c| c.id == id)
    }
}

/// 内存查找器（测试与宿主显式装配使用）。
pub struct InMemoryNativeLookup {
    map: HashMap<String, NativeProviderConfig>,
}

impl InMemoryNativeLookup {
    pub fn new(items: Vec<NativeProviderConfig>) -> Self {
        let map = items.into_iter().map(|c| (c.id.clone(), c)).collect();
        Self { map }
    }
}

impl NativeLookup for InMemoryNativeLookup {
    fn find(&self, id: &str) -> Option<NativeProviderConfig> {
        self.map.get(id).cloned()
    }
}

#[derive(Clone)]
struct NativeApiState {
    gateway: GatewayState,
    lookup: Arc<dyn NativeLookup>,
    diag_runtime: Arc<DiagRuntime>,
}

pub fn native_router(gateway: GatewayState) -> axum::Router {
    native_router_with(gateway, Arc::new(DefaultNativeLookup))
}

pub fn native_router_with(gateway: GatewayState, lookup: Arc<dyn NativeLookup>) -> axum::Router {
    native_router_with_runtime(gateway, lookup, shared_diag_runtime())
}

pub fn native_router_with_runtime(
    gateway: GatewayState,
    lookup: Arc<dyn NativeLookup>,
    diag_runtime: Arc<DiagRuntime>,
) -> axum::Router {
    use axum::routing::get;
    let st = NativeApiState {
        gateway,
        lookup,
        diag_runtime,
    };
    axum::Router::new()
        .route(
            "/v1/magpie/native/:provider/*path",
            get(native_handler)
                .post(native_handler)
                .put(native_handler)
                .patch(native_handler)
                .delete(native_handler),
        )
        .with_state(st)
}

/// 系统 DNS 解析器（把 `std::net` 解析结果桥接给 G4 `DnsResolver` trait）。
pub struct SystemDnsResolver {
    pub default_port: u16,
}

impl DnsResolver for SystemDnsResolver {
    fn resolve(&self, host: &str) -> Result<Vec<ParsedIp>, ResolveError> {
        let addrs: Vec<SocketAddr> = (host, self.default_port)
            .to_socket_addrs()
            .map_err(|e| ResolveError {
                message: format!("{e}"),
            })?
            .collect();
        Ok(addrs
            .into_iter()
            .map(|sa| match sa.ip() {
                IpAddr::V4(v4) => ParsedIp::V4(v4.octets()),
                IpAddr::V6(v6) => ParsedIp::V6(v6),
            })
            .collect())
    }
}

fn parsed_ip_to_std(p: &ParsedIp) -> IpAddr {
    match p {
        ParsedIp::V4(o) => IpAddr::V4(Ipv4Addr::from(*o)),
        ParsedIp::V6(v6) => IpAddr::V6(*v6),
    }
}

fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private(),
        IpAddr::V6(v6) => {
            // IPv6 ULA fc00::/7
            (v6.segments()[0] & 0xfe00) == 0xfc00
        }
    }
}

/// 基础地址安全策略：云元数据/链路本地/未指定/组播/CGNAT/保留段**永不放行**；
/// 用户显式配置的 loopback / RFC1918 私有地址本地供应商允许直连（仅限 base 自身字面量，不允许任意域名跳私网）。
fn base_guard_policy(base_url: &str) -> Result<(GuardPolicy, u16), String> {
    let b = parse_url(base_url).map_err(|e| e.to_string())?;
    if b.host.is_empty() || (b.scheme != "http" && b.scheme != "https") {
        return Err(format!("the provider's base URL {base_url:?} names no host"));
    }
    let port = b.port.unwrap_or(if b.scheme == "https" { 443 } else { 80 });
    let mut policy = GuardPolicy::public_only();

    if let Some(pip) = parse_host_literal(&b.host) {
        let class = classify(&pip);
        match class {
            AddressClass::Loopback => policy.allow_loopback = true,
            AddressClass::Private => {
                // 只有真正 RFC1918 / ULA 私网放行（CGNAT 已在 classify 单独归类）
                policy.allow_private = true;
            }
            AddressClass::LinkLocal
            | AddressClass::Multicast
            | AddressClass::Unspecified
            | AddressClass::Cgnat
            | AddressClass::ReservedSpecial => {
                return Err(format!(
                    "the provider's base URL {base_url:?} targets a disallowed non-routable/metadata address"
                ));
            }
            AddressClass::Public => {}
        }
    } else if b.host.eq_ignore_ascii_case("localhost") {
        // localhost 域名解析在 validate_target 域名分支中检查（local 别名解析到回环）
        policy.allow_loopback = true;
    }

    Ok((policy, port))
}

/// 域名基址的解析安全检查（G4 对字面量 IP 在 `validate_native_request` 内做 SSRF；
/// 域名基址由本函数在拨号前解析并排除链路本地/元数据/保留段地址，并给出用于 DNS 钉住的首选地址）。
fn resolve_domain_safely(
    host: &str,
    port: u16,
    allow_loopback: bool,
    allow_private: bool,
) -> Result<IpAddr, String> {
    let ips: Vec<IpAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("dns resolve failed for provider base host {host}: {e}"))?
        .map(|sa| sa.ip())
        .collect();
    if ips.is_empty() {
        return Err(format!("dns resolve returned no addresses for provider base host {host}"));
    }
    for ip in &ips {
        match ip {
            IpAddr::V4(v4) => {
                if v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_multicast()
                    || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64)
                {
                    return Err(format!("provider base host {host} resolves to disallowed address {ip}"));
                }
            }
            IpAddr::V6(v6) => {
                let seg0 = v6.segments()[0];
                if (seg0 & 0xffc0) == 0xfe80 || v6.is_unspecified() || v6.is_multicast() {
                    return Err(format!("provider base host {host} resolves to disallowed address {ip}"));
                }
            }
        }
    }
    // 优先选公网地址；若无公网则按策略选私有/回环（服务端配置的自有本地供应商场景）
    if let Some(pub_ip) = ips.iter().find(|ip| {
        !is_private_ip(**ip) && !ip.is_loopback()
    }) {
        return Ok(*pub_ip);
    }
    if allow_loopback {
        if let Some(l) = ips.iter().find(|ip| ip.is_loopback()) {
            return Ok(*l);
        }
    }
    if allow_private {
        if let Some(p) = ips.iter().find(|ip| is_private_ip(**ip)) {
            return Ok(*p);
        }
    }
    Err(format!("provider base host {host} has no address allowed by policy"))
}

const NATIVE_HOP_DROPPED: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-connection",
    "transfer-encoding",
    "upgrade",
    "te",
    "trailer",
    "content-length",
    "set-cookie",
];

fn response_header_dropped(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    NATIVE_HOP_DROPPED.iter().any(|d| *d == n) || n.starts_with("sec-")
}


/// 单次百分号解码（仅用于多轮编码遍历段安全预检；不做 UTF-8 合法性改写）。
fn percent_decode_once(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    let hex = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 多轮解码遍历段纵深防御：最多迭代 3 层 percent 解码，任何一层出现 `"."`/`".."` 段、
/// 反斜杠或 NUL 即拒绝（上游 `nativeTarget` 单层拒绝集合的严格超集，防双层解码反代逃逸）。
fn multidecode_traversal_refused(raw_sub: &str) -> bool {
    let mut cur = raw_sub.to_string();
    for _round in 0..3 {
        for seg in cur.split('/') {
            if seg == "." || seg == ".." {
                return true;
            }
        }
        if cur.contains('\\') || cur.contains('\0') {
            return true;
        }
        if !cur.contains('%') {
            break;
        }
        let next = percent_decode_once(&cur);
        if next == cur {
            break;
        }
        cur = next;
    }
    false
}

async fn native_handler(
    axum::extract::State(st): axum::extract::State<NativeApiState>,
    req: Request,
) -> Response {
    let started = Instant::now();
    let (parts, body) = req.into_parts();
    let method = parts.method.clone();
    let headers = parts.headers.clone();
    let raw_uri_path = parts.uri.path().to_string();
    let raw_query = parts.uri.query().unwrap_or("").to_string();

    // 从原始未二次解码路径解析 <provider>/<raw_path>（严格对齐上游 EscapedPath 切片语义）
    let rest = match raw_uri_path.strip_prefix(NATIVE_ROUTE_PREFIX) {
        Some(r) => r,
        None => {
            return http_reply_to_response(write_error_reply(
                400,
                "native route path must start with /v1/magpie/native/",
                None,
                None,
            ));
        }
    };
    let (provider_id, raw_subpath) = match rest.split_once('/') {
        Some((p, sub)) => (p.to_string(), sub.to_string()),
        None => (rest.to_string(), String::new()),
    };

    // 1. 调用方身份（远端无有效 Key → 401；受限 Key → nativeHeld 403）
    let peer = parts
        .extensions
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0)
        .or_else(crate::socket_stats::current_peer_addr);
    let caller = match crate::fusion_ledger_api::caller_from_parts(&st.gateway, peer, &headers) {
        Ok(c) => c,
        Err(reply) => return http_reply_to_response(reply),
    };

    if caller.is_held() {
        let label = caller.key_id.clone();
        return http_reply_to_response(write_error_reply(
            403,
            &format!(
                "The gateway key {label:?} is held to some models, accounts or a spend limit, which magpie can't hold a vendor's own API to: use /v1/images/generations and /v1/videos, which pass on the vendor's own fields too"
            ),
            None,
            None,
        ));
    }

    // 2. CSRF：非浏览器脚本不带 Origin/Sec-Fetch 不受影响；跨站网页请求拒绝
    if let Some(r) = cross_site_rejection(&method, &headers) {
        return r;
    }

    // 3. provider 查找与启用状态（上游精确 404 文案）
    let cfg = match st.lookup.find(&provider_id) {
        Some(c) if c.enabled => c,
        _ => {
            return http_reply_to_response(write_error_reply(
                404,
                &format!("magpie has no provider {provider_id:?} turned on"),
                None,
                None,
            ));
        }
    };

    // 4. nativeKeyed：仅 API Key 供应商可用 native（拒绝订阅/OAuth/插件/无 Key）
    let provider_key = cfg.api_key.as_deref().unwrap_or("").trim().to_string();
    if !cfg.uses_api_key || provider_key.is_empty() {
        return http_reply_to_response(write_error_reply(
            403,
            &format!(
                "{} isn't reached with an API key, so its own API isn't passed on: the native route serves a provider added with a key (a vendor's or your own), never a subscription's, a sign-in's or a plugin's account",
                cfg.name
            ),
            None,
            None,
        ));
    }

    // 5. 基础 SSRF 策略 + G4 validate_native_request 路径钉住校验
    let (policy, base_port) = match base_guard_policy(&cfg.base_url) {
        Ok(v) => v,
        Err(msg) => {
            return http_reply_to_response(write_error_reply(400, &msg, None, None));
        }
    };
    let resolver = SystemDnsResolver {
        default_port: base_port,
    };
    if multidecode_traversal_refused(&raw_subpath) {
        return http_reply_to_response(write_error_reply(
            400,
            "the native path holds an encoded '.' or '..' traversal segment or backslash: refused",
            None,
            None,
        ));
    }
    let validated = match validate_native_request(
        &NativeRequest {
            method: method.as_str(),
            provider_id: &provider_id,
            base_url: &cfg.base_url,
            raw_path: &raw_subpath,
            raw_query: &raw_query,
        },
        &resolver,
        &policy,
    ) {
        Ok(v) => v,
        Err(e) => {
            return http_reply_to_response(write_error_reply(400, &e.to_string(), None, None));
        }
    };

    // 域名基址解析校验 + 拨号钉住地址（防 DNS rebinding 与云元数据跳变）
    let port_num = validated.port.unwrap_or(base_port);
    let pin_ip: Option<IpAddr> = if let Some(p) = &validated.pinned {
        Some(parsed_ip_to_std(p))
    } else if let Ok(host_ip) = validated.host.parse::<IpAddr>() {
        Some(host_ip)
    } else {
        let host_is_localhost = validated.host.eq_ignore_ascii_case("localhost");
        match resolve_domain_safely(
            &validated.host,
            port_num,
            host_is_localhost || policy.allow_loopback,
            policy.allow_private,
        ) {
            Ok(ip) => Some(ip),
            Err(msg) => return http_reply_to_response(write_error_reply(400, &msg, None, None)),
        }
    };

    // 6. 请求体有界读取（GET 不带体，对齐上游 nativeAny；其它方法受网关 body_limit 与 200 MiB CC-PRX-33 上限约束）
    let body_limit = st
        .gateway
        .body_limit_bytes
        .min(MAX_REQUEST_BODY_BYTES)
        .max(1);
    let body_bytes: Vec<u8> = if method == axum::http::Method::GET {
        Vec::new()
    } else {
        match axum::body::to_bytes(body, body_limit.saturating_add(1) as usize).await {
            Ok(b) if b.len() <= body_limit => b.to_vec(),
            Ok(b) => {
                return json_response_with_headers(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    &body_limit_envelope(body_limit, b.len()),
                    &[],
                );
            }
            Err(_) => {
                return json_response_with_headers(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    &body_limit_envelope(body_limit, body_limit.saturating_add(1)),
                    &[],
                );
            }
        }
    };

    let host_fmt = if validated.host.contains(':') {
        format!("[{}]", validated.host)
    } else {
        validated.host.clone()
    };
    let authority = match validated.port {
        Some(p) => format!("{host_fmt}:{p}"),
        None => host_fmt,
    };
    let url_str = if validated.query.is_empty() {
        format!("{}://{}{}", validated.scheme, authority, validated.raw_path)
    } else {
        format!("{}://{}{}?{}", validated.scheme, authority, validated.raw_path, validated.query)
    };

    let mut client_builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(300));
    if let Some(ip) = pin_ip {
        // 钉住已校验的解析结果并禁用环境代理，防 DNS rebinding / 代理绕过
        client_builder = client_builder
            .no_proxy()
            .resolve(&validated.host, SocketAddr::new(ip, port_num));
    }
    let client = match client_builder.build() {
        Ok(c) => c,
        Err(e) => {
            return http_reply_to_response(write_error_reply(502, &format!("client init failed: {e}"), None, None));
        }
    };

    let reqwest_method = match reqwest::Method::from_bytes(method.as_str().as_bytes()) {
        Ok(m) => m,
        Err(e) => {
            return http_reply_to_response(write_error_reply(400, &format!("bad method: {e}"), None, None));
        }
    };

    let mut rb = client.request(reqwest_method, &url_str);
    for (k, v) in headers.iter() {
        let name = k.as_str();
        if is_dropped_native_header(name) {
            continue;
        }
        rb = rb.header(name, v.as_bytes());
    }
    if cfg.auth_style.eq_ignore_ascii_case("x-api-key") {
        rb = rb.header("x-api-key", &provider_key);
    } else {
        rb = rb.header("authorization", format!("Bearer {provider_key}"));
    }
    if !body_bytes.is_empty() {
        rb = rb.body(body_bytes.clone());
    }

    let model_name = if body_bytes.first().copied().map(|b| b == b'{').unwrap_or(false) {
        serde_json::from_slice::<serde_json::Value>(&body_bytes)
            .ok()
            .and_then(|v| v.get("model").and_then(|m| m.as_str()).map(|s| s.to_string()))
            .unwrap_or_default()
    } else {
        String::new()
    };

    let upstream_res = match rb.send().await {
        Ok(r) => r,
        Err(e) => {
            let msg = format!("{} didn't answer: {e}", cfg.name);
            st.diag_runtime.record_trace(buddy_switch_core::modules::fusion_diag_prof::TraceRecord {
                id: 0,
                trace_id: uuid::Uuid::new_v4().simple().to_string(),
                time_ms: 0,
                agent: "native".to_string(),
                session: caller.key_id.clone(),
                model: model_name.clone(),
                provider: provider_id.clone(),
                route: format!("native/{provider_id}"),
                status: Some(502),
                error: msg.clone(),
                ms: started.elapsed().as_millis() as i64,
                done: true,
            });
            return http_reply_to_response(write_error_reply(502, &msg, None, None));
        }
    };

    let status = StatusCode::from_u16(upstream_res.status().as_u16())
        .unwrap_or(StatusCode::BAD_GATEWAY);
    let ms = started.elapsed().as_millis() as i64;

    st.diag_runtime.record_trace(buddy_switch_core::modules::fusion_diag_prof::TraceRecord {
        id: 0,
        trace_id: uuid::Uuid::new_v4().simple().to_string(),
        time_ms: 0,
        agent: "native".to_string(),
        session: caller.key_id.clone(),
        model: model_name,
        provider: provider_id.clone(),
        route: format!("native/{provider_id}"),
        status: Some(status.as_u16() as i32),
        error: if status.is_client_error() || status.is_server_error() {
            format!("{} answered {}", cfg.name, status.as_u16())
        } else {
            String::new()
        },
        ms,
        done: true,
    });

    let mut out = Response::builder().status(status);
    let mut has_cache_control = false;
    for (k, v) in upstream_res.headers().iter() {
        if response_header_dropped(k.as_str()) {
            continue;
        }
        if k.as_str().eq_ignore_ascii_case("cache-control") {
            has_cache_control = true;
        }
        if let (Ok(hn), Ok(hv)) = (
            HeaderName::from_bytes(k.as_str().as_bytes()),
            HeaderValue::from_bytes(v.as_bytes()),
        ) {
            out = out.header(hn, hv);
        }
    }
    if !has_cache_control {
        out = out.header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }

    out.body(axum::body::Body::from_stream(upstream_res.bytes_stream()))
        .unwrap_or_else(|_| {
            http_reply_to_response(write_error_reply(502, "failed to build streaming response", None, None))
        })
}

// ---------------------------------------------------------------------------
// 测试（真实本地回环 axum 服务器作为模拟 vendor，验证真实网络收发与头部签名）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Method;
    use serde_json::Value;
    use tower::ServiceExt;

    use crate::apikey::ScopeMode;
    use crate::state::GatewayConfig;
    use crate::test_env::HomeEnvGuard;
    use buddy_switch_core::modules::region::Region;

    #[derive(Clone, Debug)]
    struct MockHit {
        method: String,
        path: String,
        raw_query: String,
        headers: HashMap<String, String>,
        body: String,
    }

    struct MockVendor {
        base_url: String,
        hits: Arc<std::sync::Mutex<Vec<MockHit>>>,
        server_task: tokio::task::JoinHandle<()>,
    }

    impl Drop for MockVendor {
        fn drop(&mut self) {
            self.server_task.abort();
        }
    }

    async fn mock_vendor_start() -> MockVendor {
        let hits: Arc<std::sync::Mutex<Vec<MockHit>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let h2 = hits.clone();

        async fn handler(
            axum::extract::State(hits): axum::extract::State<Arc<std::sync::Mutex<Vec<MockHit>>>>,
            req: Request,
        ) -> Response {
            let method = req.method().to_string();
            let path = req.uri().path().to_string();
            let raw_query = req.uri().query().unwrap_or("").to_string();
            let headers_map = req.headers().clone();
            let bytes = axum::body::to_bytes(req.into_body(), 4 << 20).await.unwrap();
            let mut hm = HashMap::new();
            for (k, v) in headers_map.iter() {
                hm.insert(k.as_str().to_ascii_lowercase(), String::from_utf8_lossy(v.as_bytes()).into_owned());
            }
            hits.lock().unwrap().push(MockHit {
                method: method.clone(),
                path: path.clone(),
                raw_query: raw_query.clone(),
                headers: hm,
                body: String::from_utf8_lossy(&bytes).into_owned(),
            });

            if path == "/v2/teapot" {
                return (
                    StatusCode::IM_A_TEAPOT,
                    [("content-type", "application/json"), ("x-vendor-tag", "tea-42"), ("connection", "close")],
                    r#"{"vended":"teapot"}"#,
                )
                    .into_response();
            }
            (
                StatusCode::OK,
                [("content-type", "application/json"), ("x-vendor-req", "seen")],
                serde_json::to_string(&json!({"echo_path": path, "method": method})).unwrap(),
            )
                .into_response()
        }

        let router = axum::Router::new()
            .fallback(axum::routing::any(handler))
            .with_state(h2);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        // 确认监听已就绪（TcpListener 已 bind 完毕即就绪）
        MockVendor {
            base_url: format!("http://{addr}"),
            hits,
            server_task: task,
        }
    }

    fn iso(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("wbs-native-api-{tag}-{}", uuid::Uuid::new_v4().simple()))
    }

    struct R {
        status: StatusCode,
        headers: HeaderMap,
        body: Value,
    }

    async fn call(
        app: &axum::Router,
        method: Method,
        uri: &str,
        peer: Option<SocketAddr>,
        bearer: Option<&str>,
        body: Option<Vec<u8>>,
        extra: &[(&str, &str)],
    ) -> R {
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "127.0.0.1:57891");
        if let Some(t) = bearer {
            b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        let mut req = b.body(match body {
            Some(v) => Body::from(v),
            None => Body::empty(),
        }).unwrap();
        for (k, v) in extra {
            req.headers_mut().insert(axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
        }
        if let Some(p) = peer {
            req.extensions_mut().insert(axum::extract::ConnectInfo(p));
        }
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let raw = axum::body::to_bytes(resp.into_body(), 32 * 1024 * 1024).await.unwrap().to_vec();
        let v = serde_json::from_slice(&raw).unwrap_or_else(|_| json!({"_raw": String::from_utf8_lossy(&raw).into_owned()}));
        R { status, headers, body: v }
    }

    fn lp() -> Option<SocketAddr> {
        Some("127.0.0.1:52001".parse().unwrap())
    }

    #[test]
    fn native_router_builds_without_panic() {
        let _g = HomeEnvGuard::set(iso("router"));
        let state = GatewayState::new(GatewayConfig::default());
        let _r = native_router_with(state, Arc::new(InMemoryNativeLookup::new(vec![])));
    }

    #[tokio::test]
    async fn native_forwards_real_http_pins_host_root_strips_caller_key_and_signs_vendor_key() {
        let _g = HomeEnvGuard::set(iso("forward"));
        let vendor = mock_vendor_start().await;
        let id = format!("vend-{}", uuid::Uuid::new_v4().simple());
        // base 故意带子路径 /api/v3：上游 native 不在 base 子路径下，而是在 host 根路径下直通
        let mut cfg = NativeProviderConfig::new_api_key(
            &id,
            format!("{}/api/v3", vendor.base_url),
            "vendor-real-secret-key-abc",
        );
        let mut gateway = GatewayState::new(GatewayConfig::default());
        let lookup = Arc::new(InMemoryNativeLookup::new(vec![cfg.clone()]));
        let app = native_router_with(gateway.clone(), lookup);

        let body_in = json!({"model":"vendor-model-x","prompt":"hi","stream":false}).to_string();
        let uri = format!("/v1/magpie/native/{id}/v2/models?foo=bar&key=GATEWAY_URL_KEY_SECRET&foo=baz");
        let r = call(
            &app,
            Method::POST,
            &uri,
            lp(),
            Some("caller-own-gateway-key-should-not-go-out"),
            Some(body_in.clone().into_bytes()),
            &[
                ("content-type", "application/json"),
                ("x-api-key", "caller-x-api-key-must-drop"),
                ("cookie", "session=caller-cookie-must-drop"),
            ],
        ).await;
        assert_eq!(r.status, StatusCode::OK, "body={}", r.body);
        assert_eq!(r.headers.get("x-vendor-req").unwrap(), "seen");
        assert_eq!(r.body["echo_path"], "/v2/models", "path pinned to host root not base /api/v3");

        let hits = vendor.hits.lock().unwrap();
        assert_eq!(hits.len(), 1, "vendor received exactly 1 real HTTP request");
        let hit = &hits[0];
        assert_eq!(hit.method, "POST");
        assert_eq!(hit.path, "/v2/models");
        assert_eq!(hit.raw_query, "foo=bar&foo=baz", "gateway key= stripped from query while user params kept");
        assert_eq!(hit.headers.get("authorization").map(String::as_str), Some("Bearer vendor-real-secret-key-abc"));
        assert!(!hit.headers.contains_key("x-api-key"), "caller x-api-key stripped and bearer style does not add x-api-key");
        assert!(!hit.headers.contains_key("cookie"), "caller cookie stripped");
        assert!(!hit.headers.contains_key("origin"), "origin header stripped");
        assert!(!hit.headers.values().any(|v| v.contains("GATEWAY_URL_KEY_SECRET")), "gateway query key never leaks");
        assert_eq!(hit.body, body_in, "request body forwarded verbatim");

        cfg.base_url = format!("{}/", vendor.base_url);
        assert!(cfg.uses_api_key);
        gateway.body_limit_bytes = gateway.body_limit_bytes.max(1024);
    }

    #[tokio::test]
    async fn native_global_registry_works_with_production_default_lookup() {
        let _g = HomeEnvGuard::set(iso("global-reg"));
        let vendor = mock_vendor_start().await;
        let id = format!("greg-{}", uuid::Uuid::new_v4().simple());
        register_native_provider(NativeProviderConfig::new_api_key(
            &id,
            vendor.base_url.clone(),
            "reg-key-1",
        ));

        let state = GatewayState::new(GatewayConfig::default());
        let app = crate::router(state); // 生产完整 router 挂载验证
        let r = call(&app, Method::GET, &format!("/v1/magpie/native/{id}/models"), lp(), None, None, &[]).await;
        assert_eq!(r.status, StatusCode::OK, "production router native via global registry body={}", r.body);

        unregister_native_provider(&id);
        let r2 = call(&app, Method::GET, &format!("/v1/magpie/native/{id}/models"), lp(), None, None, &[]).await;
        assert_eq!(r2.status, StatusCode::NOT_FOUND);
        assert_eq!(r2.body["error"]["message"].as_str().unwrap(), format!("magpie has no provider {id:?} turned on"));
    }

    #[tokio::test]
    async fn native_unknown_disabled_non_apikey_and_keyless_refusals_never_hit_upstream() {
        let _g = HomeEnvGuard::set(iso("refusals"));
        let vendor = mock_vendor_start().await;
        let mut c_sub = NativeProviderConfig::new_api_key("sub1", &vendor.base_url, "tok");
        c_sub.name = "SubPlan".to_string();
        c_sub.uses_api_key = false;
        let mut c_nokey = NativeProviderConfig::new_api_key("nokey1", &vendor.base_url, "");
        c_nokey.api_key = None;
        c_nokey.name = "NoKeyVendor".to_string();
        let mut c_disabled = NativeProviderConfig::new_api_key("off1", &vendor.base_url, "tok");
        c_disabled.enabled = false;

        let lookup = Arc::new(InMemoryNativeLookup::new(vec![c_sub, c_nokey, c_disabled]));
        let app = native_router_with(GatewayState::new(GatewayConfig::default()), lookup);

        for missing in ["missing-p", "off1"] {
            let r = call(&app, Method::GET, &format!("/v1/magpie/native/{missing}/models"), lp(), None, None, &[]).await;
            assert_eq!(r.status, StatusCode::NOT_FOUND);
            assert_eq!(r.body["error"]["message"].as_str().unwrap(), format!("magpie has no provider {missing:?} turned on"));
        }

        for (bad, label) in [("sub1", "SubPlan"), ("nokey1", "NoKeyVendor")] {
            let r = call(&app, Method::GET, &format!("/v1/magpie/native/{bad}/models"), lp(), None, None, &[]).await;
            assert_eq!(r.status, StatusCode::FORBIDDEN, "body={}", r.body);
            let m = r.body["error"]["message"].as_str().unwrap();
            assert!(m.starts_with(&format!("{label} isn't reached with an API key")), "got {m}");
            assert!(m.contains("never a subscription's, a sign-in's or a plugin's account"));
        }

        assert_eq!(vendor.hits.lock().unwrap().len(), 0, "none of the refused calls reached vendor");
    }

    #[tokio::test]
    async fn native_non_loopback_401_held_403_csrf_403_and_valid_key_pass() {
        let _g = HomeEnvGuard::set(iso("auth-held"));
        let vendor = mock_vendor_start().await;
        let id = "authv";
        let lookup = Arc::new(InMemoryNativeLookup::new(vec![NativeProviderConfig::new_api_key(
            id, &vendor.base_url, "vk-auth",
        )]));
        let state = GatewayState::new(GatewayConfig::default());
        let (_rec, plain_ok) = state.keys.create("free-native".to_string(), Region::Cn);
        let (rec_h, plain_held) = state.keys.create("held-native".to_string(), Region::Cn);
        let mut pol = rec_h.policy();
        pol.scope_mode = ScopeMode::Selected;
        pol.scope_accounts = vec!["only-one-acct".to_string()];
        state.keys.update_policy(&rec_h.id, pol).unwrap();

        let app = native_router_with(state, lookup);
        let uri = format!("/v1/magpie/native/{id}/models");

        // 非回环无 Key → 401
        let lan: Option<SocketAddr> = Some("192.168.1.55:9000".parse().unwrap());
        let r1 = call(&app, Method::GET, &uri, lan, None, None, &[]).await;
        assert_eq!(r1.status, StatusCode::UNAUTHORIZED);
        assert_eq!(r1.body["error"]["type"], "authentication_error");

        // 非回环带有效非受限 Key → 放行并转发
        let r2 = call(&app, Method::GET, &uri, lan, Some(&plain_ok), None, &[]).await;
        assert_eq!(r2.status, StatusCode::OK, "body={}", r2.body);

        // 本机受限 Key（models/accounts 受限）→ 403 nativeHeld 原文，绝不到达 vendor
        let r3 = call(&app, Method::GET, &uri, lp(), Some(&plain_held), None, &[]).await;
        assert_eq!(r3.status, StatusCode::FORBIDDEN);
        let m3 = r3.body["error"]["message"].as_str().unwrap();
        assert!(m3.contains("is held to some models, accounts or a spend limit, which magpie can't hold a vendor's own API to"));
        assert!(m3.contains("/v1/images/generations"));

        // CSRF：POST 带 Sec-Fetch-Site: cross-site 或跨源 Origin → 403
        let r4 = call(&app, Method::POST, &uri, lp(), None, Some(b"{}".to_vec()), &[("sec-fetch-site", "cross-site")]).await;
        assert_eq!(r4.status, StatusCode::FORBIDDEN);
        let r5 = call(&app, Method::POST, &uri, lp(), None, Some(b"{}".to_vec()), &[("origin", "https://evil.example")]).await;
        assert_eq!(r5.status, StatusCode::FORBIDDEN);

        assert_eq!(vendor.hits.lock().unwrap().len(), 1, "only the non-held valid request reached vendor");
    }

    #[tokio::test]
    async fn native_path_traversal_escape_and_metadata_base_all_rejected() {
        let _g = HomeEnvGuard::set(iso("ssrf"));
        let vendor = mock_vendor_start().await;
        let id = "ssrfv";
        let mut meta_cfg = NativeProviderConfig::new_api_key("meta-cloud", "http://169.254.169.254", "k");
        meta_cfg.name = "meta".to_string();

        let lookup = Arc::new(InMemoryNativeLookup::new(vec![
            NativeProviderConfig::new_api_key(id, &vendor.base_url, "vk"),
            meta_cfg,
        ]));
        let app = native_router_with(GatewayState::new(GatewayConfig::default()), lookup);

        let bad_subpaths = [
            "../secret",
            "a/../../secret",
            "%2e%2e/secret",
            "%2E%2E/secret",
            "%252e%252e/secret",
            "a%5Cb",
            "a:b",
            "http://evil.example/x",
            "https://127.0.0.1/x",
            "%2Fabsolute",
            "dir/%00null",
        ];
        for sub in bad_subpaths {
            let uri = format!("/v1/magpie/native/{id}/{sub}");
            let r = call(&app, Method::GET, &uri, lp(), None, None, &[]).await;
            assert_eq!(r.status, StatusCode::BAD_REQUEST, "sub={sub} must be 400 not 200; body={}", r.body);
        }

        // 云元数据字面量 IP base：直接 400 拒绝且绝不发出请求
        let rm = call(&app, Method::GET, "/v1/magpie/native/meta-cloud/latest/meta-data/iam", lp(), None, None, &[]).await;
        assert_eq!(rm.status, StatusCode::BAD_REQUEST, "metadata base rejected: {}", rm.body);

        assert_eq!(vendor.hits.lock().unwrap().len(), 0, "zero SSRF requests reached any vendor/mock");
    }

    #[tokio::test]
    async fn native_x_api_key_auth_style_and_418_upstream_passthrough() {
        let _g = HomeEnvGuard::set(iso("x-api-key"));
        let vendor = mock_vendor_start().await;
        let mut cfg = NativeProviderConfig::new_api_key("akstyle", &vendor.base_url, "vendor-ak-secret-77");
        cfg.auth_style = "x-api-key".to_string();
        let lookup = Arc::new(InMemoryNativeLookup::new(vec![cfg]));
        let app = native_router_with(GatewayState::new(GatewayConfig::default()), lookup);

        // 普通路径验证 x-api-key 签名
        let r1 = call(&app, Method::GET, "/v1/magpie/native/akstyle/v1/models", lp(), Some("caller-key"), None, &[]).await;
        assert_eq!(r1.status, StatusCode::OK);
        {
            let hits = vendor.hits.lock().unwrap();
            assert_eq!(hits[0].headers.get("x-api-key").map(String::as_str), Some("vendor-ak-secret-77"));
            assert!(hits[0].headers.get("authorization").map(String::as_str).unwrap_or("").is_empty(), "no bearer Authorization added in x-api-key mode: {:?}", hits[0].headers);
        }

        // 418 上游状态码 + 响应头原样透传
        let r2 = call(&app, Method::POST, "/v1/magpie/native/akstyle/v2/teapot", lp(), None, Some(b"{\"x\":1}".to_vec()), &[]).await;
        assert_eq!(r2.status, StatusCode::IM_A_TEAPOT);
        assert_eq!(r2.headers.get("x-vendor-tag").unwrap(), "tea-42");
        assert_eq!(r2.body["vended"], "teapot");
    }

    #[tokio::test]
    async fn native_unreachable_upstream_502_and_oversize_body_413_and_405() {
        let _g = HomeEnvGuard::set(iso("edge"));
        // 找一个已关闭的端口：bind 后立刻 drop，连接必被拒
        let closed_port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let dead_base = format!("http://127.0.0.1:{closed_port}");
        let mut state = GatewayState::new(GatewayConfig::default());
        state.body_limit_bytes = 2048;

        let lookup = Arc::new(InMemoryNativeLookup::new(vec![NativeProviderConfig::new_api_key(
            "dead1", &dead_base, "k",
        )]));
        let app = native_router_with(state, lookup);

        let r502 = call(&app, Method::GET, "/v1/magpie/native/dead1/models", lp(), None, None, &[]).await;
        assert_eq!(r502.status, StatusCode::BAD_GATEWAY);
        assert!(r502.body["error"]["message"].as_str().unwrap().contains("didn't answer"));

        let r413 = call(&app, Method::POST, "/v1/magpie/native/dead1/v1/x", lp(), None, Some(vec![b'a'; 5000]), &[("content-type", "application/json")]).await;
        assert_eq!(r413.status, StatusCode::PAYLOAD_TOO_LARGE);

        // TRACE 方法未在路由白名单内 → axum 405
        let r405 = call(&app, Method::from_bytes(b"TRACE").unwrap(), "/v1/magpie/native/dead1/v1/x", lp(), None, None, &[]).await;
        assert_eq!(r405.status, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn native_traffic_recorded_into_diag_trace_store() {
        let _g = HomeEnvGuard::set(iso("trace-hook"));
        let vendor = mock_vendor_start().await;
        let id = "trv";
        let lookup = Arc::new(InMemoryNativeLookup::new(vec![NativeProviderConfig::new_api_key(
            id, &vendor.base_url, "vk",
        )]));
        let state = GatewayState::new(GatewayConfig::default());
        let (_rec, plain) = state.keys.create("trace-caller".to_string(), Region::Cn);
        let rt = Arc::new(DiagRuntime::new_isolated(64, Arc::new(buddy_switch_core::modules::fusion_diag_prof::StdProcessSampler)));
        let app = native_router_with_runtime(state, lookup, rt.clone());

        let r1 = call(&app, Method::GET, &format!("/v1/magpie/native/{id}/models"), lp(), Some(&plain), None, &[]).await;
        assert_eq!(r1.status, StatusCode::OK);
        let r2 = call(&app, Method::POST, &format!("/v1/magpie/native/{id}/v2/teapot"), lp(), Some(&plain), Some(b"{}".to_vec()), &[]).await;
        assert_eq!(r2.status, StatusCode::IM_A_TEAPOT);

        let g = rt.trace.lock().unwrap();
        let page = g.query(&buddy_switch_core::modules::fusion_diag_prof::TraceQuery {
            trace_id: None,
            route: Some(format!("native/{id}")),
            status: None,
            error_only: false,
            from_ms: None,
            to_ms: None,
            limit: 10,
            cursor: None,
        });
        assert_eq!(page.total_matched, 2, "two native requests recorded in trace store");
        assert!(page.records.iter().any(|r| r.status == Some(200)) && page.records.iter().any(|r| r.status == Some(418)));
        assert!(page.records.iter().all(|r| !r.session.is_empty() && !r.session.starts_with("key-")), "session field HMAC-redacted by core TraceStore");
    }
}
