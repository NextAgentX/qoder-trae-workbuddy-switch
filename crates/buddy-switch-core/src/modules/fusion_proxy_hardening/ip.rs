//! 出站目标地址字面量解析与分类（SSRF 守卫的纯地址判定层）。
//!
//! 判定规则对齐 Magpie 固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`
//! `internal/netguard/netguard.go` 的 `Public(a)`：回环、RFC1918、`fc00::/7`、
//! 链路本地（云元数据 `169.254.169.254` 在内）、CGNAT、未指定、组播、文档/保留/
//! 基准段，以及 IPv4-mapped / NAT64 / 6to4 形式的同类地址一律判为非公网。
//!
//! IPv4 字面量解析兼容 POSIX `inet_aton` 形状：十进制点分四段、三段/两段/单段整数、
//! `0x` 十六进制、前导零八进制、混合进制段（`127.1`、`2130706433`、`0x7f000001`、
//! `0177.0.0.1`、`0x7f.0.0.1`）。本 crate 无 `regex` 依赖，全部手写分段解析。

/// 地址分类（公网与否的细化判定，便于日志/测试区分被拒原因）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AddressClass {
    /// 公网开放地址（通过 `netguard.Public` 等价规则）。
    Public,
    /// 回环（127.0.0.0/8、::1）。
    Loopback,
    /// RFC1918 私网（10/8、172.16/12、192.168/16）或 fc00::/7。
    Private,
    /// 链路本地（169.254/16、fe80::/10），含云元数据 `169.254.169.254`。
    LinkLocal,
    /// 未指定地址（0.0.0.0/8、::）。
    Unspecified,
    /// 组播（224.0.0.0/4、ff00::/8）。
    Multicast,
    /// CGNAT（100.64.0.0/10，Tailscale 等）。
    Cgnat,
    /// 文档保留段（192.0.2/24、198.51.100/24、203.0.113/24、192.0.0/24、
    /// 198.18/15 基准、240/4 保留广播、Teredo、6to4 基准等）。
    ReservedSpecial,
}

/// 解析后的 IP 字面量（v4 保留四段字节；v6 用标准库类型承载）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParsedIp {
    V4([u8; 4]),
    V6(std::net::Ipv6Addr),
}

impl ParsedIp {
    /// 取 IPv4-mapped 之后的内嵌 v4 地址（`::ffff:127.0.0.1` → 127.0.0.1）。
    pub fn as_v4_mapped(self) -> Option<[u8; 4]> {
        match self {
            ParsedIp::V4(b) => Some(b),
            ParsedIp::V6(v6) => v6.to_ipv4_mapped().map(|v| v.octets()),
        }
    }

    /// 是否 v4 形状（含 v4-mapped v6）。
    pub fn is_v4(self) -> bool {
        matches!(self.as_v4_mapped(), Some(_))
    }
}

/// 解析主机名字面量；非 IP 字面量（域名）返回 `None`，交由调用方走 DNS 解析。
pub fn parse_host_literal(host: &str) -> Option<ParsedIp> {
    let host = host.trim();
    if host.is_empty() {
        return None;
    }
    // 去掉 IPv6 方括号（调用方一般已剥，这里再兜底）。
    let h = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(host);
    if h.contains(':') {
        if let Ok(v6) = h.parse::<std::net::Ipv6Addr>() {
            return Some(ParsedIp::V6(v6));
        }
        return None;
    }
    parse_v4_shorthand(h).map(ParsedIp::V4)
}

/// 解析单个 v4 段（十进制 / `0x` 十六进制 / 前导零八进制），返回 32 位值。
fn parse_v4_part(part: &str) -> Option<u32> {
    let part = part.trim();
    if part.is_empty() {
        return None;
    }
    let (radix, digits) = if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
        (16, hex)
    } else if part.len() > 1 && part.starts_with('0') {
        (8, &part[1..])
    } else {
        (10, part)
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let mut value: u32 = 0;
    for c in digits.chars() {
        let d = c.to_digit(radix)?;
        value = value.checked_mul(radix)?.checked_add(d)?;
    }
    Some(value)
}

