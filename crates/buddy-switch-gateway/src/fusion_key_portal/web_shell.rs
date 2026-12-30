//! COMP-20 核心逻辑：Web 管理页登录壳（`MAGPIE_WEB_KEY` / `runKey`、cookie、`?k=` 去 URL、
//! `/_magpie/sign-in`、lazycat 可选登录、`MAGPIE_WEB_URL` / `MAGPIE_PUBLIC_URL` 反代子路径）。
//!
//! 上游固定 SHA `1161d7fa4dfa3d31a90e4dc7499d3f1f9aef5618` 对照：
//! - `internal/gui/web.go`：`webKeyMin = 16`、`newWebKey` 16 随机字节 hex、`webKey()` 先 `MAGPIE_WEB_RUNKEY`
//!   （32 位小写 hex 且 `MAGPIE_WEB_KEY` 未设时采用，`fixed=false`）再 `MAGPIE_WEB_KEY`（`fixed=true`）；
//!   cookie 名 `magpie_web_<port>`，`Max-Age=400 天`、`HttpOnly`、`SameSite=Lax`、`Priority=High`、
//!   `Path=/`；`webSignedIn` 对 `CookiesNamed` 所有同名 cookie 做常数时间比对，任一命中即通过，
//!   **改 `key` 后旧 cookie 立即失效**；`?k=<key>` 命中后 303 跳去 `k` 的原路径并下发 cookie，
//!   不匹配 `k` 时也 303 跳去 `k` 但不下发 cookie（绝不让 key 留在浏览器地址栏/历史/Referer）；
//! - `/_magpie/sign-in`：POST form `key` + `back`，`localPath` 防开放跳转/回环到登录页，成功 303 下发 cookie，
//!   失败返回 401 登录页（不回显 key）；GET 返回内联 HTML 登录页；
//! - `internal/gui/web_lazycat.go`：`boxPeer` 私网/回环/链路本地地址校验、`X-HC-User-ID` / `X-HC-User-Role`
//!   （须 `ADMIN`）/ `X-HC-Source`（须 `client`）各出现恰好 1 次、`boxFetched` Fetch Metadata 校验；
//! - `internal/gui/web_artifacts.go:172` `WebURL()` 与 `web.go` `webMountPath()` / `PageAt()` 子路径解析。
//!
//! 所有 env 值通过参数显式注入（纯函数不读写全局环境变量，测试可安全并行）。

use std::net::IpAddr;
use std::sync::{Arc, RwLock};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use uuid::Uuid;

use super::child_keys::constant_time_eq_bytes;
use super::policy_guard::PortalError;

pub const WEB_KEY_MIN: usize = 16;
pub const WEB_COOKIE_MAX_AGE_SECS: i64 = 400 * 24 * 3600;
pub const WEB_SIGN_IN_PATH: &str = "/_magpie/sign-in";
pub const WEB_RUN_KEY_ENV: &str = "MAGPIE_WEB_RUNKEY";
pub const WEB_KEY_ENV: &str = "MAGPIE_WEB_KEY";
pub const WEB_SIGN_IN_ENV: &str = "MAGPIE_WEB_SIGN_IN";
pub const WEB_URL_ENV: &str = "MAGPIE_WEB_URL";
pub const PUBLIC_URL_ENV: &str = "MAGPIE_PUBLIC_URL";
pub const LAZYCAT_APP_DOMAIN_ENV: &str = "LAZYCAT_APP_DOMAIN";
const MAX_SIGN_IN_BODY_BYTES: usize = 8192;

// ---------------------------------------------------------------------------
// 纯函数：key 规则、cookie、query、URL 与子路径
// ---------------------------------------------------------------------------

/// `CheckWebKey`：至少 16 字节，且全部属于上游字符集 `A-Za-z0-9._~-`（便于放进 URL query）。
pub fn check_web_key(k: &str) -> Result<(), PortalError> {
    if k.len() < WEB_KEY_MIN || k.is_empty() {
        return Err(PortalError::bad_request(
            "web_key_invalid",
            "Web 登录密钥长度至少 16 位",
        ));
    }
    if !k
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-'))
    {
        return Err(PortalError::bad_request(
            "web_key_invalid",
            "Web 登录密钥仅允许字符 A-Z a-z 0-9 . _ ~ -",
        ));
    }
    Ok(())
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `newWebKey`：16 随机字节 → 32 位小写 hex（本身也满足 `CheckWebKey`）。
pub fn new_web_key() -> String {
    hex_lower(Uuid::new_v4().as_bytes())
}

/// 上游 `webKey()` 纯函数版：返回 `(key, fixed)`。
/// - `MAGPIE_WEB_KEY` 非空：校验后返回 `(k, true)`；不合法直接 `Err`（对齐上游启动 `log.Fatalf` fail-fast）。
/// - 否则若 `MAGPIE_WEB_RUNKEY` 为合法 32 位小写 hex：返回 `(run_key, false)`（供启动参数交接后重启保持）。
/// - 都没有：返回新生成的 `(new_web_key(), false)`。
pub fn resolve_web_key(
    web_run_key: Option<&str>,
    magpie_web_key: Option<&str>,
) -> Result<(String, bool), PortalError> {
    if let Some(fixed) = magpie_web_key.map(str::trim).filter(|s| !s.is_empty()) {
        check_web_key(fixed)?;
        return Ok((fixed.to_string(), true));
    }
    if let Some(run) = web_run_key.map(str::trim).filter(|s| !s.is_empty()) {
        let lower_hex32 = run.len() == 32
            && run
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if lower_hex32 {
            return Ok((run.to_string(), false));
        }
    }
    Ok((new_web_key(), false))
}

pub fn web_cookie_name(port: u16) -> String {
    format!("magpie_web_{port}")
}

/// 构造 Set-Cookie（HttpOnly + SameSite=Lax + Priority=High，与上游 `setWebCookie` 一致）。
pub fn build_set_cookie(cookie_name: &str, value: &str, secure: bool) -> String {
    let sec = if secure { "; Secure" } else { "" };
    format!(
        "{cookie_name}={value}; Path=/; Max-Age={WEB_COOKIE_MAX_AGE_SECS}; HttpOnly; SameSite=Lax; Priority=High{sec}"
    )
}

/// 从 Cookie 请求头取出所有指定名称的值（上游 `CookiesNamed` 支持同名多 cookie 并存）。
pub fn extract_named_cookies(cookie_header: Option<&str>, name: &str) -> Vec<String> {
    let Some(raw) = cookie_header else {
        return Vec::new();
    };
    raw.split(';')
        .filter_map(|pair| {
            let (k, v) = pair.trim().split_once('=')?;
            if k.trim() != name {
                return None;
            }
            let v = v.trim();
            let unquoted = v
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(v);
            Some(unquoted.to_string())
        })
        .collect()
}

/// `webSignedIn`：对同名 cookie 常数时间比对当前 key，任一命中即通过；期望 key 为空一律拒绝。
pub fn session_cookie_matches(
    cookie_header: Option<&str>,
    cookie_name: &str,
    expected_key: &str,
) -> bool {
    if expected_key.is_empty() {
        return false;
    }
    extract_named_cookies(cookie_header, cookie_name)
        .into_iter()
        .any(|val| constant_time_eq_bytes(val.as_bytes(), expected_key.as_bytes()))
}

/// form-urlencoded 字符串解码（`+` → 空格，`%XX` 严格十六进制校验）。
pub fn form_url_decode(input: &str) -> Result<String, PortalError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err(PortalError::bad_request(
                        "url_encoding_invalid",
                        "不完整的百分号转义",
                    ));
                }
                let hi = hex_val(bytes[i + 1]).ok_or_else(|| {
                    PortalError::bad_request("url_encoding_invalid", "非法百分号十六进制字符")
                })?;
                let lo = hex_val(bytes[i + 2]).ok_or_else(|| {
                    PortalError::bad_request("url_encoding_invalid", "非法百分号十六进制字符")
                })?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out)
        .map_err(|_| PortalError::bad_request("url_encoding_invalid", "转义结果不是合法 UTF-8"))
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 解析 form-urlencoded 表单（限制总大小 ≤ `MAX_SIGN_IN_BODY_BYTES`）。
pub fn parse_form_urlencoded(body: &[u8]) -> Result<Vec<(String, String)>, PortalError> {
    if body.len() > MAX_SIGN_IN_BODY_BYTES {
        return Err(PortalError::bad_request(
            "form_body_too_large",
            "表单请求体超过 8 KiB 限制",
        ));
    }
    let text = std::str::from_utf8(body)
        .map_err(|_| PortalError::bad_request("form_invalid", "表单请求体不是 UTF-8 文本"))?;
    let mut pairs = Vec::new();
    for segment in text.split('&').filter(|s| !s.is_empty()) {
        let (k, v) = segment.split_once('=').unwrap_or((segment, ""));
        pairs.push((form_url_decode(k)?, form_url_decode(v)?));
    }
    Ok(pairs)
}

