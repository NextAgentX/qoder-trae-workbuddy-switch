//! Magpie `pluginLeft` 模型绑定状态机（镜像上游 `internal/provider/plugin_left.go`）。
//!
//! 上游语义（固定 SHA `1161d7fa...`）：
//! - 卸载插件时，仅携带模型 picks、自身无 endpoint/key 的记录（`OnlyPicks`）从
//!   `providers` 移入 `pluginLeft` 保留区；用户自建记录（有 endpoint 或 key）保留原位；
//! - 重装同名插件时，保留区中 ID 尚未被占用的记录恢复为正式绑定；ID 已被用户新记录
//!   占用的，继续留在保留区，不覆盖用户数据。
//!
//! 本模块为纯内存状态机，不读写磁盘；providers.json 持久化由宿主接线。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// 一条 provider 记录（对齐 Magpie `Provider` 的迁移关键字段）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderRec {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub chat: String,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub extra: BTreeMap<String, Value>,
}

/// 保留区记录：`package` 为插件包名，`provider` 为被移出的绑定。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LeftRecord {
    pub package: String,
    pub provider: ProviderRec,
}

/// `providers.json` 中的 provider 绑定 + pluginLeft 保留区状态。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PluginLeftStore {
    providers: Vec<ProviderRec>,
    plugin_left: Vec<LeftRecord>,
}

/// 重装恢复结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TakeBackReport {
    /// 恢复为正式绑定的 provider ID。
    pub restored: Vec<String>,
    /// 因 ID 已被占用而仍留在保留区的 ID。
    pub kept_asides: Vec<String>,
}

