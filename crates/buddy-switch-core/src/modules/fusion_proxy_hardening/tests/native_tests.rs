//! COMP-15 `validate_native_request` 纯函数测试。

use super::super::native::*;
use super::super::url_target::{DnsResolver, GuardErrorKind, GuardPolicy, StaticResolver};

struct EmptyResolver;
impl DnsResolver for EmptyResolver {
    fn resolve(&self, _host: &str) -> Result<Vec<super::super::ip::ParsedIp>, super::super::url_target::ResolveError> {
        Ok(Vec::new())
    }
}

fn good_req<'a>() -> NativeRequest<'a> {
    NativeRequest {
        method: "POST",
        provider_id: "openai",
        base_url: "https://api.openai.com",
        raw_path: "models/gpt-4o/chat/completions",
        raw_query: "stream=true",
    }
}

#[test]
fn valid_native_request_passes() {
    let resolver = EmptyResolver;
    let policy = GuardPolicy::public_only();
    let out = validate_native_request(&good_req(), &resolver, &policy).unwrap();
    assert_eq!(out.provider_id, "openai");
    assert_eq!(out.host, "api.openai.com");
    assert_eq!(out.path, "/models/gpt-4o/chat/completions");
    assert_eq!(out.query, "stream=true");
    assert_eq!(out.method, "POST");
}

#[test]
fn method_whitelist_enforced() {
    let resolver = EmptyResolver;
    let policy = GuardPolicy::public_only();
    for m in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
        let mut req = good_req();
        req.method = m;
        assert!(validate_native_request(&req, &resolver, &policy).is_ok(), "{m}");
    }
    for m in ["HEAD", "OPTIONS", "TRACE", "CONNECT"] {
        let mut req = good_req();
        req.method = m;
        let err = validate_native_request(&req, &resolver, &policy).unwrap_err();
        assert_eq!(err.kind, GuardErrorKind::InvalidUrl, "{m}: {err}");
    }
}

#[test]
fn provider_id_must_be_present_and_plain() {
    let resolver = EmptyResolver;
    let policy = GuardPolicy::public_only();
    for bad in ["", "a/b", "a\\b", "https:foo"] {
        let mut req = good_req();
        req.provider_id = bad;
        assert!(validate_native_request(&req, &resolver, &policy).is_err(), "{bad}");
    }
}

#[test]
fn path_confinement_rejects_traversal_and_url_shapes() {
    let resolver = EmptyResolver;
    let policy = GuardPolicy::public_only();
    let cases = [
        "",
        "/models",
        "models/../secret",
        "models/./secret",
        "models%2F..%2Fsecret",
        "%2e%2e%2Fsecret",
        "models\\secret",
        "models%5csecret",
        "models/secret\x00",
        "https://evil.com/x",
        "a:b/c",
    ];
    for raw in cases {
        let mut req = good_req();
        req.raw_path = raw;
        let err = validate_native_request(&req, &resolver, &policy).unwrap_err();
        assert_eq!(err.kind, GuardErrorKind::InvalidUrl, "{raw}: {err}");
    }
}

#[test]
fn base_scheme_and_host_required() {
    let resolver = EmptyResolver;
    let policy = GuardPolicy::public_only();
    let mut req = good_req();
    req.base_url = "ftp://api.openai.com";
    assert!(validate_native_request(&req, &resolver, &policy).is_err());

    let mut req = good_req();
    req.base_url = "https://";
    assert!(validate_native_request(&req, &resolver, &policy).is_err());
}

#[test]
fn base_loopback_rejected_by_default_policy() {
    let resolver = EmptyResolver;
    let policy = GuardPolicy::public_only();
    let mut req = good_req();
    req.base_url = "http://127.0.0.1:8080";
    let err = validate_native_request(&req, &resolver, &policy).unwrap_err();
    assert_eq!(err.kind, GuardErrorKind::BlockedAddress);
}

#[test]
fn base_loopback_allowed_when_policy_permits() {
    let resolver = EmptyResolver;
    let policy = GuardPolicy::public_only().with_loopback_allowed();
    let mut req = good_req();
    req.base_url = "http://127.0.0.1:8080";
    assert!(validate_native_request(&req, &resolver, &policy).is_ok());
}

#[test]
fn dropped_headers_classification() {
    for h in [
        "Authorization",
        "Proxy-Authorization",
        "X-Api-Key",
        "Api-Key",
        "X-Goog-Api-Key",
        "Cookie",
        "Host",
        "Origin",
        "Referer",
        "User-Agent",
        "X-Magpie-Trace",
        "Sec-Fetch-Site",
    ] {
        assert!(is_dropped_native_header(h), "{h}");
    }
    for h in ["Content-Type", "Accept", "anthropic-version", "X-Stainless-Retry-Count"] {
        assert!(!is_dropped_native_header(h), "{h}");
    }
}

#[test]
fn gateway_key_query_param_stripped() {
    assert_eq!(strip_gateway_key("key=secret"), "");
    assert_eq!(strip_gateway_key("a=1&key=secret"), "a=1");
    assert_eq!(strip_gateway_key("key=secret&a=1"), "a=1");
    assert_eq!(strip_gateway_key("a=1&b=2"), "a=1&b=2");
}

#[test]
fn static_resolver_public_domain_base_ok() {
    let resolver = StaticResolver {
        answers: vec![(
            "api.openai.com".to_string(),
            vec![super::super::ip::ParsedIp::V4([8, 8, 8, 8])],
        )],
        fail: false,
    };
    let policy = GuardPolicy::public_only();
    assert!(validate_native_request(&good_req(), &resolver, &policy).is_ok());
}