/// 兼容 `inet_aton` 的 v4 短写法：四段 / 三段 / 两段 / 单段 32 位整数。
fn parse_v4_shorthand(host: &str) -> Option<[u8; 4]> {
    let parts: Vec<&str> = host.split('.').collect();
    match parts.len() {
        1 => {
            let whole = parse_v4_part(host)?;
            Some(whole.to_be_bytes())
        }
        2 => {
            let a = parse_v4_part(parts[0])?;
            let b = parse_v4_part(parts[1])?;
            if a > 255 || b > 0x00FF_FFFF {
                return None;
            }
            Some([a as u8, (b >> 16) as u8, (b >> 8) as u8, b as u8])
        }
        3 => {
            let a = parse_v4_part(parts[0])?;
            let b = parse_v4_part(parts[1])?;
            let c = parse_v4_part(parts[2])?;
            if a > 255 || b > 255 || c > 0xFFFF {
                return None;
            }
            Some([a as u8, b as u8, (c >> 8) as u8, c as u8])
        }
        4 => {
            let mut bytes = [0u8; 4];
            for (i, p) in parts.iter().enumerate() {
                let v = parse_v4_part(p)?;
                if v > 255 {
                    return None;
                }
                bytes[i] = v as u8;
            }
            Some(bytes)
        }
        _ => None,
    }
}

fn v4_class(b: &[u8; 4]) -> AddressClass {
    match b {
        [0, ..] => return AddressClass::Unspecified,
        [127, ..] => return AddressClass::Loopback,
        [10, ..] => return AddressClass::Private,
        [172, n, ..] if (16..=31).contains(n) => return AddressClass::Private,
        [192, 168, ..] => return AddressClass::Private,
        [169, 254, ..] => return AddressClass::LinkLocal,
        [100, n, ..] if (64..=127).contains(n) => return AddressClass::Cgnat,
        [224..=239, ..] => return AddressClass::Multicast,
        [192, 0, 2, ..] => return AddressClass::ReservedSpecial,
        [198, 51, 100, ..] => return AddressClass::ReservedSpecial,
        [203, 0, 113, ..] => return AddressClass::ReservedSpecial,
        [192, 0, 0, ..] => return AddressClass::ReservedSpecial,
        [198, 18, ..] => return AddressClass::ReservedSpecial,
        [240..=255, ..] => return AddressClass::ReservedSpecial,
        _ => AddressClass::Public,
    }
}

fn v6_class(v6: std::net::Ipv6Addr) -> AddressClass {
    if v6.is_loopback() {
        return AddressClass::Loopback;
    }
    if v6.is_unspecified() {
        return AddressClass::Unspecified;
    }
    if v6.is_multicast() {
        return AddressClass::Multicast;
    }
    if let Some(v4) = v6.to_ipv4_mapped() {
        return v4_class(&v4.octets());
    }
    let b = v6.octets();
    // NAT64 64:ff9b::/96 与 6to4 2002::/16：取内嵌 v4 继续判定。
    if b[0] == 0x64 && b[1] == 0xff && b[2] == 0x9b {
        return v4_class(&[b[12], b[13], b[14], b[15]]);
    }
    if b[0] == 0x20 && b[1] == 0x02 {
        return v4_class(&[b[2], b[3], b[4], b[5]]);
    }
    // fc00::/7 ULA（私网）
    if (b[0] & 0xfe) == 0xfc {
        return AddressClass::Private;
    }
    // fe80::/10 链路本地
    if b[0] == 0xfe && (b[1] & 0xc0) == 0x80 {
        return AddressClass::LinkLocal;
    }
    // ::/96 IPv4-compatible（已废弃）
    if b[0..12].iter().all(|&x| x == 0) {
        return AddressClass::ReservedSpecial;
    }
    // 2001::/32 Teredo、2001:db8::/32 文档、fec0::/10 site-local、2001:2::/48 基准
    if b[0] == 0x20 && b[1] == 0x01 && b[2] == 0x00 {
        return AddressClass::ReservedSpecial;
    }
    if b[0] == 0x20 && b[1] == 0x01 && b[2] == 0x0d && b[3] == 0xb8 {
        return AddressClass::ReservedSpecial;
    }
    if b[0] == 0xfe && (b[1] & 0xc0) == 0xc0 {
        return AddressClass::ReservedSpecial;
    }
    if b[0] == 0x20 && b[1] == 0x01 && b[2] == 0x02 {
        return AddressClass::ReservedSpecial;
    }
    AddressClass::Public
}