/// 解析 query（容错版，非法百分号段以原样保留）。
pub fn query_pairs(raw_query: Option<&str>) -> Vec<(String, String)> {
    raw_query
        .unwrap_or("")
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|seg| {
            let (k, v) = seg.split_once('=').unwrap_or((seg, ""));
            let kd = form_url_decode(k).unwrap_or_else(|_| k.to_string());
            let vd = form_url_decode(v).unwrap_or_else(|_| v.to_string());
            (kd, vd)
        })
        .collect()
}

/// 从原始 query 字符串移除所有名为 `k` 的键值段，保留其余段原样（如 `a=1&k=sec&b=2` → `a=1&b=2`）。
pub fn strip_k_from_raw_query(raw_query: Option<&str>) -> String {
    raw_query
        .unwrap_or("")
        .split('&')
        .filter(|seg| !seg.is_empty())
        .filter(|seg| {
            let key_part = seg.split_once('=').map(|(k, _)| k).unwrap_or(seg);
            form_url_decode(key_part)
                .map(|k| k != "k")
                .unwrap_or(key_part != "k")
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// RFC 3986 unreserved 之外的组件 percent-encode（用于把 `back` 编码进 `?back=`）。
pub fn percent_encode_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn percent_decode_lossy(s: &str) -> String {
    form_url_decode(s).unwrap_or_else(|_| s.to_string())
}

/// 上游 `localPath(back)`：拒绝带 scheme/authority（`//evil`）、反斜杠、控制字符、或以登录页为目标，
/// 并顺手剥掉 query 里残留的 `k` 参数；任何异常一律收敛到 `"/"`。
pub fn safe_local_back(back: &str) -> String {
    let b = back.trim();
    if !b.starts_with('/') || b.starts_with("//") || b.contains('\\') || b.contains("://") {
        return "/".to_string();
    }
    if b.chars().any(|c| c.is_control()) {
        return "/".to_string();
    }
    let (path_part, query_part) = match b.split_once('?') {
        Some((p, q)) => (p, Some(q.split('#').next().unwrap_or(""))),
        None => (b.split('#').next().unwrap_or(b), None),
    };
    let decoded_path = percent_decode_lossy(path_part);
    if decoded_path.contains('\\') || decoded_path.starts_with("//") || decoded_path.contains("..")
    {
        return "/".to_string();
    }
    let normalized_path = path_part.trim_end_matches('/');
    if normalized_path == WEB_SIGN_IN_PATH || normalized_path.ends_with(WEB_SIGN_IN_PATH) {
        return "/".to_string();
    }
    match query_part {
        Some(q) if !q.is_empty() => {
            let clean_q = strip_k_from_raw_query(Some(q));
            if clean_q.is_empty() {
                path_part.to_string()
            } else {
                format!("{path_part}?{clean_q}")
            }
        }
        _ => path_part.to_string(),
    }
}

struct ParsedHttpUrl {
    scheme: String,
    authority: String,
    host: String,
    port: Option<String>,
    path: String,
    has_query_or_fragment: bool,
    has_userinfo: bool,
}

fn parse_http_url(raw: &str) -> Option<ParsedHttpUrl> {
    let s = raw.trim();
    let (scheme, rest) = s.split_once("://")?;
    let scheme_l = scheme.to_ascii_lowercase();
    if scheme_l != "http" && scheme_l != "https" {
        return None;
    }
    if rest
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let auth_end = rest
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let tail = &rest[auth_end..];
    if authority.is_empty() {
        return None;
    }
    let has_userinfo = authority.contains('@');
    let hostport = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);
    if hostport.is_empty() {
        return None;
    }
    let (host, port) = if hostport.starts_with('[') {
        let close = hostport.find(']')?;
        let ipv6_inner = &hostport[1..close];
        if ipv6_inner.is_empty() {
            return None;
        }
        let after = &hostport[close + 1..];
        let port = if after.is_empty() {
            None
        } else {
            let p = after.strip_prefix(':')?;
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some(p.to_string())
        };
        (format!("[{ipv6_inner}]"), port)
    } else {
        let colon_count = hostport.bytes().filter(|b| *b == b':').count();
        if colon_count > 1 {
            return None; // 裸 IPv6 必须加 []
        }
        match hostport.split_once(':') {
            Some((h, p)) => {
                if h.is_empty() || p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                (h.to_string(), Some(p.to_string()))
            }
            None => {
                if hostport.is_empty() {
                    return None;
                }
                (hostport.to_string(), None)
            }
        }
    };
    let path = if tail.starts_with('/') {
        let end = tail.find(|c| c == '?' || c == '#').unwrap_or(tail.len());
        tail[..end].to_string()
    } else {
        String::new()
    };
    let has_query_or_fragment = tail.contains('?') || tail.contains('#');
    Some(ParsedHttpUrl {
        scheme: scheme_l,
        authority: hostport.to_string(),
        host,
        port,
        path,
        has_query_or_fragment,
        has_userinfo,
    })
}

/// 上游 `WebURL()`（`web_artifacts.go:172`）：`MAGPIE_WEB_URL` 无 scheme 时补 `https://`，
/// 校验 http/https、无 userinfo、非空主机、无 query/fragment，去掉路径末尾 `/`。
pub fn web_url_from(magpie_web_url: Option<&str>) -> Option<String> {
    let raw = magpie_web_url.map(str::trim).filter(|s| !s.is_empty())?;
    let with_scheme = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    };
    let u = parse_http_url(&with_scheme)?;
    if u.has_userinfo || u.has_query_or_fragment || u.host.is_empty() {
        return None;
    }
    let p = u.path.trim_end_matches('/');
    Some(if p.is_empty() {
        format!("{}://{}", u.scheme, u.authority)
    } else {
        format!("{}://{}{}", u.scheme, u.authority, p)
    })
}

/// 上游 `PageAt()`：优先 `WebURL`；否则用 `MAGPIE_PUBLIC_URL` 并执行精确端口过滤公式
/// `u.Port() != "" && (u.Scheme != "https" || local_scheme_is_https)` → 拒绝。
pub fn page_at_from(
    magpie_web_url: Option<&str>,
    public_url: Option<&str>,
    local_scheme_is_https: bool,
) -> Option<String> {
    if let Some(w) = web_url_from(magpie_web_url) {
        return Some(w);
    }
    let raw = public_url.map(str::trim).filter(|s| !s.is_empty())?;
    let u = parse_http_url(raw)?;
    if u.has_userinfo || u.has_query_or_fragment || u.host.is_empty() {
        return None;
    }
    // 与上游 web.go PageAt 完全同式的布尔判定。
    if u.port.is_some() && (u.scheme != "https" || local_scheme_is_https) {
        return None;
    }
    let p = u.path.trim_end_matches('/');
    Some(if p.is_empty() {
        format!("{}://{}", u.scheme, u.authority)
    } else {
        format!("{}://{}{}", u.scheme, u.authority, p)
    })
}

/// 上游 `webMountPath()`：取 `PageAt` 的路径前缀作为反代挂载子路径（如 `"/magpie-sub"`，根为 `""`）。
pub fn web_mount_path_from(
    magpie_web_url: Option<&str>,
    public_url: Option<&str>,
    local_scheme_is_https: bool,
) -> String {
    let Some(page) = page_at_from(magpie_web_url, public_url, local_scheme_is_https) else {
        return String::new();
    };
    let Some((_, rest)) = page.split_once("://") else {
        return String::new();
    };
    let path = rest.find('/').map(|i| &rest[i..]).unwrap_or("");
    let trimmed = path.trim_end_matches('/');
    if trimmed.starts_with("//") || trimmed == "/" {
        return String::new();
    }
    // 安全字符收敛（不含 * { } 等 axum 路由特殊字符）
    trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | '~'))
        .collect()
}

