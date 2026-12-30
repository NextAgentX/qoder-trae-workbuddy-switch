//! CC-PRX-29 出站自转发守卫：拒绝把请求转回代理自身监听端口（防 loopback SSRF 提权打本机管理 API）。
//!
//! 上游基准：cc-switch `c4c6674d` `src-tauri/src/proxy/upstream_guard.rs`
//! `reject_self_forwarding`：仅当目标端口等于自身监听端口时才比对监听地址；
//! 域名别名（`localhost`、`*.localhost`、`127.x`、`::1`、`::ffff:127.0.0.1`）按回环处理；
//! 通配监听（`0.0.0.0`/`::`）接受回环/未指定地址；错误信息**不含**目标 URL 明文
//! （路径/查询可能带 API Key）。

use super::ip::{parse_host_literal, ParsedIp};
use super::url_target::{parse_url, DnsResolver, GuardError, GuardErrorKind};

/// 判断主机名是否回环别名（`localhost`、`*.localhost`、回环字面量）。
fn is_loopback_alias(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    if h == "localhost" || h.ends_with(".localhost") {
        return true;
    }
    match parse_host_literal(host) {
        Some(ip) => matches!(ip, ParsedIp::V4([127, ..])),
        None => false,
    }
}

fn addr_is_listener(target: &ParsedIp, listener: &ParsedIp) -> bool {
    let t = target.as_v4_mapped();
    let l = listener.as_v4_mapped();
    match (t, l) {
        (Some(t), Some(l)) => {
            if l == [0, 0, 0, 0] {
                // 通配监听：回环/未指定都算命中自身。
                return t == [0, 0, 0, 0] || t[0] == 127;
            }
            t == l || t == [0, 0, 0, 0]
        }
        (None, None) => match (target, listener) {
            (ParsedIp::V6(a), ParsedIp::V6(b)) => a == b || a.is_unspecified() || b.is_unspecified(),
            _ => false,
        },
        _ => false,
    }
}

/// 拒绝指向自身监听地址的目标。与上游一致：URL 解析失败或端口不等同自身时放行。
pub fn reject_self_forwarding(
    target: &str,
    listen_address: &str,
    listen_port: u16,
    resolver: &dyn DnsResolver,
) -> Result<(), GuardError> {
    if listen_port == 0 {
        return Ok(());
    }
    let Ok(url) = parse_url(target) else {
        return Ok(());
    };
    if url.port != Some(listen_port) {
        return Ok(());
    }
    let Some(listener) = parse_host_literal(listen_address) else {
        return Ok(());
    };

    let target_ip = parse_host_literal(&url.host);
    let hits_self = match target_ip {
        Some(ip) => addr_is_listener(&ip, &listener),
        None => {
            if is_loopback_alias(&url.host) {
                let loopback4 = ParsedIp::V4([127, 0, 0, 1]);
                let loopback6 = ParsedIp::V6(std::net::Ipv6Addr::LOCALHOST);
                addr_is_listener(&loopback4, &listener) || addr_is_listener(&loopback6, &listener)
            } else {
                let addrs = resolver
                    .resolve(&url.host)
                    .map_err(|e| GuardError::new(GuardErrorKind::ResolveFailed, e.to_string()))?;
                addrs.iter().any(|ip| addr_is_listener(ip, &listener))
            }
        }
    };

    if hits_self {
        return Err(GuardError::new(
            GuardErrorKind::BlockedAddress,
            "upstream URL points to this proxy's own listener; set the provider base to the real upstream service",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::url_target::StaticResolver;

    #[test]
    fn rejects_own_listener_across_aliases() {
        let resolver = StaticResolver {
            answers: vec![],
            fail: false,
        };
        let cases = [
            ("http://127.0.0.1:15721/v1", "127.0.0.1", 15721u16),
            ("http://localhost:15721/v1", "127.0.0.1", 15721),
            ("http://LOCALHOST.:15721/v1", "127.0.0.1", 15721),
            ("http://127.1:15721/v1", "127.0.0.1", 15721),
            ("http://[::ffff:127.0.0.1]:15721/v1", "127.0.0.1", 15721),
            ("http://[::1]:15721/v1", "::1", 15721),
            ("http://localhost:15721/v1", "::1", 15721),
            ("http://127.0.0.1:15721/v1", "0.0.0.0", 15721),
        ];
        for (target, addr, port) in cases {
            assert!(
                reject_self_forwarding(target, addr, port, &resolver).is_err(),
                "{target} via {addr}:{port}"
            );
        }
    }

    #[test]
    fn allows_other_ports_and_upstreams_without_disclosing_secrets() {
        let resolver = StaticResolver {
            answers: vec![],
            fail: false,
        };
        for target in [
            "http://127.0.0.1:11434/v1",
            "http://localhost:1234/v1",
            "http://[::1]:11434/v1",
            "http://127.0.0.2:15721/v1",
            "https://api.example.com/v1",
        ] {
            assert!(
                reject_self_forwarding(target, "127.0.0.1", 15721, &resolver).is_ok(),
                "{target}"
            );
        }
        let err = reject_self_forwarding(
            "http://user:secret@127.0.0.1:15721/private-key/v1?key=private-token",
            "127.0.0.1",
            15721,
            &resolver,
        )
        .unwrap_err();
        for secret in ["secret", "private-key", "private-token"] {
            assert!(!err.message.contains(secret));
        }
    }
}
