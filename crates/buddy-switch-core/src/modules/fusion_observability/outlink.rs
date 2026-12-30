//! FP-28 · 外链隐私清洗与安全打开策略（MG-26-01 外链隐私侧）。
//!
//! 纯 Rust 无正则实现：危险 scheme 混淆拦截、追踪参数剥离、私网 / 回环 / 变形 IP
//! 识别、隐私中转包装链接校验。
//!
//! # 上游 / 标准锚点
//!
//! - magpie 快照 `internal/redirect/redirect.go:182-194`：同源判定只认 scheme /
//!   host / port；跨源跳转不带凭据。本模块的“internal”判定覆盖回环 / 私网 /
//!   链路本地 / CGNAT 段，避免把内网地址当外发目标。
//! - OTLP 导出端点合法性口径（`internal/settings/otel.go:39-44`）：http/https、
//!   无 userinfo / 查询 / 片段，复用于中转包装基址校验。
//! - 上游 magpie 快照未内置外链追踪参数剥离清单；本模块采用通用 Web 隐私实践
//!   清单（`utm_*` / 各广告平台点击 ID / 内部归因参数），键名小写匹配。

use std::collections::BTreeSet;

use super::err::ObsError;

/// 追踪 / 归因参数黑名单（小写匹配；其余查询参数原样保留）。
pub const TRACKED_PARAMS: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "utm_id",
    "utm_name",
    "utm_source_platform",
    "utm_creative_format",
    "utm_marketing_tactic",
    "utm_reader",
    "utm_referrer",
    "fbclid",
    "gclid",
    "gclsrc",
    "yclid",
    "msclkid",
    "twclid",
    "li_fat_id",
    "igshid",
    "mc_cid",
    "mc_eid",
    "ref",
    "ref_src",
    "ref_url",
    "aff",
    "affiliate",
    "scid",
    "sscid",
    "spm",
    "dclid",
    "gad_source",
    "mtm_source",
    "mtm_medium",
    "mtm_campaign",
    "mtm_content",
    "mtm_group",
    "mtm_kwd",
    "pk_campaign",
    "pk_source",
    "pk_medium",
    "pk_content",
    "pk_keyword",
    "_hsenc",
    "_hsmi",
    "hsctatracking",
    "vid",
    "kwd",
    "channel",
    "fb_action_ids",
    "fb_action_object_id",
];

/// 放行的 scheme 白名单。
pub const ALLOWED_SCHEMES: &[&str] = &["http", "https", "mailto"];

/// 拒绝的危险 scheme（含大小写 / 空白 / 控制字符混淆后的归一化形态）。
const DANGEROUS_SCHEMES: &[&str] = &[
    "javascript",
    "vbscript",
    "data",
    "file",
    "blob",
    "about",
    "gopher",
];

/// 外链清洗结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkOutcome {
    Safe {
        cleaned: String,
        internal: bool,
        stripped: Vec<String>,
    },
    Rejected {
        reason: String,
    },
}

fn is_tracked(name: &str) -> bool {
    TRACKED_PARAMS.contains(&name.to_ascii_lowercase().as_str())
}

/// 归一化 scheme 片段：小写、剔除内部 ASCII 空白 / 控制字符（拦截
/// `java\tscript:`、`j\navascript:` 一类混淆）。
fn normalize_scheme(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_ascii_whitespace() && !c.is_control())
        .collect::<String>()
        .to_ascii_lowercase()
}

fn split_scheme(raw: &str) -> Option<(&str, &str)> {
    let start = raw
        .bytes()
        .position(|b| b == b':')?;
    Some((&raw[..start], &raw[start + 1..]))
}

