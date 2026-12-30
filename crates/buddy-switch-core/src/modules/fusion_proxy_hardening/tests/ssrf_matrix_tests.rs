//! SSRF 出站绕过矩阵（≥30 用例）：v4 各种进制/简写、IPv4-in-IPv6、私网/链路本地/
//! 元数据/CGNAT/组播/保留段、scheme/userinfo/端口、DNS 混合解析 rebinding、重定向链。

use super::super::ip::ParsedIp;
use super::super::url_target::*;

fn resolver_pub_only() -> StaticResolver {
    StaticResolver {
        answers: vec![
            (
                "pub.example.com".to_string(),
                vec![ParsedIp::V4([8, 8, 8, 8])],
            ),
            (
                "mixed.example.com".to_string(),
                vec![ParsedIp::V4([8, 8, 8, 8]), ParsedIp::V4([127, 0, 0, 1])],
            ),
            (
                "internal.example.com".to_string(),
                vec![ParsedIp::V4([10, 1, 2, 3])],
            ),
            (
                "nodns.example.com".to_string(),
                vec![],
            ),
        ],
        fail: false,
    }
}

fn resolver_fail() -> StaticResolver {
    StaticResolver {
        answers: vec![],
        fail: true,
    }
}

#[test]
fn literal_public_addresses_allowed() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    for url in [
        "https://8.8.8.8/v1",
        "http://172.32.0.1/",
        "https://8.8.8.8:8443/v1",
    ] {
        let out = validate_target(url, &resolver, &policy);
        assert!(out.is_ok(), "{url}: {out:?}");
    }
}

#[test]
fn v4_loopback_shapes_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    for url in [
        "http://127.0.0.1/",
        "http://127.1/",
        "http://127.0.1/",
        "http://2130706433/",
        "http://0x7f000001/",
        "http://0177.0.0.1/",
        "http://0x7f.0.0.1/",
    ] {
        let err = validate_target(url, &resolver, &policy).expect_err("{url} must refuse");
        assert_eq!(err.kind, GuardErrorKind::BlockedAddress, "{url}: {err}");
    }
}

#[test]
fn private_rfc1918_addresses_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    for url in [
        "http://10.0.0.5/",
        "http://172.16.4.4/",
        "http://172.31.9.9/",
        "http://192.168.1.1/",
    ] {
        let err = validate_target(url, &resolver, &policy).expect_err("{url}");
        assert_eq!(err.kind, GuardErrorKind::BlockedAddress, "{url}: {err}");
    }
}

#[test]
fn link_local_metadata_and_cgnat_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    for url in [
        "http://169.254.169.254/latest/meta-data",
        "http://169.254.1.1/",
        "http://100.64.0.1/",
        "http://100.127.255.255/",
    ] {
        let err = validate_target(url, &resolver, &policy).expect_err("{url}");
        assert_eq!(err.kind, GuardErrorKind::BlockedAddress, "{url}: {err}");
    }
}

#[test]
fn unspecified_multicast_reserved_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    for url in [
        "http://0.0.0.0/",
        "http://[::]/",
        "http://224.0.0.1/",
        "http://192.0.2.1/",
        "http://198.51.100.4/",
        "http://203.0.113.9/",
        "http://240.0.0.1/",
    ] {
        let err = validate_target(url, &resolver, &policy).expect_err("{url}");
        assert_eq!(err.kind, GuardErrorKind::BlockedAddress, "{url}: {err}");
    }
}

#[test]
fn ipv6_loopback_mapped_private_linklocal_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    for url in [
        "http://[::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://[::ffff:10.0.0.5]/",
        "http://[fe80::1]/",
        "http://[fd12::1]/",
    ] {
        let err = validate_target(url, &resolver, &policy).expect_err("{url}");
        assert_eq!(err.kind, GuardErrorKind::BlockedAddress, "{url}: {err}");
    }
}

#[test]
fn non_http_schemes_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    for url in [
        "ftp://8.8.8.8/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "gopher://8.8.8.8/",
    ] {
        let err = validate_target(url, &resolver, &policy).expect_err("{url}");
        assert!(
            err.kind == GuardErrorKind::BadScheme || err.kind == GuardErrorKind::InvalidUrl,
            "{url}: {err}"
        );
    }
}

#[test]
fn embedded_userinfo_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    let err = validate_target("http://user:pass@8.8.8.8/", &resolver, &policy).unwrap_err();
    assert_eq!(err.kind, GuardErrorKind::EmbeddedCredentials);
    assert!(!err.message.contains("pass"));
}