/// 将本地路径拼上挂载前缀；若已带挂载前缀则不重复拼接。
pub fn mount_url(mount_path: &str, local_path: &str) -> String {
    let mount = mount_path.trim().trim_end_matches('/');
    let lp = if local_path.starts_with('/') {
        local_path.to_string()
    } else {
        format!("/{local_path}")
    };
    if mount.is_empty() {
        return lp;
    }
    if lp == mount || lp.starts_with(&format!("{mount}/")) {
        return lp;
    }
    format!("{mount}{lp}")
}

// ---------------------------------------------------------------------------
// 纯函数：lazycat 登录校验
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebSignInMode {
    KeyOnly,
    LazyCat,
}

/// `MAGPIE_WEB_SIGN_IN` 配置校验：空 → `KeyOnly`；`"lazycat"` 要求 `LAZYCAT_APP_DOMAIN` 非空；其它拒绝。
pub fn web_sign_in_mode_from(
    raw: Option<&str>,
    lazycat_app_domain: Option<&str>,
) -> Result<WebSignInMode, PortalError> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(WebSignInMode::KeyOnly),
        Some("lazycat") => {
            let has_domain = lazycat_app_domain
                .map(str::trim)
                .is_some_and(|s| !s.is_empty());
            if !has_domain {
                return Err(PortalError::bad_request(
                    "web_lazycat_domain_missing",
                    "MAGPIE_WEB_SIGN_IN=lazycat 需要同时设置 LAZYCAT_APP_DOMAIN",
                ));
            }
            Ok(WebSignInMode::LazyCat)
        }
        Some(other) => Err(PortalError::bad_request(
            "web_sign_in_mode_invalid",
            format!("不支持的 Web 登录模式 {other:?}（仅支持空或 lazycat）"),
        )),
    }
}

/// 上游 `boxPeer`：剥离可选端口后，IP 必须是私网（10/8、172.16/12、192.168/16、fc00::/7）、
/// 回环或链路本地单播（169.254/16、fe80::/10），公网与不可解析地址一律拒绝。
pub fn box_peer_is_private(peer: &str) -> bool {
    let s = peer.trim();
    let host = if let Ok(addr) = s.parse::<std::net::SocketAddr>() {
        addr.ip()
    } else if let Some(stripped) = s
        .strip_prefix('[')
        .and_then(|x| x.split_once(']'))
        .map(|x| x.0)
    {
        match stripped.parse::<IpAddr>() {
            Ok(ip) => ip,
            Err(_) => return false,
        }
    } else {
        match s.parse::<IpAddr>() {
            Ok(ip) => ip,
            Err(_) => return false,
        }
    };
    match host {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_private() || v4.is_loopback() || (o[0] == 169 && o[1] == 254) // IPv4 link-local unicast
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                let o = v4.octets();
                return v4.is_private() || v4.is_loopback() || (o[0] == 169 && o[1] == 254);
            }
            let seg = v6.segments();
            (seg[0] & 0xfe00) == 0xfc00 // ULA fc00::/7（对齐 Go netip IsPrivate）
                || v6.is_loopback()
                || (seg[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
        }
    }
}

