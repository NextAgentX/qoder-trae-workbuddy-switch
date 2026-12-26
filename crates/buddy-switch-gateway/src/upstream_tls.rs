//! 上游出站 TLS 的**企业 CA 自定义根证书**（WS-28）。
//!
//! ## 为什么需要它
//!
//! 企业内网常见 TLS 中间人（MITM）网关：上游（`www.workbuddy.ai` / `api.trae.cn` /
//! `api3.qoder.sh` 等）的证书由企业根 CA 签发，而网关的 reqwest 客户端走 `rustls-tls`
//! （内置 webpki-roots 公共根，**不读 Windows 证书库**），信任库里没有企业根 ⇒ 握手失败。
//! 本模块把用户配置的 PEM 根证书文件**追加**到上游 client 的根信任库。
//!
//! ## 安全边界（不可放宽）
//!
//! - 只做**追加信任根**（`ClientBuilder::add_root_certificate`），**绝不**使用
//!   `danger_accept_invalid_certs`，不关闭主机名 / 有效期 / 链校验；
//! - 自定义 CA 与内置根**并存**：未配置时行为与加本模块之前逐字节一致（零影响）；
//! - 配置了但文件缺失 / 读取失败 / 空文件 / 坏 PEM 一律返回**带路径的中文错误**，
//!   不静默忽略（调用方决定记录 / 上抛，见各产品线 `build_http_client`）。
//!
//! ## 多证书
//!
//! 一个 PEM 文件可拼接多张 `-----BEGIN CERTIFICATE-----` 块（企业 CA 链 / 多根）。
//! 用 [`reqwest::Certificate::from_pem_bundle`] 一次性解析为 `Vec<Certificate>`，
//! 再逐张 `add_root_certificate`；空文件 / 无证书块会得到空 Vec，由本模块显式报错。
//!
//! ## 生效边界
//!
//! `reqwest::Client` 在各网关状态初始化时构建一次，故配置改动**需重启应用**生效
//! （与 `upstream_via_proxy` / `max_body_mb` 同类启动期固化项）。

use std::path::Path;

use sha2::{Digest, Sha256};

/// `transport.serverPin` 解析后的服务器证书 pin：leaf 证书 DER 的 SHA-256 摘要（32 字节）。
///
/// 与 Magpie `transport.serverPin` 语义等价：只校验**leaf 证书 DER** 的指纹，不校验链、
/// 主机名或有效期（这些仍由底层 rustls / 系统根按既有策略负责）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerPin {
    digest: [u8; 32],
}

impl ServerPin {
    /// 归一化后的小写 64 位十六进制（写进客户端缓存键 / 日志用）。
    pub fn as_hex(&self) -> String {
        self.digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// 用给定 DER 证书计算 SHA-256 并与 pin 比对。
    ///
    /// 入参必须是上游 leaf 证书的原始 DER 字节；`false` 表示指纹不一致。
    pub fn matches_der(&self, der: &[u8]) -> bool {
        let mut hasher = Sha256::new();
        hasher.update(der);
        hasher.finalize().as_slice() == self.digest
    }
}

/// 解析 `transport.serverPin` 配置值。
///
/// 支持三种等价写法：
/// - `sha256:<64hex>`（算法前缀，标准形态，前缀大小写不限）；
/// - 裸 64 位十六进制（大小写不敏感）；
/// - 冒号分隔的 32 组两位十六进制（`aa:bb:...`，浏览器 / 证书指纹常见形态）。
///
/// `None` / 空白 ⇒ `Ok(None)`（未配置，不做 pin 校验，默认行为零变化）；
/// 格式非法 / 长度不对 / 非十六进制 ⇒ 返回带中文说明的错误，不静默放行。
pub fn parse_server_pin(raw: Option<&str>) -> Result<Option<ServerPin>, String> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let body = match trimmed.split_once(':') {
        // `sha256:` 前缀（算法标识）；冒号另作分隔符处理。
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("sha256") => rest,
        _ => trimmed,
    };
    let joined: String = body.chars().filter(|c| *c != ':').collect();
    if joined.len() != 64 {
        return Err(format!(
            "服务器证书指纹长度非法：应为 64 位十六进制（当前 {} 位）",
            joined.len()
        ));
    }
    if !joined.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("服务器证书指纹包含非十六进制字符".to_string());
    }
    let mut digest = [0u8; 32];
    for (index, pair) in joined.as_bytes().chunks(2).enumerate() {
        digest[index] = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16)
            .map_err(|_| "服务器证书指纹包含非法十六进制字符".to_string())?;
    }
    Ok(Some(ServerPin { digest }))
}

