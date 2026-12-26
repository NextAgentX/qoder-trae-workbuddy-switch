//! 宿主能力 Broker：受控动作 API + 端点白名单复核。
//!
//! S0 冻结**调用面**（参数 / 返回形状 / 权限位），具体执行由 S1–S4 各工作流落地。
//! 动作一律经本 Broker 申报：插件不直接持 HTTP 客户端、账号库、凭据、配置读写句柄。
//!
//! 端点校验做归一化比对（scheme / host 小写、默认端口剥离、userinfo / query / fragment
//! 剥离、路径段安全归一化、host 精确匹配拒绝子域、路径前缀按 `/` 边界匹配），杜绝
//! `a.com@evil.com`、`/api` vs `/api2` 这类字符串绕过。
//!
//! 权限 ↔ 端点复核表（spec §2.3）：
//! - `quota.read`：`permissions.readConfig` + 端点放行（本地读账号额度也走白名单，避免
//!   插件借本地读取通道访问未授权上游）；
//! - 网络调用：`permissions.network` 端点放行 + 清单 `endpoints` 白名单；`network` 为空
//!   表示不允许外联（fail-closed）。

use super::load_gate::{GateDecision, GateReason};
use crate::modules::plugins::PluginManifest;
use serde::{Deserialize, Serialize};

/// 账号脱敏视图（不暴露凭据 / 内部 id）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub id: String,
    pub nickname: String,
    pub scopes: Vec<String>,
}

/// 额度视图（脱敏；不含凭据）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaView {
    pub account_id: String,
    pub balance: Option<f64>,
    pub expires_at: Option<String>,
}

/// 宿主开放 API 标识（S0 冻结调用面；执行由 S1–S4 落地）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostApi {
    QuotaRead,
    NetworkCall,
    ConfigRead,
    ConfigWrite,
}

/// 归一化后的端点（比对用）。
#[derive(Debug, Clone, PartialEq, Eq)]
struct NormalizedEndpoint {
    scheme: String,
    host: String,
    port: Option<u16>,
    path: String,
}

fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "https" => Some(443),
        "http" => Some(80),
        _ => None,
    }
}

/// 路径段归一化：折叠 `.` / `..` / 重复斜杠；保留根 `/`。
fn normalize_path(path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s),
        }
    }
    let out = segments.join("/");
    if out.is_empty() {
        "/".to_string()
    } else {
        format!("/{out}")
    }
}

/// 解析并归一化端点；形状非法（无 scheme / 无 host / 非法端口 / 内嵌 userinfo）一律拒绝。
fn normalize_endpoint(raw: &str) -> Result<NormalizedEndpoint, GateReason> {
    let rest = raw.trim();
    let (scheme, authority_path) = rest
        .split_once("://")
        .ok_or(GateReason::EndpointNotAllowed)?;
    let scheme = scheme.to_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(GateReason::EndpointNotAllowed);
    }

    let mut authority_path = authority_path;
    if let Some(idx) = authority_path.find('#') {
        authority_path = &authority_path[..idx];
    }
    if let Some(idx) = authority_path.find('?') {
        authority_path = &authority_path[..idx];
    }

    let (authority, path) = match authority_path.find('/') {
        Some(idx) => (&authority_path[..idx], &authority_path[idx..]),
        None => (authority_path, "/"),
    };

    // 内嵌 userinfo（`api.example.com@evil.com`）：直接拒绝，不剥离后按伪造 host 放行。
    if authority.contains('@') {
        return Err(GateReason::EndpointNotAllowed);
    }

    let (host, port) = match authority.rsplit_once(':') {
        Some((h, raw_port)) => {
            let port: u16 = raw_port
                .parse()
                .map_err(|_| GateReason::EndpointNotAllowed)?;
            (h, Some(port))
        }
        None => (authority, None),
    };
    let host = host.to_lowercase();
    if host.is_empty() || host.chars().any(|c| c.is_whitespace()) {
        return Err(GateReason::EndpointNotAllowed);
    }
    let port = match port {
        Some(p) if Some(p) == default_port(&scheme) => None,
        other => other,
    };

    Ok(NormalizedEndpoint {
        scheme,
        host,
        port,
        path: normalize_path(path),
    })
}

/// 路径前缀按 `/` 边界匹配：`/api` 不得命中 `/api2`，`/api` 命中 `/api/chat`。
fn path_starts_with(prefix: &str, target: &str) -> bool {
    if target == prefix {
        return true;
    }
    match target.strip_prefix(prefix) {
        Some(rest) => rest.is_empty() || rest.starts_with('/'),
        None => false,
    }
}

