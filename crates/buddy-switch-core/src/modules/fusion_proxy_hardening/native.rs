//! COMP-15 `/v1/magpie/native/{provider}/{path...}` 原生直通请求校验纯函数。
//!
//! 上游基准：Magpie 固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`
//! `internal/gateway/native.go`：
//! - 方法白名单 `GET/POST/PUT/PATCH/DELETE`（`nativeMethods`）。
//! - 目标 host 来自 provider 自己的 base（不是调用方给的）；路径必须钉在该 host 上
//!   （`nativeTarget`）：空路径、前导斜杠、反斜杠、NUL、`://`、首段像 URL scheme、
//!   `.`/`..` 段（含编码后的 `%2e%2e`、跨编码斜杠）一律拒绝；重组后 host/scheme 必须
//!   与 base 完全一致，否则视为命名了第二个主机。
//! - 调用方自己的凭证/浏览器/代理标识头不下发（`nativeDropped`）。
//!
//! 关于 loopback/私网：Magpie native 路由的 host 取自已配置 provider base；若用户把
//! provider 设在本机/内网（`vendorClient` 会把自有 host 加入放行），其自有 host 可达
//! 本机。本模块把 base 地址按 `GuardPolicy` 判定（默认保守拒绝回环/私网），宿主接线时
//! 可把 provider 自有 host 显式加入 `allow_hosts`。**本轨道只实现纯校验函数，尚未挂进
//! `/v1/magpie/native/*path` 网关转发路由。**

use super::url_target::{
    parse_url, validate_target, DnsResolver, GuardError, GuardErrorKind, GuardPolicy,
    ParsedUrl,
};
use super::ip::{parse_host_literal, ParsedIp};

/// native 路由允许的方法（对齐 Magpie `nativeMethods`）。
pub const NATIVE_METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/// 调用方凭证 / 浏览器 / 代理标识头不下发给 vendor（对齐 Magpie `nativeDropped`）。
const NATIVE_DROPPED: &[&str] = &[
    "Authorization",
    "Proxy-Authorization",
    "X-Api-Key",
    "Api-Key",
    "X-Goog-Api-Key",
    "Cookie",
    "Host",
    "Origin",
    "Referer",
    "Connection",
    "Proxy-Connection",
    "Keep-Alive",
    "Te",
    "Trailer",
    "Transfer-Encoding",
    "Upgrade",
    "Content-Length",
    "Accept-Encoding",
    "User-Agent",
];

/// 判断某请求头是否必须在 native 转发时剥离（大小写不敏感）。
pub fn is_dropped_native_header(name: &str) -> bool {
    let canonical = name.trim().to_ascii_lowercase();
    if NATIVE_DROPPED.iter().any(|h| h.to_ascii_lowercase() == canonical) {
        return true;
    }
    canonical.starts_with("x-magpie-") || canonical.starts_with("sec-")
}

/// 待校验的 native 请求（宿主从 axum/请求对象填充后调用纯函数）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRequest<'a> {
    pub method: &'a str,
    pub provider_id: &'a str,
    /// provider base URL（已配置，例如 `https://api.openai.com`）。
    pub base_url: &'a str,
    /// provider 之后的原始未转义路径（不含前导 `/`），如 `models/gpt-4o`。
    pub raw_path: &'a str,
    pub raw_query: &'a str,
}

/// 校验通过后的 native 目标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedNative {
    pub method: String,
    pub provider_id: String,
    pub scheme: String,
    pub host: String,
    pub port: Option<u16>,
    pub path: String,
    pub raw_path: String,
    /// 剥离网关 `key=` 之后的查询串（对齐 `nativeQuery`）。
    pub query: String,
    pub pinned: Option<ParsedIp>,
}

fn looks_like_scheme_segment(seg: &str) -> bool {
    let mut chars = seg.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    for c in chars.by_ref() {
        if c == ':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
            return false;
        }
    }
    false
}