/// 判定地址类别。
pub fn classify(ip: &ParsedIp) -> AddressClass {
    match ip {
        ParsedIp::V4(b) => v4_class(b),
        ParsedIp::V6(v6) => v6_class(*v6),
    }
}

/// 对齐 Magpie `netguard.Public`：是否属于开放互联网地址。
pub fn is_public(ip: &ParsedIp) -> bool {
    classify(ip) == AddressClass::Public
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v4_loopback_shapes_are_loopback() {
        for raw in ["127.0.0.1", "127.1", "127.0.1", "127.0.0.255"] {
            let ip = parse_host_literal(raw).expect("literal");
            assert_eq!(classify(&ip), AddressClass::Loopback, "{raw}");
        }
        assert_eq!(
            classify(&parse_host_literal("2130706433").unwrap()),
            AddressClass::Loopback
        );
        assert_eq!(
            classify(&parse_host_literal("0x7f000001").unwrap()),
            AddressClass::Loopback
        );
        assert_eq!(
            classify(&parse_host_literal("0177.0.0.1").unwrap()),
            AddressClass::Loopback
        );
    }

    #[test]
    fn v4_private_and_special_ranges_classify() {
        assert_eq!(classify(&parse_host_literal("10.1.2.3").unwrap()), AddressClass::Private);
        assert_eq!(classify(&parse_host_literal("172.16.0.1").unwrap()), AddressClass::Private);
        assert_eq!(classify(&parse_host_literal("172.31.9.9").unwrap()), AddressClass::Private);
        assert_eq!(classify(&parse_host_literal("172.32.0.1").unwrap()), AddressClass::Public);
        assert_eq!(classify(&parse_host_literal("192.168.7.7").unwrap()), AddressClass::Private);
        assert_eq!(classify(&parse_host_literal("169.254.169.254").unwrap()), AddressClass::LinkLocal);
        assert_eq!(classify(&parse_host_literal("100.64.0.1").unwrap()), AddressClass::Cgnat);
        assert_eq!(classify(&parse_host_literal("100.127.255.255").unwrap()), AddressClass::Cgnat);
        assert_eq!(classify(&parse_host_literal("0.0.0.0").unwrap()), AddressClass::Unspecified);
        assert_eq!(classify(&parse_host_literal("224.0.0.1").unwrap()), AddressClass::Multicast);
        assert_eq!(classify(&parse_host_literal("8.8.8.8").unwrap()), AddressClass::Public);
    }

    #[test]
    fn v6_loopback_mapped_and_link_local_classify() {
        assert_eq!(classify(&parse_host_literal("::1").unwrap()), AddressClass::Loopback);
        assert_eq!(classify(&parse_host_literal("::").unwrap()), AddressClass::Unspecified);
        let mapped = parse_host_literal("::ffff:127.0.0.1").unwrap();
        assert_eq!(classify(&mapped), AddressClass::Loopback);
        assert_eq!(mapped.as_v4_mapped(), Some([127, 0, 0, 1]));
        assert_eq!(classify(&parse_host_literal("fe80::1").unwrap()), AddressClass::LinkLocal);
        assert_eq!(classify(&parse_host_literal("fd12::1").unwrap()), AddressClass::Private);
        assert_eq!(classify(&parse_host_literal("2606:4700:4700::1111").unwrap()), AddressClass::Public);
    }

    #[test]
    fn domains_are_not_literals() {
        assert!(parse_host_literal("api.example.com").is_none());
        assert!(parse_host_literal("localhost").is_none());
    }
}