fn endpoint_matches(allowed: &NormalizedEndpoint, target: &NormalizedEndpoint) -> bool {
    allowed.scheme == target.scheme
        && allowed.host == target.host // 精确匹配：拒绝子域 / 后缀绕过
        && allowed.port == target.port
        && path_starts_with(&allowed.path, &target.path)
}

/// 能力 Broker：按清单权限位与端点白名单复核受控动作。
pub struct CapabilityBroker<'a> {
    manifest: &'a PluginManifest,
}

impl<'a> CapabilityBroker<'a> {
    /// 绑定清单的 Broker。
    pub fn new(manifest: &'a PluginManifest) -> Self {
        Self { manifest }
    }

    /// 复核端点是否在清单白名单内（归一化后比对）。
    fn authorize_endpoint(&self, endpoint: &str) -> Result<(), GateReason> {
        let target = normalize_endpoint(endpoint)?;
        for allowed in &self.manifest.endpoints {
            let allowed = normalize_endpoint(allowed)?;
            if endpoint_matches(&allowed, &target) {
                return Ok(());
            }
        }
        Err(GateReason::EndpointNotAllowed)
    }

    /// 额度读取：`permissions.readConfig` + 端点放行（§2.3）。
    pub fn authorize_quota_read(&self, endpoint: &str) -> GateDecision {
        if !self.manifest.permissions.read_config {
            return GateDecision::deny(GateReason::PermissionUndeclared);
        }
        match self.authorize_endpoint(endpoint) {
            Ok(()) => GateDecision::allow(),
            Err(reason) => GateDecision::deny(reason),
        }
    }

    /// 网络调用：`permissions.network` 端点放行 + 清单 `endpoints` 白名单（§2.3）。
    ///
    /// `permissions.network` 为空 = 未声明任何允许外联的端点 ⇒ fail-closed。
    pub fn authorize_network_call(&self, endpoint: &str) -> GateDecision {
        if self.manifest.permissions.network.is_empty() {
            return GateDecision::deny(GateReason::PermissionUndeclared);
        }
        let target = match normalize_endpoint(endpoint) {
            Ok(target) => target,
            Err(reason) => return GateDecision::deny(reason),
        };
        let network_allows = self.manifest.permissions.network.iter().any(|allowed| {
            normalize_endpoint(allowed)
                .map(|allowed| endpoint_matches(&allowed, &target))
                .unwrap_or(false)
        });
        if !network_allows {
            return GateDecision::deny(GateReason::EndpointNotAllowed);
        }
        match self.authorize_endpoint(endpoint) {
            Ok(()) => GateDecision::allow(),
            Err(reason) => GateDecision::deny(reason),
        }
    }

    /// 读取内核配置（不接触凭据；账号库 / 凭据 / 事务归内核）。
    pub fn authorize_config_read(&self) -> GateDecision {
        if self.manifest.permissions.read_config {
            GateDecision::allow()
        } else {
            GateDecision::deny(GateReason::PermissionUndeclared)
        }
    }

