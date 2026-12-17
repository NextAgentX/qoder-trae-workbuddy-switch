//! S0 插件底座：注册表 / 加载裁决 / 受控宿主 API / 审计 / 快照热更新。
//!
//! 本轮只做注册、影子校验、零回归；不接网关热路径。现有硬编码表保留一轮作对照源
//! （沿用 `platforms/` 影子双读模式），执行语义 0 变化。
//!
//! - [`PluginRegistry`]：七类 kind 的内置扩展点 + 外部插件；id 冲突内置优先。
//! - [`LoadGate`]：enable → trust → pin → kind×runtime → apiVersion → 权限覆盖 hooks。
//! - [`CapabilityBroker`]：受控宿主 API 授权判定，只返回脱敏视图。
//! - [`HostAuditStore`]：`plugin_audit.jsonl` 新事件集合；旧行可读；禁写正文与凭据。
//! - [`PluginHost`]：`Arc<Snapshot>` 原子替换；`reload()` 热更新，旧快照飞行引用结束后释放。

pub mod audit;
pub mod broker;
pub mod builtin;
pub mod load_gate;
pub mod registry;
pub mod state;
pub mod traits;
pub mod validate;

pub use audit::{
    contains_credential_key, HostAuditEntry, HostAuditLog, HostAuditStore, ALL_EVENTS,
};
pub use broker::{AccountView, CapabilityBroker, HostApi, QuotaView};
pub use load_gate::{GateDecision, GateReason, LoadGate};
pub use registry::{IdConflict, PluginRegistry, RegisteredPlugin};
pub use state::HostPluginStateFile;
pub use traits::{
    EntryPlugin, ExportPlugin, MiddlewarePlugin, PlatformPlugin, ProtocolPlugin,
    RoutingPlugin, WiringPlugin,
};
pub use validate::{validate_manifest, ManifestIssue};

use std::sync::Arc;

/// 只读快照：注册表 + 运行期状态。网关请求只读快照，热更新原子替换 `Arc`。
#[derive(Debug, Clone, Default)]
pub struct PluginSnapshot {
    pub registry: PluginRegistry,
    pub state: HostPluginStateFile,
}

impl PluginSnapshot {
    /// 新快照（注册表 + 状态）。
    pub fn new(registry: PluginRegistry, state: HostPluginStateFile) -> Self {
        Self { registry, state }
    }
}

/// 插件宿主：持有当前快照；`reload()` 原子替换，旧快照在飞行引用结束后自然释放。
pub struct PluginHost {
    snapshot: Arc<PluginSnapshot>,
}

impl Default for PluginHost {
    fn default() -> Self {
        Self::new(PluginSnapshot::default())
    }
}

impl PluginHost {
    /// 由初始快照构建宿主。
    pub fn new(snapshot: PluginSnapshot) -> Self {
        Self {
            snapshot: Arc::new(snapshot),
        }
    }

    /// 内置影子注册表（S0 对照源）。
    pub fn builtin_registry() -> PluginRegistry {
        PluginRegistry::builtin_shadow()
    }

    /// 当前快照的只读 `Arc` 引用（飞行请求持有旧快照期间，`reload` 不释放它）。
    pub fn current(&self) -> Arc<PluginSnapshot> {
        self.snapshot.clone()
    }

    /// 热更新：原子替换为新快照；旧快照在所有飞行引用结束后释放。
    pub fn reload(&mut self, snapshot: PluginSnapshot) {
        self.snapshot = Arc::new(snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reload_atomically_replaces_snapshot_and_keeps_old_ref_alive() {
        let registry = PluginRegistry::builtin_shadow();
        let mut host = PluginHost::new(PluginSnapshot::new(registry, HostPluginStateFile::default()));

        let old = host.current();
        assert_eq!(old.registry.len(), builtin::BUILTIN_SHADOW_IDS.len());

        // 热更新为空注册表；旧 `Arc` 引用仍可读，不受替换影响。
        host.reload(PluginSnapshot::new(
            PluginRegistry::new(),
            HostPluginStateFile::default(),
        ));
        assert!(host.current().registry.is_empty());
        assert_eq!(old.registry.len(), builtin::BUILTIN_SHADOW_IDS.len());
    }
}