/// 剥离查询串里的网关 `key=` 参数（对齐 Magpie `nativeQuery`）。
pub fn strip_gateway_key(raw_query: &str) -> String {
    if raw_query.is_empty() || !raw_query.contains("key=") {
        return raw_query.to_string();
    }
    let kept: Vec<&str> = raw_query
        .split('&')
        .filter(|kv| match kv.split_once('=') {
            Some((name, _)) => name != "key",
            None => *kv != "key",
        })
        .collect();
    kept.join("&")
}

/// 校验 native 直通请求。`resolver`/`policy` 用于对 provider base 做出站 SSRF 判定。
pub fn validate_native_request(
    req: &NativeRequest<'_>,
    resolver: &dyn DnsResolver,
    policy: &GuardPolicy,
) -> Result<ValidatedNative, GuardError> {
    let method = req.method.to_ascii_uppercase();
    if !NATIVE_METHODS.contains(&method.as_str()) {
        return Err(GuardError::new(
            GuardErrorKind::InvalidUrl,
            format!("method {} is not allowed on the native route", req.method),
        ));
    }

    let provider = req.provider_id.trim();
    if provider.is_empty()
        || provider.contains('/')
        || provider.contains('\\')
        || looks_like_scheme_segment(provider)
    {
        return Err(GuardError::new(
            GuardErrorKind::InvalidUrl,
            "provider id is missing or malformed",
        ));
    }

    let base = parse_url(req.base_url)?;
    if !["http", "https"].contains(&base.scheme.as_str()) {
        return Err(GuardError::new(
            GuardErrorKind::BadScheme,
            "provider base scheme must be http/https",
        ));
    }
    if base.host.is_empty() {
        return Err(GuardError::new(GuardErrorKind::MissingHost, "provider base names no host"));
    }

    // provider base：字面量 IP 直接过 SSRF 守卫；域名基址延后到拨号期解析判定
    // （与 Magpie native 路由一致：host 来自已配置 provider base，不由调用方给）。
    let pinned: Option<ParsedIp> = match parse_host_literal(&base.host) {
        Some(_) => validate_target(req.base_url, resolver, policy)?.pinned,
        None => None,
    };

    let raw = req.raw_path;
    if raw.is_empty() {
        return Err(GuardError::new(
            GuardErrorKind::InvalidUrl,
            "native path is empty",
        ));
    }
    let decoded = urlencoding::decode(raw)
        .map_err(|_| GuardError::new(GuardErrorKind::InvalidUrl, "native path is not escaped right"))?;
    let decoded = decoded.into_owned();

    if decoded.starts_with('/')
        || decoded.contains('\\')
        || decoded.contains('\x00')
        || decoded.contains("://")
    {
        return Err(GuardError::new(
            GuardErrorKind::InvalidUrl,
            "native path must stay on the provider host: it holds a slash, backslash, NUL or a URL",
        ));
    }

    let segments: Vec<&str> = decoded.split('/').collect();
    if looks_like_scheme_segment(segments[0]) {
        return Err(GuardError::new(
            GuardErrorKind::InvalidUrl,
            "native path names an absolute URL",
        ));
    }
    for seg in &segments {
        if *seg == "." || *seg == ".." {
            return Err(GuardError::new(
                GuardErrorKind::InvalidUrl,
                "native path holds a '.' or '..' segment",
            ));
        }
    }

    // 重组后必须仍是 base 的 host/scheme（防第二主机逃逸，对齐 `nativeTarget` 末尾校验）。
    let rebuilt = format!("{}://{}{}", base.scheme, base.host, base.port.map(|p| format!(":{p}")).unwrap_or_default());
    let rebuilt_url: ParsedUrl = parse_url(&rebuilt)?;
    if rebuilt_url.host.to_ascii_lowercase() != base.host.to_ascii_lowercase()
        || rebuilt_url.scheme != base.scheme
    {
        return Err(GuardError::new(
            GuardErrorKind::InvalidUrl,
            "native path named another host",
        ));
    }

    Ok(ValidatedNative {
        method,
        provider_id: provider.to_string(),
        scheme: base.scheme,
        host: base.host,
        port: base.port,
        path: format!("/{decoded}"),
        raw_path: format!("/{raw}"),
        query: strip_gateway_key(req.raw_query),
        pinned,
    })
}