#[test]
fn bad_ports_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    for url in ["http://8.8.8.8:0/", "http://8.8.8.8:99999/"] {
        let err = validate_target(url, &resolver, &policy).expect_err("{url}");
        assert_eq!(err.kind, GuardErrorKind::BadPort, "{url}: {err}");
    }
}

#[test]
fn dns_mixed_answer_with_loopback_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    let err = validate_target("http://mixed.example.com/", &resolver, &policy).unwrap_err();
    assert_eq!(err.kind, GuardErrorKind::BlockedAddress);
}

#[test]
fn dns_public_only_allowed() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    let out = validate_target("http://pub.example.com/", &resolver, &policy).unwrap();
    assert_eq!(out.pinned, Some(ParsedIp::V4([8, 8, 8, 8])));
}

#[test]
fn dns_empty_answer_and_resolver_failure_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    let err = validate_target("http://nodns.example.com/", &resolver, &policy).unwrap_err();
    assert_eq!(err.kind, GuardErrorKind::NoAllowedAddress);

    let fail = resolver_fail();
    let err = validate_target("http://fail.example.com/", &fail, &policy).unwrap_err();
    assert_eq!(err.kind, GuardErrorKind::ResolveFailed);
}

#[test]
fn dns_private_answer_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    let err = validate_target("http://internal.example.com/", &resolver, &policy).unwrap_err();
    assert_eq!(err.kind, GuardErrorKind::BlockedAddress);
}

#[test]
fn allow_private_policy_opens_private_range() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy {
        allow_private: true,
        ..GuardPolicy::default()
    };
    assert!(validate_target("http://10.0.0.5/", &resolver, &policy).is_ok());
    assert!(validate_target("http://internal.example.com/", &resolver, &policy).is_ok());
    // 回环与元数据仍拒绝。
    assert!(validate_target("http://127.0.0.1/", &resolver, &policy).is_err());
    assert!(validate_target("http://169.254.169.254/", &resolver, &policy).is_err());
}

#[test]
fn explicit_host_allowlist_bypasses_address_check() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy {
        allow_hosts: vec!["localhost:8080".to_string(), "internal.example.com".to_string()],
        ..GuardPolicy::default()
    };
    assert!(validate_target("http://localhost:8080/v1", &resolver, &policy).is_ok());
    assert!(validate_target("http://internal.example.com/", &resolver, &policy).is_ok());
}

#[test]
fn deny_hosts_rejected_even_if_public() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy {
        deny_hosts: vec!["blocked.example.com".to_string()],
        ..GuardPolicy::default()
    };
    let err = validate_target("http://blocked.example.com/", &resolver, &policy).unwrap_err();
    assert_eq!(err.kind, GuardErrorKind::BlockedHost);
}

#[test]
fn cidr_allowlist_covers_v4_range() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy {
        allow_v4_nets: vec![super::super::url_target::CidrV4 {
            net: [10, 0, 0, 0],
            prefix: 8,
        }],
        ..GuardPolicy::default()
    };
    assert!(validate_target("http://10.2.3.4/", &resolver, &policy).is_ok());
    assert!(validate_target("http://192.168.1.1/", &resolver, &policy).is_err());
}

#[test]
fn redirect_chain_too_long_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    let hops: Vec<&str> = (0..6).map(|_| "https://8.8.8.8/").collect();
    let err = validate_redirect_chain(&hops, &resolver, &policy).unwrap_err();
    assert_eq!(err.kind, GuardErrorKind::RedirectTooMany);
}

#[test]
fn redirect_chain_public_ok_private_hop_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    assert!(validate_redirect_chain(&["https://8.8.8.8/a", "https://93.184.216.34/b"], &resolver, &policy).is_ok());
    let err = validate_redirect_chain(&["https://8.8.8.8/a", "http://127.0.0.1/b"], &resolver, &policy).unwrap_err();
    assert_eq!(err.kind, GuardErrorKind::BlockedAddress);
}

#[test]
fn missing_host_rejected() {
    let resolver = resolver_pub_only();
    let policy = GuardPolicy::public_only();
    for url in ["http:///v1", "https://:8443/v1"] {
        let err = validate_target(url, &resolver, &policy).expect_err("{url}");
        assert!(
            err.kind == GuardErrorKind::MissingHost || err.kind == GuardErrorKind::InvalidUrl,
            "{url}: {err}"
        );
    }
}
