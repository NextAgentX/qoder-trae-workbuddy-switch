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
        let configured = std::mem::replace(builder, reqwest::ClientBuilder::default());
        *builder = configured.add_root_certificate(cert);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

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
}