impl PluginLeftStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 一条记录是否只有模型 picks、没有自己的 endpoint/key（上游 `OnlyPicks`）。
    pub fn only_picks(p: &ProviderRec) -> bool {
        p.key.is_empty() && p.chat.is_empty()
    }

    /// 用现有 providers 初始化（迁移备份侧）。
    pub fn with_providers(providers: Vec<ProviderRec>) -> Self {
        Self {
            providers,
            plugin_left: Vec::new(),
        }
    }

    /// 卸载插件：把 `ids` 中属于该插件、且 `OnlyPicks` 的记录移入保留区。
    ///
    /// 同一 provider ID 之前已在保留区的，被本次记录替换（上游
    /// `DeleteFunc(l.Provider.ID == p.ID)` 语义）。
    pub fn set_aside(&mut self, pkg: &str, ids: &[String]) {
        let mut keep: Vec<ProviderRec> = Vec::with_capacity(self.providers.len());
        let mut moved = false;
        for p in &self.providers {
            if ids.iter().any(|id| id == &p.id) && Self::only_picks(p) {
                self.plugin_left
                    .retain(|l| l.provider.id != p.id);
                self.plugin_left.push(LeftRecord {
                    package: pkg.to_string(),
                    provider: p.clone(),
                });
                moved = true;
                continue;
            }
            keep.push(p.clone());
        }
        if moved {
            self.providers = keep;
        }
    }

    /// 重装插件：把 `pkg` 保留区中 ID 尚未被占用的记录恢复为正式绑定。
    pub fn take_back(&mut self, pkg: &str) -> TakeBackReport {
        if !self.plugin_left.iter().any(|l| l.package == pkg) {
            return TakeBackReport::default();
        }
        let mut restored: Vec<String> = Vec::new();
        let mut kept: Vec<String> = Vec::new();
        let mut remaining: Vec<LeftRecord> = Vec::with_capacity(self.plugin_left.len());
        for l in &self.plugin_left {
            if l.package == pkg
                && !self.providers.iter().any(|p| p.id == l.provider.id)
            {
                self.providers.push(l.provider.clone());
                restored.push(l.provider.id.clone());
            } else {
                if l.package == pkg {
                    kept.push(l.provider.id.clone());
                }
                remaining.push(l.clone());
            }
        }
        self.plugin_left = remaining;
        TakeBackReport {
            restored,
            kept_asides: kept,
        }
    }

    /// 模拟「重新安装同名插件」事件：安装成功后把保留绑定放回。
    pub fn on_plugin_installed(&mut self, pkg: &str) -> TakeBackReport {
        self.take_back(pkg)
    }

    pub fn provider_ids(&self) -> Vec<String> {
        self.providers.iter().map(|p| p.id.clone()).collect()
    }

    pub fn left_records(&self) -> &[LeftRecord] {
        &self.plugin_left
    }

    pub fn left_for_package(&self, pkg: &str) -> Vec<&ProviderRec> {
        self.plugin_left
            .iter()
            .filter(|l| l.package == pkg)
            .map(|l| &l.provider)
            .collect()
    }

    /// 序列化为 JSON（报告/落库前用 `redact_row_for_report` 再过一遍脱敏）。
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(id: &str, key: &str, chat: &str, models: &[&str]) -> ProviderRec {
        ProviderRec {
            id: id.to_string(),
            name: String::new(),
            key: key.to_string(),
            chat: chat.to_string(),
            models: models.iter().map(|s| s.to_string()).collect(),
            extra: BTreeMap::new(),
        }
    }

    #[test]
    fn set_aside_moves_only_plugin_picks_keeps_user_providers() {
        let mut store = PluginLeftStore::with_providers(vec![
            // 用户自建（有 key + endpoint），保留
            provider("zap", "sk-mine", "https://zap.example/v1", &["z-1"]),
            // 插件 picks
            provider("foo", "", "", &["foo-1", "foo-2"]),
            provider("zap-plugin", "", "", &["zap-big"]),
            // 另一插件共享
            provider("shared", "", "", &["s-1"]),
            // 另一插件独占
            provider("bar", "", "", &["bar-1"]),
            // 内置 picks
            provider("claude", "", "", &["claude-sonnet"]),
            // 用户自建
            provider("mine", "sk-2", "https://mine.example/v1", &[]),
        ]);
        store.set_aside("@x/opencode-foo-auth", &["foo".to_string(), "zap-plugin".to_string()]);

        let mut ids = store.provider_ids();
        ids.sort();
        assert_eq!(ids, vec!["bar", "claude", "mine", "shared", "zap"]);

        let mut left: Vec<String> = store.left_records().iter().map(|l| l.provider.id.clone()).collect();
        left.sort();
        assert_eq!(left, vec!["foo", "zap-plugin"]);
        assert!(store.left_for_package("@x/opencode-foo-auth").iter().all(|p| p.models.contains(&"foo-1".to_string()) || p.id == "zap-plugin"));
    }

    #[test]
    fn reinstall_restores_picks_other_plugin_stays_aside() {
        let mut store = PluginLeftStore::with_providers(vec![
            provider("foo", "", "", &["foo-1", "foo-2"]),
            provider("zap-plugin", "", "", &["zap-big"]),
            provider("bar", "", "", &["bar-1"]),
        ]);
        store.set_aside("@x/foo-auth", &["foo".to_string(), "zap-plugin".to_string()]);
        store.set_aside("@x/bar-auth", &["bar".to_string()]);

        let report = store.on_plugin_installed("@x/foo-auth");
        let mut restored = report.restored.clone();
        restored.sort();
        assert_eq!(restored, vec!["foo", "zap-plugin"]);
        assert_eq!(report.kept_asides, Vec::<String>::new());

        let mut ids = store.provider_ids();
        ids.sort();
        assert_eq!(ids, vec!["foo", "zap-plugin"]);
        // bar 未重装，仍在保留区
        assert_eq!(store.left_for_package("@x/bar-auth").len(), 1);
        assert!(store.left_for_package("@x/foo-auth").is_empty());
    }

    #[test]
    fn reinstall_keeps_user_record_under_taken_id() {
        let mut store = PluginLeftStore::with_providers(vec![provider("foo", "", "", &["foo-1"])]);
        store.set_aside("@x/foo-auth", &["foo".to_string()]);
        // 用户在 foo 这个 ID 下新建了自建 provider
        store.providers.push(provider("foo", "sk-3", "https://foo.example/v1", &[]));

        let report = store.on_plugin_installed("@x/foo-auth");
        assert_eq!(report.restored, Vec::<String>::new());
        assert_eq!(report.kept_asides, vec!["foo"]);
        assert_eq!(store.providers.len(), 1);
        assert_eq!(store.providers[0].key, "sk-3");
    }

    #[test]
    fn only_picks_rule() {
        assert!(PluginLeftStore::only_picks(&provider("x", "", "", &["m1"])));
        assert!(!PluginLeftStore::only_picks(&provider("x", "sk-1", "", &["m1"])));
        assert!(!PluginLeftStore::only_picks(&provider("x", "", "https://x/v1", &["m1"])));
    }

    #[test]
    fn repeated_set_aside_replaces_old_left_record() {
        let mut store = PluginLeftStore::with_providers(vec![provider("foo", "", "", &["old-model"])]);
        store.set_aside("@x/foo-auth", &["foo".to_string()]);
        let mut updated = provider("foo", "", "", &["new-model"]);
        updated.models = vec!["new-model".to_string()];
        store.providers.push(updated);
        store.set_aside("@x/foo-auth", &["foo".to_string()]);
        let left = store.left_for_package("@x/foo-auth");
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].models, vec!["new-model"]);
    }

    #[test]
    fn json_roundtrip_preserves_store() {
        let mut store = PluginLeftStore::with_providers(vec![provider("foo", "", "", &["m1"])]);
        store.set_aside("@x/foo-auth", &["foo".to_string()]);
        let v = store.to_json();
        let restored: PluginLeftStore = serde_json::from_value(v).unwrap();
        assert_eq!(restored, store);
    }

    #[test]
    fn empty_store_take_back_is_noop() {
        let mut store = PluginLeftStore::new();
        let report = store.on_plugin_installed("@x/none");
        assert!(report.restored.is_empty());
        assert!(report.kept_asides.is_empty());
        assert!(store.left_records().is_empty());
    }

    #[test]
    fn reinstall_different_package_leaves_left_intact() {
        let mut store = PluginLeftStore::with_providers(vec![provider("bar", "", "", &["b1"])]);
        store.set_aside("@x/bar-auth", &["bar".to_string()]);
        let report = store.on_plugin_installed("@x/foo-auth");
        assert!(report.restored.is_empty());
        assert_eq!(store.left_for_package("@x/bar-auth").len(), 1);
    }

    #[test]
    fn extra_fields_roundtrip_in_json() {
        let mut p = provider("foo", "", "", &["m1"]);
        p.extra.insert("description".to_string(), Value::String("hi".to_string()));
        let v = serde_json::to_value(&p).unwrap();
        let restored: ProviderRec = serde_json::from_value(v).unwrap();
        assert_eq!(restored, p);
    }
}
