//! 加载裁决（§2.5）：enable → trust → pin → kind×runtime → apiVersion → 权限覆盖 hooks。
//!
//! 在既有五道门之外补三道：`kind×runtime` 合法、`apiVersion` 兼容、`permissions` 覆盖
//! `hooks`；拒绝给出稳定原因码并写审计。fail-closed：任一不过即拒绝，不进入执行面。
//!
//! 端点白名单在动作期由 [`crate::modules::plugins::authorize_endpoint`] 与
//! [`CapabilityBroker`](super::broker::CapabilityBroker) 复核；加载期不做动作级外联。

use crate::modules::plugins::{
    HOST_API_VERSION, PluginKind, PluginManifest, PluginRuntimeKind,
};

use super::state::HostPluginStateFile;
use super::validate::validate_manifest;

/// 裁决稳定原因码（进审计台账与诊断文案）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateReason {
    /// 允许加载 / 执行。
    Allow,
    /// 未启用（外部插件默认不加载；状态停用同此码）。
    DisabledByDefault,
    /// 未显式信任。
    Untrusted,
    /// 钉扎哈希与实际产物不符。
    HashMismatch,
    /// `kind × runtime` 组合非法。
    KindRuntimeIllegal,
    /// `apiVersion` 与宿主不兼容。
    ApiMismatch,
    /// 钩子所需权限未在清单声明。
    PermissionUndeclared,
    /// 请求的端点不在清单白名单内。
    EndpointNotAllowed,
    /// 插件 id 与内置插件冲突（内置优先，外部被丢弃）。
    IdConflict,
    /// 清单形状非法（缺必填项 / 越界 / 未知钩子）。
    ManifestInvalid,
}

impl GateReason {
    /// 可读原因码（审计 / 诊断用）。
    pub fn as_str(self) -> &'static str {
        match self {
            GateReason::Allow => "allow",
            GateReason::DisabledByDefault => "disabled_by_default",
            GateReason::Untrusted => "untrusted",
            GateReason::HashMismatch => "hash_mismatch",
            GateReason::KindRuntimeIllegal => "kind_runtime_illegal",
            GateReason::ApiMismatch => "api_mismatch",
            GateReason::PermissionUndeclared => "permission_undeclared",
            GateReason::EndpointNotAllowed => "endpoint_not_allowed",
            GateReason::IdConflict => "id_conflict",
            GateReason::ManifestInvalid => "manifest_invalid",
        }
    }

    /// 是否放行。
    pub fn is_allowed(self) -> bool {
        matches!(self, GateReason::Allow)
    }
}

/// 一次加载裁决的结论：原因码 + 是否放行。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateDecision {
    pub reason: GateReason,
}

impl GateDecision {
    pub fn allow() -> Self {
        Self {
            reason: GateReason::Allow,
        }
    }

    pub fn deny(reason: GateReason) -> Self {
        Self { reason }
    }

    pub fn is_allowed(&self) -> bool {
        self.reason.is_allowed()
    }
}

/// `kind × runtime` 合法性矩阵（§2.2 / §2.3）。
///
/// | kind | builtin | declarative | sidecar |
/// |:--|:--|:--|:--|
/// | platform | ✓ | – | ✓ |
/// | export | ✓ | – | ✓ |
/// | entry | ✓ | ✓ | – |
/// | protocol | ✓ | – | – |
/// | middleware | ✓ | – | – |
/// | routing | ✓ | ✓ | – |
/// | wiring | ✓ | ✓ | – |
/// | script（legacy） | – | – | ✓ |
///
/// `wasm` 为预留枚举，任何 kind 一律拒绝（未评估，不排期）。
pub fn runtime_allowed(kind: PluginKind, runtime: PluginRuntimeKind) -> bool {
    match runtime {
        PluginRuntimeKind::Wasm => false,
        PluginRuntimeKind::Builtin => matches!(
            kind,
            PluginKind::Platform
                | PluginKind::Export
                | PluginKind::Entry
                | PluginKind::Protocol
                | PluginKind::Middleware
                | PluginKind::Routing
                | PluginKind::Wiring
        ),
        PluginRuntimeKind::Declarative => {
            matches!(kind, PluginKind::Entry | PluginKind::Routing | PluginKind::Wiring)
        }
        PluginRuntimeKind::Sidecar => {
            matches!(kind, PluginKind::Platform | PluginKind::Export | PluginKind::Script)
        }
    }
}