/// 上游 `boxFetched`：Fetch Metadata 校验（同源或直接导航允许；跨站脚本/iframe 或缺失 Sec-Fetch-Site 拒绝）。
fn box_fetched(method: &Method, headers: &HeaderMap) -> Result<(), &'static str> {
    let site = headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    match site {
        "same-origin" | "none" => Ok(()),
        "same-site" | "cross-site" => {
            let mode = headers
                .get("sec-fetch-mode")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            let dest = headers
                .get("sec-fetch-dest")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if mode == "navigate"
                && dest == "document"
                && (*method == Method::GET || *method == Method::HEAD)
            {
                Ok(())
            } else {
                Err("fetch_site_cross_page")
            }
        }
        "" => Err("fetch_site_missing"),
        _ => Err("fetch_site_unrecognized"),
    }
}

/// 上游 `lazyCatSignIn` 完整判定：私网来源 + 三个 `X-HC-*` 头各恰好一次 + 非空账号 + `ADMIN` 角色 +
/// `X-HC-Source == client` + `boxFetched` 通过。
pub fn lazy_cat_sign_in_allowed(
    method: &Method,
    headers: &HeaderMap,
    peer_addr: &str,
) -> Result<(), &'static str> {
    if !box_peer_is_private(peer_addr) {
        return Err("peer_not_private");
    }
    for h in ["x-hc-user-id", "x-hc-user-role", "x-hc-source"] {
        if headers.get_all(h).iter().count() != 1 {
            return Err("header_not_exactly_once");
        }
    }
    let user = headers
        .get("x-hc-user-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let role = headers
        .get("x-hc-user-role")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let from = headers
        .get("x-hc-source")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if user.is_empty() {
        return Err("no_box_account");
    }
    if role != "ADMIN" {
        return Err("role_not_admin");
    }
    if from != "client" {
        return Err("source_not_client");
    }
    box_fetched(method, headers)
}

// ---------------------------------------------------------------------------
// Web 登录壳状态与 axum 中间件 / Router
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct WebShellConfig {
    pub web_key: String,
    pub fixed_key: bool,
    pub cookie_name: String,
    pub mount_path: String,
    pub sign_in_mode: WebSignInMode,
    pub lazycat_app_domain: Option<String>,
    pub secure_cookies: bool,
}

struct WebShellInner {
    current_key: RwLock<String>,
    config: WebShellConfig,
}

/// 可克隆的 Web 登录壳状态（内部 `RwLock` 保存当前 key，`rotate_key` 后旧 cookie 立即失效）。
#[derive(Clone)]
pub struct WebShellState {
    inner: Arc<WebShellInner>,
}

impl WebShellState {
    pub fn new(mut config: WebShellConfig) -> Result<Self, PortalError> {
        check_web_key(&config.web_key)?;
        config.mount_path = config.mount_path.trim().trim_end_matches('/').to_string();
        if !config.mount_path.is_empty()
            && (!config.mount_path.starts_with('/')
                || config.mount_path.contains("..")
                || config.mount_path.contains('{')
                || config.mount_path.contains('}')
                || config.mount_path.contains('*')
                || config.mount_path.contains(' '))
        {
            return Err(PortalError::bad_request(
                "web_mount_invalid",
                "Web 子路径挂载前缀非法",
            ));
        }
        if config.cookie_name.trim().is_empty()
            || !config
                .cookie_name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(PortalError::bad_request(
                "web_cookie_name_invalid",
                "cookie 名非法",
            ));
        }
        Ok(Self {
            inner: Arc::new(WebShellInner {
                current_key: RwLock::new(config.web_key.clone()),
                config,
            }),
        })
    }

    pub fn current_key(&self) -> String {
        self.inner
            .current_key
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// 轮换 Web key（模拟修改 `MAGPIE_WEB_KEY` 后重启）：旧 key 与所有旧 cookie 立即失效。
    pub fn rotate_key(&self, new_key: &str) -> Result<(), PortalError> {
        check_web_key(new_key)?;
        let mut guard = self
            .inner
            .current_key
            .write()
            .unwrap_or_else(|p| p.into_inner());
        *guard = new_key.to_string();
        Ok(())
    }

    pub fn mount_path(&self) -> &str {
        &self.inner.config.mount_path
    }

    pub fn cookie_name(&self) -> &str {
        &self.inner.config.cookie_name
    }

    fn sign_in_url(&self, back: Option<&str>) -> String {
        let base = mount_url(&self.inner.config.mount_path, WEB_SIGN_IN_PATH);
        match back.filter(|b| !b.is_empty() && *b != "/") {
            Some(b) => format!("{base}?back={}", percent_encode_component(b)),
            None => base,
        }
    }
}

/// 守卫中间件：保护传入 `inner` Router 的全部路由（验证 cookie / `?k=` / lazycat / CSRF）。
pub fn wrap_protected(inner: Router, state: WebShellState) -> Router {
    inner.layer(axum::middleware::from_fn_with_state(state, web_guard_mw))
}

/// 受保护应用整体挂载到 `state.mount_path()` 子路径（同时匹配 `<mount>`、`<mount>/` 与其下所有子路由）。
/// 使用 `nest_service` 避免 axum `nest` 对内部 `/` 路由只匹配无尾斜杠 `<mount>` 的根路径差异。
pub fn mount_protected(inner: Router, state: WebShellState) -> Router {
    let mount = state.mount_path().to_string();
    let wrapped = wrap_protected(inner, state);
    if mount.is_empty() {
        return wrapped;
    }
    Router::new().nest_service(&mount, wrapped)
}