    /// 写入内核配置（不含账号库 / 凭据）。
    pub fn authorize_config_write(&self) -> GateDecision {
        if self.manifest.permissions.write_config {
            GateDecision::allow()
        } else {
            GateDecision::deny(GateReason::PermissionUndeclared)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::plugins::{PluginPermissions, PluginRuntimeKind};

    #[allow(clippy::field_reassign_with_default)]
    fn manifest(endpoints: Vec<&str>, read_config: bool, write_config: bool) -> PluginManifest {
        let mut m = PluginManifest::default();
        m.id = "broker-test".into();
        m.name = "Broker 测试".into();
        m.kind = crate::modules::plugins::PluginKind::Platform;
        m.runtime = PluginRuntimeKind::Builtin;
        m.api_version = Some(1);
        m.version = Some("1.0.0".into());
        m.compat = Some(crate::modules::plugins::CompatPolicy::default());
        m.endpoints = endpoints.iter().map(|s| s.to_string()).collect();
        m.permissions = PluginPermissions {
            read_config,
            write_config,
            ..Default::default()
        };
        m
    }

    #[test]
    fn quota_read_without_permission_is_denied() {
        let manifest = manifest(vec!["https://api.example.com/v1"], false, false);
        let broker = CapabilityBroker::new(&manifest);
        let decision = broker.authorize_quota_read("api.example.com/v1");
        assert_eq!(decision.reason, GateReason::PermissionUndeclared);
    }

    #[test]
    fn quota_read_without_endpoint_is_denied() {
        let manifest = manifest(vec![], true, false);
        let broker = CapabilityBroker::new(&manifest);
        let decision = broker.authorize_quota_read("api.example.com/v1");
        assert_eq!(decision.reason, GateReason::EndpointNotAllowed);
    }

    #[test]
    fn network_call_without_permission_is_denied() {
        let manifest = manifest(vec!["https://api.example.com/v1"], true, false);
        let broker = CapabilityBroker::new(&manifest);
        let decision = broker.authorize_network_call("api.example.com/v1");
        assert_eq!(decision.reason, GateReason::PermissionUndeclared);
    }

    #[test]
    fn network_call_requires_declared_network_allowlist() {
        // 仅声明 endpoints 白名单、permissions.network 为空 ⇒ 不允许外联。
        let mut empty_network = manifest(vec!["https://api.example.com/v1"], true, false);
        let broker = CapabilityBroker::new(&empty_network);
        assert_eq!(
            broker.authorize_network_call("https://api.example.com/v1").reason,
            GateReason::PermissionUndeclared
        );

        // 显式声明 network 端点后放行；不在 network / endpoints 内的目标拒绝。
        empty_network.permissions.network = vec!["https://api.example.com/v1".into()];
        let broker = CapabilityBroker::new(&empty_network);
        assert!(broker
            .authorize_network_call("https://api.example.com:443/v1/chat")
            .is_allowed());
        assert_eq!(
            broker
                .authorize_network_call("https://evil.example.com/v1")
                .reason,
            GateReason::EndpointNotAllowed
        );

        // network 放行但不在 endpoints 白名单内仍拒绝（两重校验）。
        empty_network.permissions.network = vec!["https://api.example.com/v2".into()];
        let broker = CapabilityBroker::new(&empty_network);
        assert_eq!(
            broker.authorize_network_call("https://api.example.com/v2").reason,
            GateReason::EndpointNotAllowed
        );
    }

    #[test]
    fn allowed_endpoint_passes_after_normalization() {
        let manifest = manifest(vec!["https://api.example.com/v1"], true, true);
        let broker = CapabilityBroker::new(&manifest);
        // 默认端口、query / fragment、路径大小写与末尾斜杠都不应影响比对。
        let cases = [
            "https://api.example.com/v1",
            "https://api.example.com:443/v1",
            "https://api.example.com/v1?token=secret#frag",
            "https://api.example.com/v1/",
            "HTTPS://API.EXAMPLE.COM/v1/chat",
        ];
        for endpoint in cases {
            assert!(
                broker.authorize_quota_read(endpoint).is_allowed(),
                "{endpoint} 应在白名单内"
            );
        }
    }

    #[test]
    fn userinfo_host_swap_is_rejected() {
        let manifest = manifest(vec!["https://api.example.com/v1"], true, true);
        let broker = CapabilityBroker::new(&manifest);
        let decision = broker.authorize_quota_read("https://api.example.com@evil.com/v1");
        assert_eq!(decision.reason, GateReason::EndpointNotAllowed);
    }

    #[test]
    fn subdomain_or_suffix_host_is_rejected() {
        let manifest = manifest(vec!["https://example.com/v1"], true, true);
        let broker = CapabilityBroker::new(&manifest);
        for host in ["evil-example.com", "evil.example.com", "example.com.evil.com"] {
            let decision = broker.authorize_quota_read(&format!("https://{host}/v1"));
            assert_eq!(decision.reason, GateReason::EndpointNotAllowed, "{host} 应拒绝");
        }
    }

    #[test]
    fn path_prefix_boundary_is_enforced() {
        let manifest = manifest(vec!["https://x.com/api"], true, true);
        let broker = CapabilityBroker::new(&manifest);
        // `/api2` 不得被 `/api` 前缀命中。
        assert_eq!(
            broker.authorize_quota_read("https://x.com/api2").reason,
            GateReason::EndpointNotAllowed
        );
        assert_eq!(
            broker.authorize_quota_read("https://x.com/api").reason,
            GateReason::Allow
        );
        assert!(broker
            .authorize_quota_read("https://x.com/api/chat")
            .is_allowed());
    }

    #[test]
    fn malformed_endpoint_is_rejected() {
        let manifest = manifest(vec!["https://x.com"], true, true);
        let broker = CapabilityBroker::new(&manifest);
        for bad in ["not-a-url", "ftp://x.com", "https://", "https://x:99999/v1"] {
            assert_eq!(
                broker.authorize_quota_read(bad).reason,
                GateReason::EndpointNotAllowed,
                "{bad} 应拒绝"
            );
        }
    }
}
