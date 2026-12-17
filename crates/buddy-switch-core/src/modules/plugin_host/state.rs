//! v2 插件运行期状态（`plugin_state.json` 扩展）。
//!
//! 旧字段 `enabled / order` 形状不动；新增 `options / trusted / sha256`，全部
//! `#[serde(default)]`，旧状态文件照读（缺省回落清单出厂值）。
//!
//! 红线：状态文件只存插件选项、信任决策与钉扎哈希，**不存明文凭据**；账号库仍归内核。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

use crate::modules::plugins::PluginManifest;

/// `plugin_state.json` 的 v2 形状（v1 超集）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HostPluginStateFile {
    /// 用户覆写的启停：`true` 启用 / `false` 停用；缺省回落清单出厂 `enabled`。
    #[serde(default)]
    pub enabled: HashMap<String, bool>,
    /// 用户排序（顺序即 UI / 加载顺序）。
    #[serde(default)]
    pub order: Vec<String>,
    /// 每插件选项（覆盖清单 `defaultOptions`）；只经 `optionsSchema` 校验。
    #[serde(default)]
    pub options: HashMap<String, Value>,
    /// 用户显式信任决策（id → trusted）；缺省回落清单 `trust.trusted`。
    #[serde(default)]
    pub trusted: HashMap<String, bool>,
    /// 用户钉扎的 SHA-256（id → hex）；缺省回落清单 `trust.sha256`。
    #[serde(default)]
    pub sha256: HashMap<String, String>,
}

impl HostPluginStateFile {
    /// 清单当前是否应启用：用户覆写优先，缺省回落清单出厂 `enabled`。
    pub fn effective_enabled(&self, manifest: &PluginManifest) -> bool {
        self.enabled
            .get(&manifest.id)
            .copied()
            .unwrap_or(manifest.enabled)
    }

    /// 清单当前是否被信任：用户信任决策优先，缺省回落清单 `trust.trusted`。
    pub fn is_trusted(&self, manifest: &PluginManifest) -> bool {
        self.trusted
            .get(&manifest.id)
            .copied()
            .unwrap_or(manifest.trust.trusted)
    }

    /// 生效钉扎哈希：状态文件优先，缺省回落清单 `trust.sha256`。
    pub fn pinned_sha256(&self, manifest: &PluginManifest) -> Option<String> {
        self.sha256
            .get(&manifest.id)
            .cloned()
            .or_else(|| manifest.trust.sha256.clone())
    }

    /// 读取某插件的选项覆写（`None` = 用清单 `defaultOptions`）。
    pub fn options_for(&self, id: &str) -> Option<&Value> {
        self.options.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::plugins::PluginManifest;
    use std::path::PathBuf;

    fn test_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "buddy-switch-host-state-{}-{}-{tag}",
            std::process::id(),
            line!()
        ))
    }

    #[test]
    fn legacy_state_file_reads_with_defaults() {
        let path = test_path("legacy");
        std::fs::write(
            &path,
            r#"{"enabled":{"alpha":true},"order":["alpha"]}"#,
        )
        .expect("写入旧状态文件");

        let raw = std::fs::read_to_string(&path).unwrap();
        let state: HostPluginStateFile = serde_json::from_str(&raw).expect("旧状态文件应可读");
        assert_eq!(state.enabled.get("alpha"), Some(&true));
        assert_eq!(state.order, vec!["alpha"]);
        assert!(state.options.is_empty());
        assert!(state.trusted.is_empty());
        assert!(state.sha256.is_empty());
    }

    #[test]
    fn external_plugin_defaults_to_disabled() {
        let mut manifest = PluginManifest::default();
        manifest.id = "external-x".into();
        manifest.enabled = false;
        let state = HostPluginStateFile::default();
        assert!(!state.effective_enabled(&manifest));
        assert!(!state.is_trusted(&manifest));
        assert!(state.pinned_sha256(&manifest).is_none());
    }
}