fn percent_unescape(s: &str) -> Result<String, ObsError> {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            match (hi, lo) {
                (Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                _ => return Err(ObsError::LinkRejected("非法 percent 转义".to_string())),
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).map_err(|e| ObsError::LinkRejected(e.to_string()))
}

/// 解析查询串为有序键值对。
fn parse_query(query: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    if query.is_empty() {
        return pairs;
    }
    for part in query.split('&') {
        if part.is_empty() {
            continue;
        }
        match part.split_once('=') {
            Some((k, v)) => pairs.push((k.to_string(), v.to_string())),
            None => pairs.push((part.to_string(), String::new())),
        }
    }
    pairs
}

fn rebuild_query(pairs: &[(String, String)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// 识别主机是否为回环 / 私网 / 链路本地 / CGNAT（含十进制 / 十六进制 / 八进制
/// 变形 IP）。
pub fn is_internal_host(host: &str) -> bool {
    let host = host.trim().trim_matches('[').trim_matches(']').to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") || host.ends_with(".internal") {
        return true;
    }
    // IPv6 字面量。
    if host.contains(':') {
        if host == "::1" || host == "::" {
            return true;
        }
        let h = host.split('%').next().unwrap_or("");
        if h.starts_with("fc") || h.starts_with("fd") {
            return true; // fc00::/7
        }
        if h.starts_with("fe80") || h.starts_with("fe81") || h.starts_with("fe82") || h.starts_with("fe83") {
            return true; // fe80::/10
        }
        return false;
    }
    let addr = parse_ipv4_literal(&host);
    match addr {
        Some(a) => {
            let first = a >> 24;
            let second = (a >> 16) & 0xFF;
            if first == 0 {
                return true; // 0.0.0.0/8
            }
            if first == 10 || first == 127 {
                return true; // 10/8, 127/8
            }
            if first == 169 && second == 254 {
                return true; // 169.254/16 链路本地
            }
            if first == 172 && (16..=31).contains(&second) {
                return true; // 172.16/12
            }
            if first == 192 && second == 168 {
                return true; // 192.168/16
            }
            if first == 100 && (64..=127).contains(&second) {
                return true; // 100.64.0.0/10 CGNAT
            }
            false
        }
        None => false,
    }
}

fn parse_octet(s: &str) -> Option<u32> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u32::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') {
        return u32::from_str_radix(s, 8).ok();
    }
    s.parse::<u32>().ok()
}

/// 解析 IPv4：点分四段（十进制 / 0x 十六进制 / 前导 0 八进制）或裸整数
/// （十进制 / 0x 十六进制）。
fn parse_ipv4_literal(host: &str) -> Option<u32> {
    let host = host.split(':').next().unwrap_or(host);
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() == 4 {
        let mut addr: u32 = 0;
        for p in &parts {
            let o = parse_octet(p)?;
            if o > 255 {
                return None;
            }
            addr = (addr << 8) | o;
        }
        return Some(addr);
    }
    // 裸整数（十进制 / 0x 十六进制）。
    if let Some(h) = host.strip_prefix("0x").or_else(|| host.strip_prefix("0X")) {
        return u32::from_str_radix(h, 16).ok();
    }
    host.parse::<u32>().ok()
}

