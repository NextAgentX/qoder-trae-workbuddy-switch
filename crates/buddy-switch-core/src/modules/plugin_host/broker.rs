//! CapabilityBroker：受控宿主 API 授权判定骨架（§2.3）。
//!
//! 插件不直接接触 store / 账号库 / HTTP 客户端，只调用宿主暴露的受控 API；授权依据清单
//! `permissions` 与 `endpoints` 白名单。返回的视图类型**只含脱敏字段**（uid / label /
//! 健康态 / 归一化额度），不接触明文凭据。
//!
//! S0 只落地授权判定与脱敏视图形状；真实取数 / 执行由后续工作流经宿主代理接入。

use serde::{Deserialize, Serialize};

use crate::modules::plugins::PluginManifest;

use super::load_gate::GateReason;

/// 受控宿主 API 集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostApi {
    /// 读配置（脱敏视图）。
    ConfigRead,
    /// 写配置（预检 + 备份 + 原子写）。
    ConfigWrite,
    /// 列出账号（脱敏视图：uid / label / 健康态，无 token）。
    AccountsList,
    /// 读取额度（归一化额度结构）。
    QuotaRead,
    /// 签到动作（核心执行既有流程，插件只拿结果）。
    ActionCheckin,
    /// 切号动作（核心执行既有流程，插件只拿结果）。
    ActionSwitch,
    /// 代发 HTTP（强制端点匹配、大小 / 超时上限；不允许任意 host）。
    HttpRequest,
    /// 读插件自己的选项。
    SettingsRead,
    /// 写插件自己的选项（`optionsSchema` 校验）。
    SettingsWrite,
    /// 追加审计条目（总是允许；字段由宿主裁剪）。
    AuditEmit,
}

/// 脱敏账号视图（无 token / 凭据）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountView {
    pub uid: String,
    pub label: String,
    pub healthy: bool,
}

impl AccountView {
    pub fn new(uid: impl Into<String>, label: impl Into<String>, healthy: bool) -> Self {
        Self {
            uid: uid.into(),
            label: label.into(),
            healthy,
        }
    }
}

/// 脱敏额度视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotaView {
    pub scope: String,
    pub uid: String,
    pub remaining: Option<u64>,
}

impl QuotaView {
    pub fn new(scope: impl Into<String>, uid: impl Into<String>, remaining: Option<u64>) -> Self {
        Self {
            scope: scope.into(),
            uid: uid.into(),
            remaining,
        }
    }
}

/// 受控宿主 API 授权判定器。
pub struct CapabilityBroker {
    manifest: PluginManifest,
}

impl CapabilityBroker {
    pub fn new(manifest: PluginManifest) -> Self {
        Self { manifest }
    }

    /// 只读清单引用。
    pub fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    /// 授权判定：按 API 类型核对权限位与端点白名单；越权拒绝并返回稳定原因码。
    ///
    /// - `endpoint`：`HttpRequest` / `QuotaRead` 目标端点 id；其余 API 忽略。
    pub fn authorize(&self, api: HostApi, endpoint: Option<&str>) -> Result<(), GateReason> {
        match api {
            HostApi::ConfigRead => self.require(self.manifest.permissions.read_config),
            HostApi::ConfigWrite => self.require(self.manifest.permissions.write_config),
            HostApi::AccountsList => self.require(self.manifest.permissions.read_config),
            HostApi::ActionCheckin => self.require(self.manifest.permissions.checkin),
            HostApi::ActionSwitch => self.require(self.manifest.permissions.switch_account),
            HostApi::SettingsRead | HostApi::SettingsWrite => {
                self.require(self.manifest.permissions.settings)
            }
            HostApi::AuditEmit => Ok(()),
            HostApi::QuotaRead => {
                self.require(self.manifest.permissions.read_config)?;
                self.require_endpoint(endpoint)
            }
            HostApi::HttpRequest => {
                self.require_endpoint(endpoint)?;
                self.require_network(endpoint)
            }
        }
    }

    fn require(&self, permitted: bool) -> Result<(), GateReason> {
        if permitted {
            Ok(())
        } else {
            Err(GateReason::PermissionUndeclared)
        }
    }

    /// 端点白名单：目标端点必须在清单 `endpoints` 内（空 = 不允许外联）。
    fn require_endpoint(&self, endpoint: Option<&str>) -> Result<(), GateReason> {
        let Some(endpoint) = endpoint else {
            return Err(GateReason::EndpointNotAllowed);
        };
        if self.manifest.endpoints.iter().any(|e| e == endpoint) {
            Ok(())
        } else {
            Err(GateReason::EndpointNotAllowed)
        }
    }

    /// 外联权限：声明了 `network` 端点数组时，目标端点必须在数组内；未声明数组视同无网络权限。
    fn require_network(&self, endpoint: Option<&str>) -> Result<(), GateReason> {
        let Some(endpoint) = endpoint else {
            return Err(GateReason::PermissionUndeclared);
        };
        if self.manifest.permissions.network.iter().any(|n| n == endpoint) {
            Ok(())
        } else {
            Err(GateReason::PermissionUndeclared)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::plugins::PluginManifest;

    fn broker_with(perms: impl FnOnce(&mut crate::modules::plugins::PluginPermissions)) -> CapabilityBroker {
        let mut manifest = PluginManifest::default();
        perms(&mut manifest.permissions);
        CapabilityBroker::new(manifest)
    }

    #[test]
    fn closed_permissions_deny_every_action() {
        let broker = broker_with(|_| {});
        for api in [
            HostApi::ConfigRead,
            HostApi::ConfigWrite,
            HostApi::AccountsList,
            HostApi::QuotaRead,
            HostApi::ActionCheckin,
            HostApi::ActionSwitch,
            HostApi::SettingsRead,
            HostApi::SettingsWrite,
        ] {
            assert_eq!(
                broker.authorize(api, None),
                Err(GateReason::PermissionUndeclared),
                "{api:?} 应被默认拒绝"
            );
        }
        // http.request：未给端点 ⇒ 端点白名单拒绝（无网络权限亦同拒）。
        assert_eq!(
            broker.authorize(HostApi::HttpRequest, None),
            Err(GateReason::EndpointNotAllowed)
        );
        // 审计总是允许。
        assert!(broker.authorize(HostApi::AuditEmit, None).is_ok());
    }

    #[test]
    fn http_request_requires_whitelisted_endpoint() {
        let mut manifest = PluginManifest::default();
        manifest.permissions.network = vec!["https://api.example.com/v1".into()];
        manifest.endpoints = vec!["https://api.example.com/v1".into()];
        let broker = CapabilityBroker::new(manifest);

        assert!(broker
            .authorize(HostApi::HttpRequest, Some("https://api.example.com/v1"))
            .is_ok());
        assert_eq!(
            broker.authorize(HostApi::HttpRequest, Some("https://evil.example.com/")),
            Err(GateReason::EndpointNotAllowed)
        );
    }

    #[test]
    fn views_are_redacted_shapes() {
        let account = AccountView::new("uid-1", "主号", true);
        let quota = QuotaView::new("wb-cn", "uid-1", Some(120));
        assert!(account.label.contains("主号"));
        assert_eq!(quota.remaining, Some(120));
    }
}