async fn web_guard_mw(State(state): State<WebShellState>, req: Request, next: Next) -> Response {
    let key = state.current_key();
    if key.is_empty() {
        return next.run(req).await;
    }
    let headers = req.headers().clone();
    let method = req.method().clone();
    let raw_path = req.uri().path().to_string();
    let raw_query = req.uri().query().map(str::to_string);
    let mount = state.inner.config.mount_path.clone();

    // 计算去掉挂载前缀后的本地路径（反向代理子路径场景）。
    let local_path = if !mount.is_empty() {
        if raw_path == mount {
            "/".to_string()
        } else if let Some(rest) = raw_path.strip_prefix(&format!("{mount}/")) {
            format!("/{rest}")
        } else {
            raw_path.clone()
        }
    } else {
        raw_path.clone()
    };

    // 1) lazycat 登录模式：先试上游 box 签入头；通过则放行（仍做同源检查）。
    if state.inner.config.sign_in_mode == WebSignInMode::LazyCat {
        let peer = peer_string_from_req(&req).unwrap_or_default();
        if lazy_cat_sign_in_allowed(&method, &headers, &peer).is_ok() {
            return next.run(req).await;
        }
    }

    // 2) Cookie 会话验证。
    let cookie_header = headers.get(header::COOKIE).and_then(|v| v.to_str().ok());
    if session_cookie_matches(cookie_header, &state.inner.config.cookie_name, &key) {
        // 已登录浏览器请求仍需防跨站 CSRF（非 GET/HEAD/OPTIONS 且 Origin/Fetch-Site 跨站 → 403）。
        if let Err(err) = check_browser_same_origin(&method, &headers) {
            return err.into_response();
        }
        return next.run(req).await;
    }

    // 3) `?k=` 参数处理：无论 key 是否匹配都重定向去掉 `k`（不让错误 key 留在地址栏）。
    let k_vals: Vec<String> = query_pairs(raw_query.as_deref())
        .into_iter()
        .filter(|(k, _)| k == "k")
        .map(|(_, v)| v)
        .collect();
    if k_vals.len() == 1 {
        let candidate = &k_vals[0];
        let clean_q = strip_k_from_raw_query(raw_query.as_deref());
        let clean_local = if clean_q.is_empty() {
            local_path.clone()
        } else {
            format!("{local_path}?{clean_q}")
        };
        let target = mount_url(&mount, &safe_local_back(&clean_local));
        if constant_time_eq_bytes(candidate.as_bytes(), key.as_bytes()) {
            let secure = state.inner.config.secure_cookies || forwarded_https(&headers);
            let cookie_val = build_set_cookie(&state.inner.config.cookie_name, &key, secure);
            return (
                StatusCode::SEE_OTHER,
                [
                    (header::LOCATION.as_str(), target.as_str()),
                    (header::SET_COOKIE.as_str(), cookie_val.as_str()),
                    (header::CACHE_CONTROL.as_str(), "no-store"),
                ],
            )
                .into_response();
        }
        // 错误的 k：同样 303 去 k 且不下发 cookie（上游 `webGuard` 行为），浏览器随后看到未登录响应。
        return (
            StatusCode::SEE_OTHER,
            [
                (header::LOCATION.as_str(), target.as_str()),
                (header::CACHE_CONTROL.as_str(), "no-store"),
            ],
        )
            .into_response();
    }

    // 4) 未登录：浏览器页面请求 303 跳登录页；API/非安全方法返回 401 JSON。
    let wants_json = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|a| a.contains("application/json") && !a.contains("text/html"));
    if (method == Method::GET || method == Method::HEAD) && !wants_json {
        let back_local = if let Some(q) = raw_query.as_deref().filter(|s| !s.is_empty()) {
            format!("{local_path}?{q}")
        } else {
            local_path.clone()
        };
        let loc = state.sign_in_url(Some(&back_local));
        return (
            StatusCode::SEE_OTHER,
            [
                (header::LOCATION.as_str(), loc.as_str()),
                (header::CACHE_CONTROL.as_str(), "no-store"),
            ],
        )
            .into_response();
    }

    PortalError::unauthorized(
        "web_auth_required",
        "需要 Web 登录（通过 ?k= 链接或登录页输入密钥）",
    )
    .into_response()
}

/// `/_magpie/sign-in` 登录壳 Router（`Router<()>`，可直接 `.merge`）。
/// 若配置了非空 `mount_path`，同时挂载 `<mount>/_magpie/sign-in` 以便反向代理子路径直达。
pub fn router(state: WebShellState) -> Router {
    let base = Router::new()
        .route(
            WEB_SIGN_IN_PATH,
            get(sign_in_get_handler).post(sign_in_post_handler),
        )
        .with_state(state.clone());
    let mount = state.mount_path().to_string();
    if mount.is_empty() || mount == "/" {
        return base;
    }
    let nested = Router::new()
        .route(
            WEB_SIGN_IN_PATH,
            get(sign_in_get_handler).post(sign_in_post_handler),
        )
        .with_state(state);
    // nest 内部已剥离 mount 前缀，因此中间件读取到的 path 是本地路径；登录 URL 生成仍带 mount。
    let nested_mount = Router::new().nest(&mount, nested);
    base.merge(nested_mount)
}

async fn sign_in_get_handler(State(state): State<WebShellState>, req: Request) -> Response {
    let pairs = query_pairs(req.uri().query());
    let back = pairs
        .iter()
        .find(|(k, _)| k == "back")
        .map(|(_, v)| safe_local_back(v))
        .unwrap_or_else(|| "/".to_string());
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (
                header::HeaderName::from_static("x-content-type-options"),
                "nosniff",
            ),
        ],
        Html(render_sign_in_html(&state, &back, None, StatusCode::OK)),
    )
        .into_response()
}

async fn sign_in_post_handler(State(state): State<WebShellState>, req: Request) -> Response {
    let headers = req.headers().clone();
    // 同源校验：登录 POST 同样拒绝跨站表单提交（CSRF）。
    if let Err(err) = check_browser_same_origin(req.method(), &headers) {
        return err.into_response();
    }
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = match axum::body::to_bytes(req.into_body(), MAX_SIGN_IN_BODY_BYTES).await {
        Ok(b) => b,
        Err(_) => {
            return (
                [(header::CACHE_CONTROL, "no-store")],
                Html(render_sign_in_html(
                    &state,
                    "/",
                    Some("请求体过大"),
                    StatusCode::BAD_REQUEST,
                )),
            )
                .into_response();
        }
    };

    let (key_input, back_raw): (String, String) =
        if content_type.contains("application/json") || bytes.first() == Some(&b'{') {
            match serde_json::from_slice::<serde_json::Value>(&bytes) {
                Ok(v) => (
                    v.get("key")
                        .and_then(|k| k.as_str())
                        .unwrap_or("")
                        .to_string(),
                    v.get("back")
                        .and_then(|b| b.as_str())
                        .unwrap_or("/")
                        .to_string(),
                ),
                Err(_) => (String::new(), "/".to_string()),
            }
        } else {
            match parse_form_urlencoded(&bytes) {
                Ok(pairs) => {
                    let key = pairs
                        .iter()
                        .find(|(k, _)| k == "key")
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default();
                    let back = pairs
                        .iter()
                        .find(|(k, _)| k == "back")
                        .map(|(_, v)| v.clone())
                        .unwrap_or_else(|| "/".to_string());
                    (key, back)
                }
                Err(_) => (String::new(), "/".to_string()),
            }
        };

    let current = state.current_key();
    if !key_input.is_empty() && constant_time_eq_bytes(key_input.as_bytes(), current.as_bytes()) {
        let target = mount_url(state.mount_path(), &safe_local_back(&back_raw));
        let secure = state.inner.config.secure_cookies || forwarded_https(&headers);
        let cookie = build_set_cookie(state.cookie_name(), &current, secure);
        return (
            StatusCode::SEE_OTHER,
            [
                (header::LOCATION.as_str(), target.as_str()),
                (header::SET_COOKIE.as_str(), cookie.as_str()),
                (header::CACHE_CONTROL.as_str(), "no-store"),
            ],
        )
            .into_response();
    }

    // 失败：401 登录页（不回显 key，不设置 cookie，不 302 跳转泄露）。
    let safe_back = safe_local_back(&back_raw);
    let mut resp = (
        [
            (header::CACHE_CONTROL, "no-store"),
            (
                header::HeaderName::from_static("x-content-type-options"),
                "nosniff",
            ),
        ],
        Html(render_sign_in_html(
            &state,
            &safe_back,
            Some("密钥不正确，请核对后重试"),
            StatusCode::UNAUTHORIZED,
        )),
    )
        .into_response();
    *resp.status_mut() = StatusCode::UNAUTHORIZED;
    resp
}