/// 清洗一条外链；危险 scheme / 畸形地址直接拒绝。
pub fn clean_link(raw: &str) -> LinkOutcome {
    let trimmed = raw
        .chars()
        .skip_while(|c| c.is_ascii_whitespace() || c.is_control())
        .collect::<String>();
    if trimmed.is_empty() {
        return LinkOutcome::Rejected {
            reason: "empty_url".to_string(),
        };
    }
    let (scheme_raw, rest) = match split_scheme(&trimmed) {
        Some(v) => v,
        None => {
            return LinkOutcome::Rejected {
                reason: "missing_scheme".to_string(),
            }
        }
    };
    let scheme = normalize_scheme(scheme_raw);
    if DANGEROUS_SCHEMES.contains(&scheme.as_str()) {
        return LinkOutcome::Rejected {
            reason: "dangerous_scheme".to_string(),
        };
    }
    if !ALLOWED_SCHEMES.contains(&scheme.as_str()) {
        return LinkOutcome::Rejected {
            reason: "unsupported_scheme".to_string(),
        };
    }

    if scheme == "mailto" {
        return LinkOutcome::Safe {
            cleaned: trimmed,
            internal: false,
            stripped: Vec::new(),
        };
    }

    // http/https 必须保留 `//` authority 起始标记。
    let authority_path = match rest.strip_prefix("//") {
        Some(p) => p,
        None => {
            return LinkOutcome::Rejected {
                reason: "malformed_url".to_string(),
            }
        }
    };

    // 拆分 authority / path / query / fragment。
    let (path_query_frag, fragment) = match authority_path.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (authority_path, None),
    };
    let (authority, query) = match path_query_frag.split_once('?') {
        Some((a, q)) => (a, Some(q)),
        None => (path_query_frag, None),
    };
    if authority.contains('@') {
        return LinkOutcome::Rejected {
            reason: "userinfo_not_allowed".to_string(),
        };
    }
    let (host, port_path) = match authority.split_once(':') {
        Some((h, pp)) => (h, Some(pp)),
        None => (authority, None),
    };
    if host.is_empty() {
        return LinkOutcome::Rejected {
            reason: "empty_host".to_string(),
        };
    }
    let internal = is_internal_host(host);

    let mut stripped: Vec<String> = Vec::new();
    let mut cleaned_pairs: Vec<(String, String)> = Vec::new();
    if let Some(q) = query {
        for (k, v) in parse_query(q) {
            if is_tracked(&k) {
                stripped.push(k.clone());
            } else {
                cleaned_pairs.push((k, v));
            }
        }
    }

    let mut rebuilt = format!("{scheme}://{host}");
    if let Some(pp) = port_path {
        rebuilt.push_str(&format!(":{pp}"));
    }
    if let Some(q) = cleaned_pairs.first() {
        let _ = q;
        rebuilt.push_str("?");
        rebuilt.push_str(&rebuild_query(&cleaned_pairs));
    }
    if let Some(f) = fragment {
        rebuilt.push_str("#");
        rebuilt.push_str(f);
    }

    LinkOutcome::Safe {
        cleaned: rebuilt,
        internal,
        stripped,
    }
}

// ───────────────────────────── 中转包装链接 ─────────────────────────────

/// 把内层目标包装成 `{wrapper_base}?redirect=<urlencoded>` 隐私中转链接。
///
/// `wrapper_base` 必须是 http/https 基址、无 userinfo / 查询 / 片段；内层目标
/// 先经 [`clean_link`] 校验，危险 scheme 不允许包装。
pub fn wrap_url(inner: &str, wrapper_base: &str) -> Result<String, ObsError> {
    let base = wrapper_base.trim().trim_end_matches('/');
    let rest = base
        .split_once("://")
        .ok_or_else(|| ObsError::LinkRejected("中转基址缺少 scheme".to_string()))?;
    let scheme = rest.0;
    if scheme != "https" && scheme != "http" {
        return Err(ObsError::LinkRejected(
            "中转基址 scheme 必须为 http/https".to_string(),
        ));
    }
    let authority = rest.1;
    if authority.contains('@') || authority.contains('?') || authority.contains('#') {
        return Err(ObsError::LinkRejected(
            "中转基址不允许凭据 / 查询 / 片段".to_string(),
        ));
    }
    match clean_link(inner) {
        LinkOutcome::Safe { .. } => {}
        LinkOutcome::Rejected { reason } => {
            return Err(ObsError::LinkRejected(format!("内层目标被拒绝：{reason}")));
        }
    }
    let encoded = urlencoding::encode(inner);
    Ok(format!("{base}?redirect={encoded}"))
}

/// 从中转链接解析内层目标（`redirect=` 参数，percent-decode）。
pub fn unwrap_wrapped(url: &str) -> Option<String> {
    let (_authority, query) = match url.split_once("?") {
        Some((a, q)) => (a, q),
        None => return None,
    };
    for (k, v) in parse_query(query) {
        if k.eq_ignore_ascii_case("redirect") {
            return percent_unescape(&v).ok();
        }
    }
    None
}

