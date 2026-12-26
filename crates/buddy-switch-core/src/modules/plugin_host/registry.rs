//! 插件注册表：按七类 kind 注册内置扩展点与外部插件；id 冲突时内置优先并记 `id_conflict`。
//!
//! S0 只做注册与影子校验；注册表不接网关热路径。内置影子清单见 [`super::builtin`]。

use std::collections::HashMap;

use crate::modules::plugins::{PluginKind, PluginManifest, PluginSource};

use super::builtin;

/// 目录里的一条已注册插件：清单 + 来源 + 是否内置。
#[derive(Debug, Clone)]
pub struct RegisteredPlugin {
    pub manifest: PluginManifest,
    pub source: PluginSource,
    pub builtin: bool,
}

/// id 冲突记录：内置优先，后出现的外部条目被丢弃。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdConflict {
    /// 冲突的插件 id。
    pub id: String,
    /// 保留方（`builtin` / `external`）。
    pub kept: String,
    /// 丢弃方。
    pub dropped: String,
}

/// 插件注册表（内置 + 外部）。
#[derive(Debug, Clone, Default)]
pub struct PluginRegistry {
    plugins: HashMap<String, RegisteredPlugin>,
    conflicts: Vec<IdConflict>,
}

impl PluginRegistry {
    /// 空注册表。
    pub fn new() -> Self {
        Self::default()
    }

    /// 内置影子注册表（S0 对照源）。
    pub fn builtin_shadow() -> Self {
        let mut registry = Self::new();
        for manifest in builtin::builtin_shadow_manifests() {
            registry.register_builtin(manifest);
        }
        registry
    }

    /// 注册一条内置插件（同 id 覆盖内置记录；内置之间不记冲突）。
    pub fn register_builtin(&mut self, manifest: PluginManifest) {
        self.plugins.insert(
            manifest.id.clone(),
            RegisteredPlugin {
                manifest,
                source: PluginSource::Bundled,
                builtin: true,
            },
        );
    }

    /// 注册一条外部插件。
    ///
    /// 与内置 / 既有 id 冲突 ⇒ 拒绝纳入并记 [`IdConflict`]（内置优先）；返回是否纳入。
    pub fn register_external(&mut self, manifest: PluginManifest) -> bool {
        if let Some(existing) = self.plugins.get(&manifest.id) {
            self.conflicts.push(IdConflict {
                id: manifest.id.clone(),
                kept: if existing.builtin { "builtin" } else { "external" }.to_string(),
                dropped: "external".to_string(),
            });
            return false;
        }
        self.plugins.insert(
            manifest.id.clone(),
            RegisteredPlugin {
                manifest,
                source: PluginSource::External,
                builtin: false,
            },
        );
        true
    }

    /// 按 id 查找。
    pub fn get(&self, id: &str) -> Option<&RegisteredPlugin> {
        self.plugins.get(id)
    }

    /// 按 kind 列出全部已注册插件（顺序不保证；排序由调用方按 `order` / id 字典序处理）。
    pub fn by_kind(&self, kind: PluginKind) -> Vec<&RegisteredPlugin> {
        self.plugins
            .values()
            .filter(|entry| entry.manifest.kind == kind)
            .collect()
    }

    /// 冲突记录（扫描阶段产生的 `id_conflict`）。
    pub fn conflicts(&self) -> &[IdConflict] {
        &self.conflicts
    }

    /// 全部已注册 id。
    pub fn ids(&self) -> Vec<String> {
        self.plugins.keys().cloned().collect()
    }

    /// 已注册条目数。
    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    /// 是否为空注册表。
    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// 遍历已注册插件。
    pub fn iter(&self) -> impl Iterator<Item = &RegisteredPlugin> {
        self.plugins.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn external_conflicting_with_builtin_is_dropped_and_recorded() {
        let mut registry = PluginRegistry::builtin_shadow();
        let mut external = PluginManifest::default();
        external.id = "mw-model-map".to_string();
        external.name = "冒名外部插件".to_string();

        let admitted = registry.register_external(external);
        assert!(!admitted);
        assert_eq!(registry.conflicts().len(), 1);
        let conflict = &registry.conflicts()[0];
        assert_eq!(conflict.id, "mw-model-map");
        assert_eq!(conflict.kept, "builtin");
        assert_eq!(conflict.dropped, "external");
    }

    #[test]
    fn shadow_registry_covers_seven_kinds() {
        let registry = PluginRegistry::builtin_shadow();
        for kind in [
            PluginKind::Protocol,
            PluginKind::Routing,
            PluginKind::Middleware,
            PluginKind::Wiring,
            PluginKind::Entry,
            PluginKind::Platform,
            PluginKind::Export,
        ] {
            assert!(!registry.by_kind(kind).is_empty(), "{kind:?} 应有影子注册");
        }
        assert_eq!(registry.len(), builtin::BUILTIN_SHADOW_IDS.len());
    }
}