/// 读取上游响应里的 leaf 证书 DER（`reqwest::tls::TlsInfo` 扩展），与 pin 比对。
///
/// 前提：构建出站 client 时开启了 `.tls_info(true)`（见
/// [`crate::sources::http_client::client_with_options`]）。读不到证书扩展时**返回错误**，
/// 不能当作放行——否则等于配置了 pin 却不校验。
pub fn check_response_server_pin(
    response: &reqwest::Response,
    pin: &ServerPin,
) -> Result<(), String> {
    let peer_cert = response
        .extensions()
        .get::<reqwest::tls::TlsInfo>()
        .and_then(|info| info.peer_certificate());
    let Some(der) = peer_cert else {
        return Err("未能从上游 TLS 连接读取服务器证书（证书校验扩展未启用）".to_string());
    };
    if pin.matches_der(der) {
        Ok(())
    } else {
        Err("服务器证书指纹与配置的 serverPin 不一致，已拒绝连接".to_string())
    }
}

/// 测试 / 接线集成测试共用的合法自签 CA PEM（不联网；由本机 .NET 生成的固定常量）。
///
/// 仅 `#[cfg(test)]` 编译，生产代码不包含。
#[cfg(test)]
pub(crate) const TEST_CA_PEM: &str = r#"-----BEGIN CERTIFICATE-----
MIICxDCCAaygAwIBAgIJALbUxG7J8Aj2MA0GCSqGSIb3DQEBCwUAMBcxFTATBgNVBAMTDHdzMjgt
dGVzdC1jYTAeFw0yNjEyMTcxMjU4MjRaFw0yNzEyMTgxMjU4MjRaMBcxFTATBgNVBAMTDHdzMjgt
dGVzdC1jYTCCASIwDQYJKoZIhvcNAQEBBQADggEPADCCAQoCggEBAL3R0/H7JQ+LdskhbRvC+zLb
FZJHVfk14Rj2RMB8aapYKlWLI6RyySO16UVdgJ+1r3NDLOvopuXaGwfjT2WIS4yCMpHSJr2ev1jr
XbcDfKDAOraqbpAQAbmx31CPkZnRJXWhR0FnH2kJqp15E8Cz9CIldKtDHngKKUpFGyWvl+1y+d3G
TaodTImPPqD4MjygIk3C8D/V9JbAf/B8iZ+cwYZUWRKWSIiA3sUYRyHZB+fOdbXE+ppEJ464oX6o
4c2JFyTPk2VUCLuep6xHPIYpgYAVELMmK/XrCsOE4GY1yT8xNOYKR+Jkz7dFjESM71CsmT4RplD4
GzXU/ZF5eWhEknECAwEAAaMTMBEwDwYDVR0TAQH/BAUwAwEB/zANBgkqhkiG9w0BAQsFAAOCAQEA
OZpDISelYUsM2anBZ7PHqPU72BayPs3c4mgh4K03gH31juHUMMLu0TN7egkID4Uunga1uRu6JTj6
Z9gIixUyiGiSO7u5CffBkjdNBVawe2mkT+FGhbgROax4D8wQOjDjpRKvr9RBCnREFEcVuiRyelfC
ZhBM+6LHTokPVjX5Suey18o3JloUlWeuYHsXGTk4PZlnOpHzHgtMx5yt3IUHuT00Yf7KM2uqwVV+
wzGGHHQFaBx6AG4Y2xdsv0waHO0MDtM55R+9qDHVP7Nqq30rflBbosko8r9zSpsPtSo6J4steCIw
koLJr8dN9yEzUp3Xb4zsdXDrr6Br2xiNX65iUw==
-----END CERTIFICATE-----
"#;