/// 校验中转链接：基址安全、内层目标可清洗为 Safe。
pub fn validate_wrapper(url: &str) -> Result<(), ObsError> {
    let inner = unwrap_wrapped(url).ok_or_else(|| {
        ObsError::LinkRejected("中转链接缺少 redirect 参数".to_string())
    })?;
    match clean_link(&inner) {
        LinkOutcome::Safe { .. } => Ok(()),
        LinkOutcome::Rejected { reason } => Err(ObsError::LinkRejected(format!(
            "中转内层目标被拒绝：{reason}"
        ))),
    }
}

/// 收集一批 URL 中的追踪参数键（去重），供审计展示。
pub fn tracked_params_in(urls: &[&str]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for u in urls {
        if let LinkOutcome::Safe { stripped, .. } = clean_link(u) {
            for s in stripped {
                out.insert(s);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_schemes_pass() {
        for u in [
            "https://example.com/path",
            "http://example.com/x?a=1",
            "mailto:user@example.com",
        ] {
            match clean_link(u) {
                LinkOutcome::Safe { .. } => {}
                other => panic!("expected Safe for {u}, got {other:?}"),
            }
        }
    }

    #[test]
    fn dangerous_schemes_rejected_plain() {
        for u in [
            "javascript:alert(1)",
            "vbscript:msgbox(1)",
            "data:text/html,<b>x</b>",
            "file:///etc/passwd",
            "blob:https://example.com/123",
            "gopher://host/",
        ] {
            match clean_link(u) {
                LinkOutcome::Rejected { reason } => assert_eq!(reason, "dangerous_scheme", "{u}"),
                other => panic!("expected Rejected for {u}, got {other:?}"),
            }
        }
    }

    #[test]
    fn scheme_obfuscation_is_normalized_and_blocked() {
        for u in [
            "JavaScript:alert(1)",
            "java\tscript:alert(1)",
            "java\nscript:alert(1)",
            "  javascript:alert(1)",
            "j\0avascript:alert(1)",
            "VBScRiPt:msgbox(1)",
        ] {
            match clean_link(u) {
                LinkOutcome::Rejected { reason } => assert_eq!(reason, "dangerous_scheme", "{u}"),
                other => panic!("expected Rejected for {u:?}, got {other:?}"),
            }
        }
    }

    #[test]
    fn unsupported_scheme_rejected() {
        for u in ["ftp://example.com/", "tel:+15551234", "chrome://settings"] {
            match clean_link(u) {
                LinkOutcome::Rejected { reason } => assert_eq!(reason, "unsupported_scheme", "{u}"),
                other => panic!("expected Rejected for {u}, got {other:?}"),
            }
        }
    }

    #[test]
    fn missing_scheme_and_empty_rejected() {
        match clean_link("/relative/path") {
            LinkOutcome::Rejected { reason } => assert_eq!(reason, "missing_scheme"),
            other => panic!("expected Rejected, got {other:?}"),
        }
        match clean_link("   ") {
            LinkOutcome::Rejected { reason } => assert_eq!(reason, "empty_url"),
            other => panic!("expected Rejected, got {other:?}"),
        }
    }

    #[test]
    fn tracking_params_stripped_benign_kept() {
        let u = "https://shop.example.com/p?utm_source=newsletter&id=42&fbclid=abc&ref=home&spm=a123";
        match clean_link(u) {
            LinkOutcome::Safe { cleaned, stripped, .. } => {
                assert!(cleaned.contains("id=42"));
                assert!(!cleaned.contains("utm_source"));
                assert!(!cleaned.contains("fbclid"));
                assert!(!cleaned.contains("ref="));
                assert!(!cleaned.contains("spm="));
                assert!(stripped.contains(&"utm_source".to_string()));
                assert!(stripped.contains(&"fbclid".to_string()));
                assert!(stripped.contains(&"ref".to_string()));
            }
            other => panic!("expected Safe, got {other:?}"),
        }
    }

    #[test]
    fn fragment_and_path_preserved() {
        let u = "https://example.com/docs#section?utm_source=x";
        match clean_link(u) {
            LinkOutcome::Safe { cleaned, stripped, .. } => {
                // `#` 之后的查询属于片段，原样保留、不从片段里剥离追踪参数。
                assert!(cleaned.contains("#section?utm_source=x"));
                assert!(cleaned.contains("/docs"));
                assert!(stripped.is_empty());
            }
            other => panic!("expected Safe, got {other:?}"),
        }
    }

    #[test]
    fn internal_hosts_ipv4_forms() {
        let cases = [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.9.9",
            "172.31.4.4",
            "192.168.1.10",
            "169.254.1.5",
            "100.64.0.1",
            "0.0.0.1",
            "2130706433",          // 127.0.0.1 十进制
            "0x7f000001",          // 127.0.0.1 十六进制
            "0177.0.0.1",          // 八进制首段
            "172.0x10.0.5",
        ];
        for h in cases {
            assert!(is_internal_host(h), "应识别为内网：{h}");
        }
    }

    #[test]
    fn external_hosts_marked_external() {
        for h in ["8.8.8.8", "1.1.1.1", "example.com", "172.32.0.1", "192.169.0.1"] {
            assert!(!is_internal_host(h), "应为外网：{h}");
        }
    }

    #[test]
    fn internal_ipv6_recognized() {
        for h in ["::1", "fc00::1", "fd12:3456::1", "fe80::1"] {
            assert!(is_internal_host(h), "应识别为内网 IPv6：{h}");
        }
        assert!(!is_internal_host("2606:4700:4700::1111"));
    }

    #[test]
    fn internal_flag_propagates_to_cleaned_result() {
        match clean_link("http://127.0.0.1:8080/dashboard?x=1") {
            LinkOutcome::Safe { internal, .. } => assert!(internal),
            other => panic!("expected Safe, got {other:?}"),
        }
        match clean_link("https://8.8.8.8/") {
            LinkOutcome::Safe { internal, .. } => assert!(!internal),
            other => panic!("expected Safe, got {other:?}"),
        }
    }

    #[test]
    fn userinfo_url_rejected() {
        match clean_link("https://user:pass@example.com/") {
            LinkOutcome::Rejected { reason } => assert_eq!(reason, "userinfo_not_allowed"),
            other => panic!("expected Rejected, got {other:?}"),
        }
    }

    #[test]
    fn wrapper_wrap_unwrap_roundtrip() {
        let wrapped = wrap_url("https://example.com/article?id=1", "https://relay.example.com/redirect").unwrap();
        assert!(wrapped.starts_with("https://relay.example.com/redirect?redirect="));
        let inner = unwrap_wrapped(&wrapped).unwrap();
        assert_eq!(inner, "https://example.com/article?id=1");
        validate_wrapper(&wrapped).unwrap();
    }

    #[test]
    fn wrapper_rejects_unsafe_base_and_inner() {
        assert!(wrap_url("https://example.com", "ftp://relay").is_err());
        assert!(wrap_url("javascript:alert(1)", "https://relay.example.com").is_err());
        assert!(wrap_url("https://example.com", "https://user:pass@relay.example.com").is_err());
        assert!(validate_wrapper("https://relay.example.com/redirect?redirect=javascript:alert(1)").is_err());
    }

    #[test]
    fn tracked_params_collected_deduped() {
        let urls = [
            "https://a.com/?utm_source=x&fbclid=1",
            "https://b.com/?fbclid=2&gclid=9",
        ];
        let set = tracked_params_in(&urls);
        assert!(set.contains("utm_source"));
        assert!(set.contains("fbclid"));
        assert!(set.contains("gclid"));
        assert_eq!(set.len(), 3);
    }
}