fn render_sign_in_html(
    state: &WebShellState,
    back: &str,
    why: Option<&str>,
    _status: StatusCode,
) -> String {
    let action = html_escape(&mount_url(state.mount_path(), WEB_SIGN_IN_PATH));
    let back_esc = html_escape(back);
    let why_html = why
        .map(|w| format!("<p class=\"err\" role=\"alert\">{}</p>", html_escape(w)))
        .unwrap_or_default();
    format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>登录 · 网关管理</title><style>body{{font-family:system-ui,sans-serif;max-width:28rem;margin:4rem auto;padding:1rem;color:#182230}}form{{display:grid;gap:.8rem}}input,button{{font:inherit;padding:.6rem .8rem;border-radius:.5rem;border:1px solid #cbd5e1}}button{{background:#0f172a;color:#fff;cursor:pointer}}.err{{color:#b42318}}</style></head><body><h1>管理页登录</h1>{why_html}<form method=\"post\" action=\"{action}\"><input type=\"hidden\" name=\"back\" value=\"{back_esc}\"><label>管理密钥<br><input type=\"password\" name=\"key\" autocomplete=\"off\" required autofocus></label><button type=\"submit\">登录</button></form></body></html>"
    )
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn check_browser_same_origin(method: &Method, headers: &HeaderMap) -> Result<(), PortalError> {
    if *method == Method::GET || *method == Method::HEAD || *method == Method::OPTIONS {
        // 跨站导航 GET 允许读取页面本身（由 cookie SameSite=Lax 与只读性保证），不做写拦截。
        return Ok(());
    }
    let site = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok());
    if site.is_some_and(|s| s != "same-origin" && s != "none") {
        return Err(PortalError::forbidden(
            "web_cross_site_forbidden",
            "跨站来源请求被拒绝",
        ));
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if origin == "null" || !origin_authority_matches_host(origin, headers) {
            return Err(PortalError::forbidden(
                "web_cross_site_forbidden",
                "Origin 与 Host 不一致",
            ));
        }
    }
    Ok(())
}

pub(crate) fn origin_authority_matches_host(origin: &str, headers: &HeaderMap) -> bool {
    if origin == "null" {
        return false;
    }
    let Some((scheme, rest)) = origin.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let auth = rest
        .split(|c| c == '/' || c == '?' || c == '#')
        .next()
        .unwrap_or("");
    if auth.is_empty() || auth.contains('@') || auth.contains(char::is_whitespace) {
        return false;
    }
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let scheme_l = scheme.to_ascii_lowercase();
    canonical_authority(auth, &scheme_l).eq_ignore_ascii_case(&canonical_authority(host, &scheme_l))
}

fn canonical_authority(authority: &str, scheme: &str) -> String {
    let a = authority.trim().to_ascii_lowercase();
    if scheme == "http" {
        a.strip_suffix(":80").unwrap_or(&a).to_string()
    } else if scheme == "https" {
        a.strip_suffix(":443").unwrap_or(&a).to_string()
    } else {
        a
    }
}

fn forwarded_https(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("https"))
}