/// 把配置的企业 CA PEM 文件追加到上游 client builder 的根信任库（就地增强）。
///
/// # 参数
///
/// - `builder`：各产品线已配好超时 / 代理 / 重定向策略的 `reqwest::ClientBuilder`（可变借用）；
/// - `ca_path`：PEM 文件路径。`None` 或 trim 后为空串视为**未配置**，直接返回 `Ok(())`，
///   不产生任何 IO 或错误路径。
///
/// # 错误
///
/// 以下情况返回带文件路径的中文错误（**不**静默忽略）：
///
/// - 文件不存在 / 无读取权限 / 是目录等 IO 失败；
/// - PEM 解析失败（坏 base64、畸形块等）；
/// - 文件为空或不含任何 `CERTIFICATE` 块（避免「配了个空文件却以为已生效」）。
///
/// 解析在追加之前一次性完成：任一证书解析失败时**不会**改动 `builder`（不会追加半套根）。
/// 本函数**不**关闭任何 TLS 校验；解析出的证书仅通过
/// [`reqwest::ClientBuilder::add_root_certificate`] 追加为信任根。
pub fn apply_upstream_tls(
    builder: &mut reqwest::ClientBuilder,
    ca_path: Option<&str>,
) -> Result<(), String> {
    // 未配置（None / 空串 / 纯空白）：零影响，直接返回，不产生任何 IO 或错误路径。
    let Some(raw_path) = ca_path.map(str::trim).filter(|path| !path.is_empty()) else {
        return Ok(());
    };
    let path = Path::new(raw_path);

    let pem_bytes = std::fs::read(path)
        .map_err(|error| format!("读取企业 CA 根证书文件失败（{}）：{error}", path.display()))?;

    // from_pem_bundle 支持一个文件内拼接多张证书；rustls 后端在解析阶段即完成 DER 解码，
    // 坏 PEM 会在这里返回 Err（而不是拖到 build() 或首次握手）。
    let certs = reqwest::Certificate::from_pem_bundle(&pem_bytes).map_err(|error| {
        format!(
            "解析企业 CA 根证书 PEM 失败（{}）：{error}；请确认文件为 PEM 格式且包含 -----BEGIN CERTIFICATE----- 块",
            path.display()
        )
    })?;

    if certs.is_empty() {
        return Err(format!(
            "企业 CA 根证书文件未包含任何 PEM 证书（{}）；请确认文件内容为 -----BEGIN CERTIFICATE----- 开头的证书 PEM",
            path.display()
        ));
    }

    // 全部解析成功后才逐张追加；add_root_certificate 按值接收 builder，而本函数持可变借用，
    // 故用 mem::replace 取出旧 builder、追加后写回（配置项全部保留；临时 default 随即丢弃）。
    for cert in certs {
        let configured = std::mem::take(builder);
        *builder = configured.add_root_certificate(cert);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::http_client::{
        client_with_options, ClientOptions, ClientTimeouts, ProxyMode, RedirectMode,
    };
    use std::path::PathBuf;
    use std::time::Duration;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-upstream-tls-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("创建临时目录");
        dir
    }

    fn test_builder() -> reqwest::ClientBuilder {
        reqwest::Client::builder()
    }

    #[test]
    fn unconfigured_none_and_blank_are_noop() {
        // None：不读盘、不加证书、Ok。
        let mut builder = test_builder();
        assert!(apply_upstream_tls(&mut builder, None).is_ok());

        // 空串 / 纯空白同样视为未配置（存量配置里的 "" 不能触发文件读取）。
        for blank in ["", "   ", "\t\n"] {
            let mut builder = test_builder();
            assert!(
                apply_upstream_tls(&mut builder, Some(blank)).is_ok(),
                "空白路径 {blank:?} 必须按未配置处理"
            );
        }
    }

    #[test]
    fn missing_file_returns_error_with_path() {
        let dir = temp_dir("missing");
        let missing = dir.join("does-not-exist.pem");
        let mut builder = test_builder();
        let error = apply_upstream_tls(&mut builder, Some(missing.to_str().unwrap()))
            .expect_err("文件不存在必须返回 Err，不能静默忽略");
        assert!(
            error.contains("does-not-exist.pem"),
            "错误必须回显路径：{error}"
        );
        assert!(error.contains("读取企业 CA 根证书文件失败"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_file_returns_error() {
        let dir = temp_dir("empty");
        let empty = dir.join("empty.pem");
        std::fs::write(&empty, "").expect("写空文件");
        let mut builder = test_builder();
        let error = apply_upstream_tls(&mut builder, Some(empty.to_str().unwrap()))
            .expect_err("空文件必须报错（没有任何证书）");
        assert!(error.contains("empty.pem"), "{error}");
        assert!(error.contains("未包含任何 PEM 证书"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn garbage_without_pem_block_returns_error() {
        let dir = temp_dir("garbage");
        let bad = dir.join("garbage.pem");
        std::fs::write(&bad, "this is not a pem file\njust plain text\n").expect("写坏文件");
        let mut builder = test_builder();
        let error = apply_upstream_tls(&mut builder, Some(bad.to_str().unwrap()))
            .expect_err("无证书块的文件必须报错");
        assert!(error.contains("garbage.pem"), "{error}");
        assert!(error.contains("未包含任何 PEM 证书"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_pem_block_returns_parse_error_with_path() {
        let dir = temp_dir("malformed");
        let bad = dir.join("malformed.pem");
        std::fs::write(
            &bad,
            "-----BEGIN CERTIFICATE-----\nnot-valid-base64!!!\n-----END CERTIFICATE-----\n",
        )
        .expect("写畸形 PEM");
        let mut builder = test_builder();
        let error = apply_upstream_tls(&mut builder, Some(bad.to_str().unwrap()))
            .expect_err("畸形 PEM 块必须返回解析错误");
        assert!(error.contains("malformed.pem"), "{error}");
        assert!(error.contains("解析企业 CA 根证书 PEM 失败"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn valid_single_cert_applies_and_builds_client() {
        let dir = temp_dir("single");
        let ca = dir.join("ca.pem");
        std::fs::write(&ca, TEST_CA_PEM).expect("写测试 CA");
        let mut builder = test_builder();
        apply_upstream_tls(&mut builder, Some(ca.to_str().unwrap()))
            .expect("合法单证书 PEM 必须解析成功");
        let client = builder
            .build()
            .expect("附加根证书后 client 必须能构建（rustls 根库装配成功）");
        // 构建成功即说明证书被接受为信任根；client 本身不暴露根库内容，不再做内部断言。
        drop(client);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn valid_multi_cert_bundle_applies_all_certs() {
        let dir = temp_dir("multi");
        let bundle = dir.join("ca-bundle.pem");
        // 同一张证书拼接两次，模拟企业 CA 链 / 多根拼接文件；from_pem_bundle 应解析出 2 张。
        let content = format!("{TEST_CA_PEM}\n{TEST_CA_PEM}");
        std::fs::write(&bundle, content).expect("写多证书 bundle");
        let mut builder = test_builder();
        apply_upstream_tls(&mut builder, Some(bundle.to_str().unwrap()))
            .expect("多证书拼接 PEM 必须全部解析成功");
        let client = builder.build().expect("多证书附加后 client 必须能构建");
        drop(client);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn digest_hex(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(bytes);
        hash.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn server_pin_parses_sha256_prefix_bare_and_colon_forms() {
        let der = b"mock-leaf-cert-der-bytes";
        let hex = digest_hex(der);
        // `sha256:` 前缀。
        let pin = parse_server_pin(Some(&format!("sha256:{hex}")))
            .expect("带前缀指纹应解析成功")
            .expect("非空配置应得到 pin");
        assert_eq!(pin.as_hex(), hex);
        // 裸 hex（大写）。
        let pin = parse_server_pin(Some(&hex.to_uppercase()))
            .expect("裸 hex 应解析成功")
            .expect("非空配置应得到 pin");
        assert_eq!(pin.as_hex(), hex);
        // 冒号分隔形态。
        let colon: String = hex
            .as_bytes()
            .chunks(2)
            .map(|pair| std::str::from_utf8(pair).unwrap())
            .collect::<Vec<_>>()
            .join(":");
        let pin = parse_server_pin(Some(&colon))
            .expect("冒号分隔指纹应解析成功")
            .expect("非空配置应得到 pin");
        assert_eq!(pin.as_hex(), hex);
        // 未配置 / 空白 ⇒ None。
        assert!(parse_server_pin(None).expect("None 不报错").is_none());
        assert!(parse_server_pin(Some("   "))
            .expect("空白不报错")
            .is_none());
    }

    #[test]
    fn server_pin_rejects_invalid_formats_with_chinese_error() {
        // 长度不对。
        let err = parse_server_pin(Some("a1b2c3")).expect_err("短指纹必须报错");
        assert!(err.contains("长度非法"), "错误应说明长度：{err}");
        // 非十六进制。
        let err = parse_server_pin(Some(&"z".repeat(64))).expect_err("非 hex 必须报错");
        assert!(err.contains("非十六进制"), "错误应说明非十六进制：{err}");
        // 长度 64 但含非 hex 字符（混合）。
        let err = parse_server_pin(Some(&"g".repeat(64))).expect_err("非 hex 必须报错");
        assert!(err.contains("非十六进制"), "错误应说明非十六进制：{err}");
    }

    #[test]
    fn server_pin_matches_der_and_rejects_tampered_certificate() {
        let der = b"mock-leaf-cert-der-bytes";
        let pin = parse_server_pin(Some(&digest_hex(der)))
            .expect("指纹应解析成功")
            .expect("非空配置应得到 pin");
        assert!(pin.matches_der(der), "DER 与 pin 一致时必须通过");
        assert!(
            !pin.matches_der(b"different-leaf-cert-der"),
            "DER 被替换时必须判为不一致"
        );
    }

    // ------------------------------------------------------------------
    // 离线「真实 TLS 握手」用例（回环 127.0.0.1 + tokio-rustls 服务端）。
    //
    // 既有用例只覆盖 `ServerPin::matches_der` 纯函数；这里用真实 rustls 握手验证：
    //  - `client_with_options` 的 `server_ca` + `server_pin`（开启 `tls_info`）确实生效；
    //  - 握手后 reqwest 回包扩展里的 leaf 证书 DER 能被 `check_response_server_pin` 读出并与 pin 比对；
    //  - 错误 pin 返回含「不一致」的中文错误；主机名/SAN 不匹配由 rustls/webpki 在握手阶段直接拒绝
    //    （证明未关闭主机名校验）。
    //
    // 证书材料：本机 .NET `CertificateRequest` 生成一次的固定常量（不联网、不依赖系统时钟以外的外部状态）：
    //  - `TEST_HANDSHAKE_CA_PEM`：测试根 CA（BasicConstraints CA=true，有效期 2026-01-01 ~ 2036-01-01）；
    //  - `TEST_HANDSHAKE_LEAF_PEM` / `TEST_HANDSHAKE_LEAF_KEY_PKCS8_PEM`：由该 CA 签发的 leaf（CN=localhost，
    //    SAN = DNS:localhost + IP:127.0.0.1），私钥为 PKCS#8；
    //  - `TEST_HANDSHAKE_LEAF_PIN_HEX`：leaf 证书 DER 的 SHA-256（与 `pem_to_der(TEST_HANDSHAKE_LEAF_PEM)` 一致，
    //    用例内会断言防漂移）。
    // ------------------------------------------------------------------

    const TEST_HANDSHAKE_CA_PEM: &str = r#"-----BEGIN CERTIFICATE-----
MIIDDTCCAfWgAwIBAgIJAPP26q18FJ/BMA0GCSqGSIb3DQEBCwUAMCQxIjAgBgNV
BAMTGWJ1ZGR5LXN3aXRjaCB0ZXN0IHJvb3QgY2EwHhcNMjYwMTAxMDAwMDAwWhcN
MzYwMTAxMDAwMDAwWjAkMSIwIAYDVQQDExlidWRkeS1zd2l0Y2ggdGVzdCByb290
IGNhMIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAvHt4NatVpDR8XNJy
l3Rrm0OUaUwJPo3nsgrdpgBpJkCijDdH42dyjznO1QVxk9dNxzeX35CrFwHDwkjH
TOKFK3sxCf65asXboZIq5+BMzhdKX8DpEEuROU1xRbhcY7jpzvMAUQaqxg4RLNg3
sx603+u5MS7naHA4DN6tVW4d+ZGLpZYyTHO5Xy8F3oRM9Kp1KcN2eyDPhjyWW2zC
9Txeo2s1aPn/3y9sbwK32vn+cMzptXWR/QH6UOe6DUJkNF3NPXhp7SN+gFaKJeD9
3MAjJM7KD+JgooUgrrW4i9sMGhYGl+E6ueeQlW9tCONhLEDxevecWu07J3z9ljuj
YYiAlQIDAQABo0IwQDAPBgNVHRMBAf8EBTADAQH/MA4GA1UdDwEB/wQEAwIBBjAd
BgNVHQ4EFgQUgYm+8ajO+VtEvNtfbbH7pd3yyCowDQYJKoZIhvcNAQELBQADggEB
AIa+Nn3X0KVQqwMpjHg4S03tj7sGFo2sjYz9k1LO4EIjFee0zyUOW6tm035ZARjh
53UxOdxpKjdz1oxalqRnSbJnXV8K4KDfaixeq/MrgLWe2D+Ki8F/u1eoLykUg+rM
RNH8ufF0VrItgII1FXz2qX2YIFIIKaq3t68bmfAPe0neKgTomHgYfCDpTIKQ40OL
yL1KozEEHl+l7/ADOuoL7HYfnyAh0A90yUMk/t7IeY58QPINbg0z+M2u2HVzWx71
lmO4t8d6cK1ZQT/pyiSTBFrscrxPPDyFqELGTV6PidkEjFxfAmqH2ZU8owJWZq5I
eP6kTYZlVssVIkxu+fMMKtg=
-----END CERTIFICATE-----
"#;

    const TEST_HANDSHAKE_LEAF_PEM: &str = r#"-----BEGIN CERTIFICATE-----
MIIDEzCCAfugAwIBAgIQHmXyT6jWVno/alq3RywmIzANBgkqhkiG9w0BAQsFADAk
MSIwIAYDVQQDExlidWRkeS1zd2l0Y2ggdGVzdCByb290IGNhMB4XDTI2MDEwMTAw
MDAwMFoXDTM2MDEwMTAwMDAwMFowFDESMBAGA1UEAxMJbG9jYWxob3N0MIIBIjAN
BgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAr+lHVWkAsQxpUWsuQIDhEtKGDXVJ
XqOWhCg2u2sqSFyNv0+dAPY1OysqfMpt86z/0IWNg3xgN2dDroaCAZx1h4js/jkG
2CFmhkkbWG1V0hQ6EgZbia1F555JN7ux21EABwqakqReM2kce5uslRBQ9xMZTJoc
GnHkb+XQoEbmPrs5OMRliRqMTN4vqjrx1LLiQmQXqbsuB6nsHI9n6RsbC7TMHCS3
0krbdbyIRL0ItpuwdYbwBofFRSm+UteBFrEp0cqg5wvb9voHWPa0CO9wTgFQBcKa
ssCsahMbkRrs85pXgnyxSABhK07c+rJZvtK6Ek18vpM1PCxBgTylztnp4QIDAQAB
o1EwTzAaBgNVHREEEzARgglsb2NhbGhvc3SHBH8AAAEwDAYDVR0TAQH/BAIwADAO
BgNVHQ8BAf8EBAMCBaAwEwYDVR0lBAwwCgYIKwYBBQUHAwEwDQYJKoZIhvcNAQEL
BQADggEBAKGsKs+Pr7I9eg6AOMw/1GkHlYy0Dt2EPzwDvjNj6cqYAB+vW78BwX+7
UtkZ3cJDpG/9LP2yqhuyAnfHz6qcAdypr9YbF51kBiJ/kVF+2YQVdFDcvnmJ7UCW
WaAHJ0fYnU8nxk4T//3SzTVZAUsDjemSPQOFxXszPMUW2OItp/ojrBnp5oMPfrCX
ERywzCjkowj0IRZPhYV2Z1v3WGJ7opLsuVADl4quhNlgp1eG4t8BAR+g9NTA8CQm
ODn114ASEY5C+A9qExjxhbW5NgcYGBpJQ2lcSwxM0ptf1SrTX0u2XC0feq4bgg1g
aW4aGWpKDowe+8SefKzIpX8ObV5iQPI=
-----END CERTIFICATE-----
"#;

    const TEST_HANDSHAKE_LEAF_KEY_PKCS8_PEM: &str = r#"-----BEGIN PRIVATE KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCv6UdVaQCxDGlR
ay5AgOES0oYNdUleo5aEKDa7aypIXI2/T50A9jU7Kyp8ym3zrP/QhY2DfGA3Z0Ou
hoIBnHWHiOz+OQbYIWaGSRtYbVXSFDoSBluJrUXnnkk3u7HbUQAHCpqSpF4zaRx7
m6yVEFD3ExlMmhwaceRv5dCgRuY+uzk4xGWJGoxM3i+qOvHUsuJCZBepuy4Hqewc
j2fpGxsLtMwcJLfSStt1vIhEvQi2m7B1hvAGh8VFKb5S14EWsSnRyqDnC9v2+gdY
9rQI73BOAVAFwpqywKxqExuRGuzzmleCfLFIAGErTtz6slm+0roSTXy+kzU8LEGB
PKXO2enhAgMBAAECggEAE0GQA3N5Fehr5vO6nmj9Olg9QF/kZi22HkVgqGd0u3MW
OSj34NESxqVVA1ANdS0s26Ci+w+0YJw3NnWW6aI841dDyhhn/WS6mlyKV8WwLUz1
hl+XyZxkGJSlIyqyr3VQcXThsse3YB1Tdtx1qeOdWU6H6HC+Ps7U2MLpcYIRVjBt
65hxj1S4w0XjDZvhWAC1SYI72QzZDTyaob0yxvPglxglFgMsnA0fbqaKo+utX4J/
Df5lp2NHUVGnZY7xtG/A0CxwjmzK0KR67pkqGaPKzpVBbaj3TEQPFnqGMO2MdKO6
uEQskZr32lHhYXstTnmqO+T1BWyzrChsugGOpHE2GQKBgQDgz6gtPgiM5x3QAX8X
3ftkRjC71WbBxZkPBpg+MVnxymOcpY0NjP75Vv5L4olkQsGDC4QDyIJAlj2GOAko
yjP0li48XXIlIM/famdWC4GIklYhSlW5088fBxjfjadxoun9znEXhUrHp+Madwj2
02GdCI+VzeFanddVWEfI2RTGxwKBgQDIUOc5FhrFzZHmorSb8solDUZdo6Gj7Dix
LoW9TZsRBsS5oLDWDCO4l23B06q194hMFdDVoENesZmesJjYNr2uRunx0SKgcmqL
vQbQS0vq7mjhaDH3BcqJXuxdbwNiHYLEwbdbCQYxxLuh2aQl+63k9TdpGnSUkzHZ
TaFEX52CFwKBgQCKv58MTTz5uaqstj+6e0asnKV3SD4jWdEddPSBbfQVRtQz2fk0
Y9D6ErbgHvCs8IZ+Wp0fuKCrPA68x9jfU+y9B/OBTiskvxuMyB7+/Br2L1r5MOe3
yQIMJFU1pDez6th/zOn/mkSM9RE1REJEFDIquR3lVyu+wawlAFdNnq00AQKBgGqG
u7AcFTjDzac9N5cHUoDJwnXhowAtiyiOeQjm0GQJmWyuC9yIsCZmQTQmgE4syQrN
PzWb+LfO8sb1WxMAaXbYt2ilsyhoMEkHySvUHxdcmeHlK00Wg1Lya/h0JPR0hSpl
akC7V9P3r2CvASBB64Qq88CtFPo+HPBW3EAkKPsZAoGAFo0vLeshNm3ipbLOq/CA
1/P2dvAN+M2ss4pLYbsK9mdJUoIWLsjUwsbpZ06PpfgqhbrlWnyyhq9JxBxelMiL
NfCg86FF7BuWeJZ+1Yv6eoOnef2Bdln+FCRl6VgQ5NRQFkTvq0S8x4b0xvqobEa7
H7MjsmsXHLwFlpxEMz3nXNo=
-----END PRIVATE KEY-----
"#;

    const TEST_HANDSHAKE_LEAF_PIN_HEX: &str =
        "ed21ec92fb31dc5ed451109f57c8c59b8be18572ba7384077667b36a85b10323";

    /// PEM 块 → 原始 DER（只取 `-----BEGIN/END-----` 之间的 base64 行）。
    fn pem_to_der(pem: &str) -> Vec<u8> {
        let body: String = pem
            .lines()
            .filter(|line| !line.trim_start().starts_with("-----"))
            .map(str::trim)
            .collect();
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(body)
            .expect("测试证书 PEM base64 必须可解码")
    }

    /// 回环 TLS 服务端：tokio-rustls 监听 127.0.0.1:0，完成握手后对任意 `GET` 回 200 JSON。
    /// 返回 `(端口, 监听任务句柄)`；握手失败的连接被忽略（继续 accept），供 SAN 不匹配用例使用。
    async fn spawn_tls_server() -> (u16, tokio::task::JoinHandle<()>) {
        let leaf_der = tokio_rustls::rustls::pki_types::CertificateDer::from(pem_to_der(
            TEST_HANDSHAKE_LEAF_PEM,
        ));
        let key_der = tokio_rustls::rustls::pki_types::PrivateKeyDer::Pkcs8(
            tokio_rustls::rustls::pki_types::PrivatePkcs8KeyDer::from(pem_to_der(
                TEST_HANDSHAKE_LEAF_KEY_PKCS8_PEM,
            )),
        );
        let provider = std::sync::Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        let config = tokio_rustls::rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("rustls 默认协议版本")
            .with_no_client_auth()
            .with_single_cert(vec![leaf_der], key_der)
            .expect("测试 leaf 证书与 PKCS#8 私钥必须匹配");
        let acceptor = tokio_rustls::TlsAcceptor::from(std::sync::Arc::new(config));
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("绑定回环 TLS 监听");
        let port = listener.local_addr().expect("读取监听端口").port();

        let handle = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let Ok(mut tls) = acceptor.accept(stream).await else {
                        // 握手失败（如主机名/SAN 不匹配）：直接丢弃，继续接受后续连接。
                        return;
                    };
                    // 读到 HTTP 请求头结束即可（测试只需确认收到一个完整请求）。
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 1024];
                    loop {
                        match tls.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => {
                                buf.extend_from_slice(&chunk[..n]);
                                if buf.windows(4).any(|window| window == b"\r\n\r\n") {
                                    break;
                                }
                            }
                        }
                    }
                    let body = format!("{{\"ok\":true,\"pin\":\"{TEST_HANDSHAKE_LEAF_PIN_HEX}\"}}");
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = tls.write_all(response.as_bytes()).await;
                    let _ = tls.flush().await;
                    let _ = tls.shutdown().await;
                });
            }
        });
        (port, handle)
    }

    fn handshake_client_options(pin: Option<String>) -> ClientOptions {
        ClientOptions {
            server_ca: Some(TEST_HANDSHAKE_CA_PEM.to_string()),
            server_pin: pin,
            ..ClientOptions::default()
        }
    }

    fn handshake_timeouts() -> ClientTimeouts {
        ClientTimeouts::from_ms(Some(5_000), Some(5_000), Some(Duration::from_secs(10)))
    }

    #[tokio::test]
    async fn real_tls_handshake_reads_leaf_cert_and_matching_pin_passes() {
        // 内嵌常量防漂移：leaf PEM 解码后的 DER 指纹必须等于 PIN 常量。
        let leaf_der = pem_to_der(TEST_HANDSHAKE_LEAF_PEM);
        assert_eq!(
            digest_hex(&leaf_der),
            TEST_HANDSHAKE_LEAF_PIN_HEX,
            "内嵌 leaf 证书 DER 与 PIN 常量必须一致"
        );
        let (port, server) = spawn_tls_server().await;
        let client = client_with_options(
            ProxyMode::Direct,
            handshake_timeouts(),
            RedirectMode::None,
            handshake_client_options(Some(format!("sha256:{TEST_HANDSHAKE_LEAF_PIN_HEX}"))),
        )
        .expect("直连 + 测试 CA + serverPin 客户端必须构建成功");
        let pin_check = parse_server_pin(Some(&format!("sha256:{TEST_HANDSHAKE_LEAF_PIN_HEX}")))
            .expect("指纹应解析成功")
            .expect("非空配置应得到 pin");

        let response = client
            .get(format!("https://127.0.0.1:{port}/ping"))
            .send()
            .await
            .expect("真实 TLS 握手（CA 校验 + SAN=127.0.0.1）必须成功");
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        // 握手后 reqwest（rustls + tls_info）回包扩展里的 leaf DER 必须能读出来并与 pin 匹配。
        check_response_server_pin(&response, &pin_check)
            .expect("真实握手的 leaf 证书 DER 必须与正确 pin 匹配");
        let body: serde_json::Value = response.json().await.expect("响应应为 JSON");
        assert_eq!(body["ok"], serde_json::json!(true));
        assert_eq!(body["pin"], serde_json::json!(TEST_HANDSHAKE_LEAF_PIN_HEX));
        server.abort();
    }

    #[tokio::test]
    async fn real_tls_handshake_with_wrong_pin_reports_mismatch() {
                let (port, server) = spawn_tls_server().await;
        let wrong_hex = "00".repeat(32);
        let pin = parse_server_pin(Some(&format!("sha256:{wrong_hex}")))
            .expect("格式合法")
            .expect("非空配置应得到 pin");
        let client = client_with_options(
            ProxyMode::Direct,
            handshake_timeouts(),
            RedirectMode::None,
            handshake_client_options(Some(format!("sha256:{wrong_hex}"))),
        )
        .expect("客户端构建成功");

        // pin 是响应级校验：错误 pin 不阻断握手本身，请求仍能拿到响应。
        let response = client
            .get(format!("https://127.0.0.1:{port}/ping"))
            .send()
            .await
            .expect("错误 pin 下握手与请求仍应完成（pin 校验发生在回包之后）");
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let error = check_response_server_pin(&response, &pin)
            .expect_err("错误 pin 必须被拒绝");
        assert!(error.contains("不一致"), "错误文案必须含「不一致」：{error}");
        server.abort();
    }

    #[tokio::test]
    async fn real_tls_handshake_matches_dns_san_localhost_via_resolve() {
                let (port, server) = spawn_tls_server().await;
        // 用 transport.resolve 把 localhost 静态指向回环监听，避免依赖本机 DNS 解析结果。
        let mut resolve = std::collections::BTreeMap::new();
        resolve.insert("localhost".to_string(), vec![format!("127.0.0.1:{port}")]);
        let mut options = handshake_client_options(Some(format!("sha256:{TEST_HANDSHAKE_LEAF_PIN_HEX}")));
        options.resolve = resolve;
        let client = client_with_options(ProxyMode::Direct, handshake_timeouts(), RedirectMode::None, options)
            .expect("带 resolve 的客户端构建成功");
        let pin = parse_server_pin(Some(&format!("sha256:{TEST_HANDSHAKE_LEAF_PIN_HEX}")))
            .expect("格式合法")
            .expect("非空配置应得到 pin");

        let response = client
            .get(format!("https://localhost:{port}/ping"))
            .send()
            .await
            .expect("SAN DNS:localhost 匹配时握手必须成功");
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        check_response_server_pin(&response, &pin).expect("DNS SAN 握手后的 leaf 指纹应匹配");
        server.abort();
    }

    #[tokio::test]
    async fn real_tls_handshake_rejects_hostname_not_in_san() {
                let (port, server) = spawn_tls_server().await;
        // 同一张 CA 信任 + 正确 pin，但 URL 主机名不在证书 SAN 内：必须在握手阶段失败，
        // 证明未关闭主机名校验（不是靠 pin 兜底）。
        let mut resolve = std::collections::BTreeMap::new();
        resolve.insert(
            "wrong-host.invalid".to_string(),
            vec![format!("127.0.0.1:{port}")],
        );
        let mut options = handshake_client_options(Some(format!("sha256:{TEST_HANDSHAKE_LEAF_PIN_HEX}")));
        options.resolve = resolve;
        let client = client_with_options(ProxyMode::Direct, handshake_timeouts(), RedirectMode::None, options)
            .expect("带 resolve 的客户端构建成功");

        let error = client
            .get(format!("https://wrong-host.invalid:{port}/ping"))
            .send()
            .await
            .expect_err("主机名不在 SAN 内时 rustls 必须拒绝握手");
        // reqwest 顶层文案只有 `error sending request`，需沿 `source()` 链取根因，
        // 自证是证书/SAN 校验失败（而非连接超时或 DNS 失败）。
        let mut text = error.to_string();
        let mut cause = std::error::Error::source(&error);
        while let Some(current) = cause {
            text.push_str(" <- ");
            text.push_str(&current.to_string());
            cause = current.source();
        }
        assert!(
            text.contains("certificate")
                || text.contains("Certificate")
                || text.contains("证书")
                || text.contains("NotValidForName")
                || text.contains("InvalidCertificate"),
            "错误应来自证书主机名校验：{text}"
        );
        server.abort();
    }
}