/// 钩子 → 所需权限位映射（中间件 / 网关钩子）。
///
/// 其余 kind 专属钩子（`strategy.rank` / `wiring.*` / `entry.handle`）由内置实现承载，
/// 不映射到网关权限位。
fn hook_permission(hook: &str) -> Option<&'static str> {
    match hook {
        "on_request" | "on_response" => Some("gatewayBody"),
        "on_event" => Some("gatewayStream"),
        _ => None,
    }
}

/// 加载闸门：按既有顺序逐道门裁决，返回首个拒绝原因。
pub struct LoadGate;

impl LoadGate {
    /// 评估清单能否加载。
    ///
    /// - `state`：运行期状态（启停 / 信任 / 钉扎覆写）；
    /// - `expected_sha256`：实际产物哈希（`None` = 无产物可钉扎）。
    pub fn evaluate(
        manifest: &PluginManifest,
        state: &HostPluginStateFile,
        expected_sha256: Option<&str>,
    ) -> GateDecision {
        // 1. 启用门：外部插件出厂默认不加载；用户停用同此码。
        if !state.effective_enabled(manifest) {
            return GateDecision::deny(GateReason::DisabledByDefault);
        }
        // 2. 信任门：未信任不执行。
        if !state.is_trusted(manifest) {
            return GateDecision::deny(GateReason::Untrusted);
        }
        // 3. 钉扎门：声明了钉扎但与实际产物不符 ⇒ 拒绝。
        if let Some(expected) = expected_sha256 {
            match state.pinned_sha256(manifest) {
                Some(pinned) if pinned.eq_ignore_ascii_case(expected) => {}
                _ => return GateDecision::deny(GateReason::HashMismatch),
            }
        }
        // 4. 清单形状 + kind×runtime 合法（缺必填项 / 越界 / 未知钩子一并拦截）。
        if let Some(issue) = validate_manifest(manifest).err() {
            return GateDecision::deny(issue.reason);
        }
        // 5. apiVersion 兼容。
        if manifest.host_api_version() != HOST_API_VERSION {
            return GateDecision::deny(GateReason::ApiMismatch);
        }
        // 6. 权限覆盖 hooks：钩子声明必须对应权限位显式打开。
        for hook in &manifest.hooks {
            let Some(perm) = hook_permission(hook) else {
                continue;
            };
            let permitted = match perm {
                "gatewayBody" => manifest.permissions.gateway_body,
                "gatewayStream" => manifest.permissions.gateway_stream,
                _ => false,
            };
            if !permitted {
                return GateDecision::deny(GateReason::PermissionUndeclared);
            }
        }
        GateDecision::allow()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::plugins::PluginManifest;

    fn trusted_enabled(manifest: &mut PluginManifest) {
        manifest.enabled = true;
        manifest.trust.trusted = true;
    }

    #[test]
    fn wasm_runtime_is_rejected_for_every_kind() {
        for kind in [
            PluginKind::Platform,
            PluginKind::Export,
            PluginKind::Entry,
            PluginKind::Protocol,
            PluginKind::Middleware,
            PluginKind::Routing,
            PluginKind::Wiring,
            PluginKind::Script,
        ] {
            assert!(!runtime_allowed(kind, PluginRuntimeKind::Wasm));
        }
    }

    #[test]
    fn api_mismatch_is_rejected() {
        let mut manifest = PluginManifest::default();
        trusted_enabled(&mut manifest);
        manifest.api_version = Some(99);
        let decision = LoadGate::evaluate(&manifest, &HostPluginStateFile::default(), None);
        assert_eq!(decision.reason, GateReason::ApiMismatch);
    }

    #[test]
    fn gateway_hook_requires_matching_permission() {
        let mut manifest = PluginManifest::default();
        trusted_enabled(&mut manifest);
        manifest.hooks = vec!["on_event".to_string()];
        let decision = LoadGate::evaluate(&manifest, &HostPluginStateFile::default(), None);
        assert_eq!(decision.reason, GateReason::PermissionUndeclared);

        manifest.permissions.gateway_stream = true;
        let decision = LoadGate::evaluate(&manifest, &HostPluginStateFile::default(), None);
        assert!(decision.is_allowed());
    }
}