fn peer_string_from_req(req: &Request) -> Option<String> {
    if let Some(ci) = req.extensions().get::<ConnectInfo<std::net::SocketAddr>>() {
        return Some(ci.0.to_string());
    }
    req.headers()
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{HeaderValue, Request as HttpRequest, StatusCode};
    use tower::ServiceExt;

    fn protected_app(state: WebShellState) -> Router {
        let protected = Router::new()
            .route("/", get(|| async { "PRIVATE_OK" }))
            .route(
                "/api/ping",
                get(|| async { "API_PONG" }).post(|| async { "API_POST_OK" }),
            );
        let wrapped = wrap_protected(protected, state.clone());
        // 合并登录页路由（root + 可选子路径 mount）
        wrapped.merge(router(state))
    }

    fn test_state(mount: &str, mode: WebSignInMode) -> WebShellState {
        WebShellState::new(WebShellConfig {
            web_key: "initial-web-key-0123456789".into(),
            fixed_key: true,
            cookie_name: web_cookie_name(8080),
            mount_path: mount.into(),
            sign_in_mode: mode,
            lazycat_app_domain: Some("lazycat.cloud".into()),
            secure_cookies: false,
        })
        .unwrap()
    }

    fn cookie_pair_from_set_cookie(set_cookie: &str) -> String {
        set_cookie.split(';').next().unwrap_or("").to_string()
    }

    #[test]
    fn web_key_and_runkey_and_cookie_helpers() {
        assert!(check_web_key("short").is_err());
        assert!(check_web_key("has space inside 123").is_err());
        assert!(check_web_key("中文中文中文中文中文").is_err());
        assert!(check_web_key("valid-key_1234567.~").is_ok());
        let nk = new_web_key();
        assert_eq!(nk.len(), 32);
        assert!(check_web_key(&nk).is_ok());

        // runKey：32 位小写 hex 且无 MAGPIE_WEB_KEY 时采用，fixed=false
        let rk = "a".repeat(32);
        let (k, fixed) = resolve_web_key(Some(&rk), None).unwrap();
        assert_eq!(k, rk);
        assert!(!fixed);
        // 固定 key 优先于 runKey
        let (k2, fixed2) = resolve_web_key(Some(&rk), Some("my-fixed-web-key-123")).unwrap();
        assert_eq!(k2, "my-fixed-web-key-123");
        assert!(fixed2);
        // 非法 runKey（非 32 位小写 hex）忽略并生成新 key
        let (k3, f3) = resolve_web_key(Some("BAD-UPPER-RUNKEY"), None).unwrap();
        assert_ne!(k3, "BAD-UPPER-RUNKEY");
        assert!(!f3);

        // Cookie 提取与常数时间比对
        let ch = "other=1; magpie_web_8080=valA; magpie_web_8080=valB";
        assert_eq!(
            extract_named_cookies(Some(ch), "magpie_web_8080"),
            vec!["valA", "valB"]
        );
        assert!(session_cookie_matches(Some(ch), "magpie_web_8080", "valB"));
        assert!(!session_cookie_matches(Some(ch), "magpie_web_8080", "valC"));
        assert!(!session_cookie_matches(Some(ch), "magpie_web_8080", ""));

        assert_eq!(
            strip_k_from_raw_query(Some("a=1&k=sec&b=two&K=keep")),
            "a=1&b=two&K=keep"
        );
        assert_eq!(strip_k_from_raw_query(Some("k=sec")), "");
        assert_eq!(safe_local_back("//evil.example/x"), "/");
        assert_eq!(safe_local_back("https://evil.example/"), "/");
        assert_eq!(safe_local_back("/\\evil.example"), "/");
        assert_eq!(safe_local_back(WEB_SIGN_IN_PATH), "/");
        assert_eq!(safe_local_back("/foo?k=secret&x=1"), "/foo?x=1");
        assert_eq!(safe_local_back("/ok?x=1"), "/ok?x=1");
    }

    #[tokio::test]
    async fn query_k_cookie_redirect_and_wrong_k_stripped() {
        let state = test_state("", WebSignInMode::KeyOnly);
        let app = protected_app(state.clone());

        // 正确 ?k= → 303 去 k 保留其它 query + 下发 HttpOnly SameSite=Lax cookie
        let resp = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("GET")
                    .uri("/?k=initial-web-key-0123456789&tab=keys")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::SEE_OTHER);
        let loc = resp
            .headers()
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert_eq!(loc, "/?tab=keys");
        assert!(!loc.contains("k="));
        let set_cookie = resp
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("SameSite=Lax"));
        assert!(!set_cookie.contains("Secure")); // secure=false
        let pair = cookie_pair_from_set_cookie(&set_cookie);

        // 携带 cookie 请求受保护页 → 200 PRIVATE_OK
        let authed = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("GET")
                    .uri("/")
                    .header(header::COOKIE, &pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(authed.status(), StatusCode::OK);
        let body = axum::body::to_bytes(authed.into_body(), 4096)
            .await
            .unwrap();
        assert_eq!(&body[..], b"PRIVATE_OK");

        // 未登录且无 k → 303 跳登录页（不返回受保护内容）
        let unauth = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("GET")
                    .uri("/")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::SEE_OTHER);
        assert!(unauth
            .headers()
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with(WEB_SIGN_IN_PATH));

        // 错误的 ?k= → 303 去 k 且不下发 cookie、Location 不泄露错误 key
        let bad_k = app
            .oneshot(
                HttpRequest::builder()
                    .method("GET")
                    .uri("/?k=wrong-secret-key-9999")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_k.status(), StatusCode::SEE_OTHER);
        assert!(bad_k.headers().get(header::SET_COOKIE).is_none());
        let loc_bad = bad_k
            .headers()
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap();
        assert_eq!(loc_bad, "/");
        assert!(!loc_bad.contains("wrong-secret-key-9999"));
    }

    #[tokio::test]
    async fn rotation_invalidates_old_cookie_and_sign_in_page_and_post() {
        let state = test_state("", WebSignInMode::KeyOnly);
        let app = protected_app(state.clone());
        let old_cookie = format!("{}=initial-web-key-0123456789", state.cookie_name());

        // 初始旧 cookie 可用
        let r0 = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .uri("/")
                    .header(header::COOKIE, &old_cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r0.status(), StatusCode::OK);

        // 修改 key → 旧 cookie 立即失效并 303 跳登录
        state.rotate_key("brand-new-web-key-987654321").unwrap();
        let r1 = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .uri("/")
                    .header(header::COOKIE, &old_cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r1.status(), StatusCode::SEE_OTHER);
        let login_loc = r1
            .headers()
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(login_loc.starts_with(WEB_SIGN_IN_PATH));
        assert!(!login_loc.contains("initial-web-key"));

        // 跟随 Location 拿到登录 HTML 页（200，含表单且不含任何明文 key）
        let login_get = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("GET")
                    .uri(&login_loc)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login_get.status(), StatusCode::OK);
        let login_html = String::from_utf8(
            axum::body::to_bytes(login_get.into_body(), 65536)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(login_html.contains("<form"));
        assert!(!login_html.contains("brand-new-web-key-987654321"));

        // POST 错误口令（旧 key）→ 401 且不设置登录 cookie
        let bad_post = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("POST")
                    .uri(WEB_SIGN_IN_PATH)
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from("key=initial-web-key-0123456789&back=/"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_post.status(), StatusCode::UNAUTHORIZED);
        assert!(bad_post.headers().get(header::SET_COOKIE).is_none());

        // POST 正确新 key + 恶意开放跳转 back=//evil.com → 303 回安全 "/"，cookie 可用
        let ok_post = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("POST")
                    .uri(WEB_SIGN_IN_PATH)
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from(
                        "key=brand-new-web-key-987654321&back=//evil.com",
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ok_post.status(), StatusCode::SEE_OTHER);
        assert_eq!(ok_post.headers().get(header::LOCATION).unwrap(), "/");
        let new_cookie = cookie_pair_from_set_cookie(
            ok_post
                .headers()
                .get(header::SET_COOKIE)
                .unwrap()
                .to_str()
                .unwrap(),
        );
        let with_new = app
            .oneshot(
                HttpRequest::builder()
                    .uri("/")
                    .header(header::COOKIE, &new_cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(with_new.status(), StatusCode::OK);
    }

    #[test]
    fn lazycat_pure_rules_and_cross_site_post() {
        assert!(web_sign_in_mode_from(None, None).unwrap() == WebSignInMode::KeyOnly);
        assert!(web_sign_in_mode_from(Some("lazycat"), None).is_err());
        assert!(web_sign_in_mode_from(Some("lazycat"), Some("box.lazycat.cloud")).is_ok());
        assert!(web_sign_in_mode_from(Some("oauth"), Some("box")).is_err());

        assert!(box_peer_is_private("192.168.1.5:1234"));
        assert!(box_peer_is_private("10.1.2.3"));
        assert!(box_peer_is_private("172.20.1.2"));
        assert!(box_peer_is_private("127.0.0.1:9999"));
        assert!(box_peer_is_private("169.254.1.2"));
        assert!(box_peer_is_private("[fc00::1]:8080"));
        assert!(box_peer_is_private("fe80::1"));
        assert!(box_peer_is_private("::ffff:192.168.0.9"));
        assert!(!box_peer_is_private("8.8.8.8"));
        assert!(!box_peer_is_private("100.64.0.1")); // CGNAT 非 RFC1918 私网（与 Go IsPrivate 一致）
        assert!(!box_peer_is_private("not-an-ip"));

        let build_headers = || {
            let mut h = HeaderMap::new();
            h.insert("x-hc-user-id", HeaderValue::from_static("u-123"));
            h.insert("x-hc-user-role", HeaderValue::from_static("ADMIN"));
            h.insert("x-hc-source", HeaderValue::from_static("client"));
            h.insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
            h
        };
        let h = build_headers();
        assert!(lazy_cat_sign_in_allowed(&Method::GET, &h, "192.168.1.5:123").is_ok());
        assert!(lazy_cat_sign_in_allowed(&Method::GET, &h, "8.8.8.8").is_err());

        let mut non_admin = build_headers();
        non_admin.insert("x-hc-user-role", HeaderValue::from_static("USER"));
        assert_eq!(
            lazy_cat_sign_in_allowed(&Method::GET, &non_admin, "192.168.1.5"),
            Err("role_not_admin")
        );

        let mut dup = build_headers();
        dup.append("x-hc-user-id", HeaderValue::from_static("evil-second"));
        assert_eq!(
            lazy_cat_sign_in_allowed(&Method::GET, &dup, "192.168.1.5"),
            Err("header_not_exactly_once")
        );

        let mut cross = build_headers();
        cross.insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
        assert!(lazy_cat_sign_in_allowed(&Method::POST, &cross, "192.168.1.5").is_err());

        // lazycat 模式端到端：私网 + 合法 X-HC 头无 cookie 也可访问受保护页
        let state = test_state("", WebSignInMode::LazyCat);
        let mw_app = wrap_protected(Router::new().route("/", get(|| async { "LZ_OK" })), state);
        let h2 = build_headers();
        let mut http_req = HttpRequest::builder()
            .uri("/")
            .method("GET")
            .body(Body::empty())
            .unwrap();
        http_req.extensions_mut().insert(ConnectInfo(
            "192.168.1.50:2345".parse::<std::net::SocketAddr>().unwrap(),
        ));
        for k in [
            "x-hc-user-id",
            "x-hc-user-role",
            "x-hc-source",
            "sec-fetch-site",
        ] {
            http_req.headers_mut().insert(k, h2.get(k).unwrap().clone());
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let resp = rt.block_on(async {
            // 重新构造标准 HttpRequest 类型（tower oneshot 需要 axum Body）
            let mut r = HttpRequest::builder()
                .uri("/")
                .method("GET")
                .body(Body::empty())
                .unwrap();
            r.extensions_mut().insert(ConnectInfo(
                "192.168.1.50:2345".parse::<std::net::SocketAddr>().unwrap(),
            ));
            for k in [
                "x-hc-user-id",
                "x-hc-user-role",
                "x-hc-source",
                "sec-fetch-site",
            ] {
                r.headers_mut().insert(k, h2.get(k).unwrap().clone());
            }
            mw_app.clone().oneshot(r).await.unwrap()
        });
        assert_eq!(resp.status(), StatusCode::OK);
        let _ = mw_app;
        let _ = http_req;

        // 已登录 cookie + 跨站 POST → 403 拒绝（CSRF）
        let plain = test_state("", WebSignInMode::KeyOnly);
        let cookie = format!("{}=initial-web-key-0123456789", plain.cookie_name());
        let cross_post = rt
            .block_on(
                protected_app(plain).oneshot(
                    HttpRequest::builder()
                        .method("POST")
                        .uri("/api/ping")
                        .header(header::COOKIE, cookie)
                        .header("sec-fetch-site", "cross-site")
                        .header(header::ORIGIN, "https://evil.example")
                        .body(Body::empty())
                        .unwrap(),
                ),
            )
            .unwrap();
        assert_eq!(cross_post.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn subpath_mount_and_web_url_page_at_rules() {
        // WebURL：默认补 https，去尾斜杠，拒绝 userinfo / query
        assert_eq!(
            web_url_from(Some("example.com/magpie-sub/")).as_deref(),
            Some("https://example.com/magpie-sub")
        );
        assert_eq!(web_url_from(Some("https://user:pw@example.com/x")), None);
        assert_eq!(web_url_from(Some("https://example.com/x?y=1")), None);
        assert_eq!(web_url_from(Some("ftp://example.com")), None);

        // PageAt / webMountPath 端口条件精确公式：port.is_some() && (scheme != https || local_scheme_is_https)
        assert_eq!(
            page_at_from(None, Some("http://example.com:8080/sub"), false),
            None // http 带显式端口 → 拒绝
        );
        assert_eq!(
            page_at_from(None, Some("https://example.com:443/sub"), false).as_deref(),
            Some("https://example.com:443/sub") // https 带端口但本地网关是 http（TLS 终结反代）→ 允许
        );
        assert_eq!(
            page_at_from(None, Some("https://example.com:8443/sub"), true),
            None // 本地网关本身是 https 且带显式端口 → 拒绝（上游公式）
        );
        assert_eq!(
            page_at_from(None, Some("https://example.com/sub/"), true).as_deref(),
            Some("https://example.com/sub")
        );
        assert_eq!(
            web_mount_path_from(Some("https://example.com/magpie-sub/"), None, false),
            "/magpie-sub"
        );
        assert_eq!(web_mount_path_from(None, None, false), "");
        assert_eq!(mount_url("/magpie-sub", "/"), "/magpie-sub/");
        assert_eq!(mount_url("/magpie-sub", "/magpie-sub/"), "/magpie-sub/");

        // 子路径模式下的登录与 ?k= 跳转：Location 必须带 `/magpie-sub` 前缀且不含 k
        let state = test_state("/magpie-sub", WebSignInMode::KeyOnly);
        let protected = Router::new().route("/", get(|| async { "SUB_OK" }));
        let app = Router::new()
            .merge(mount_protected(protected, state.clone()))
            .merge(router(state));

        let r = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("GET")
                    .uri("/magpie-sub/?k=initial-web-key-0123456789")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::SEE_OTHER);
        assert_eq!(r.headers().get(header::LOCATION).unwrap(), "/magpie-sub/");
        let cookie = cookie_pair_from_set_cookie(
            r.headers()
                .get(header::SET_COOKIE)
                .unwrap()
                .to_str()
                .unwrap(),
        );

        // 带 cookie 访问子路径根 → 200 SUB_OK
        let r2 = app
            .clone()
            .oneshot(
                HttpRequest::builder()
                    .method("GET")
                    .uri("/magpie-sub/")
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r2.status(), StatusCode::OK);

        // 子路径下的登录 POST 端点可用
        let post_sub = app
            .oneshot(
                HttpRequest::builder()
                    .method("POST")
                    .uri("/magpie-sub/_magpie/sign-in")
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from(
                        "key=initial-web-key-0123456789&back=/magpie-sub/",
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(post_sub.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            post_sub.headers().get(header::LOCATION).unwrap(),
            "/magpie-sub/"
        );
    }
}
