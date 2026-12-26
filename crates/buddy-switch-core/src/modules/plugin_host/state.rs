//! v2 插件运行期状态（`plugin_state.json` 扩展）。
//!
//! 旧字段 `enabled / order` 形状不动；新增 `options / trusted / sha256`，全部
//! `#[serde(default)]`，旧状态文件照读（缺省回落）。
//!
//! 来源回落语义（M-4）：
//! - 内置（`Bundled`）：缺省启用 / 受信，状态显式停用 / 不信任才覆盖；
//! - 外部（`External`）：缺省停用 / 未信任，清单自写 `enabled:true` / `trust.trusted:true`
//!   不生效，必须状态文件显式启用并信任后方可过闸。
//!
//! 红线：状态文件只存插件选项、信任决策与钉扎哈希，**不存明文凭据**；账号库仍归内核。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

use crate::modules::config::atomic_write;
use crate::modules::plugins::{PluginManifest, PluginSource};

/// `plugin_state.json` 的 v2 形状（v1 超集）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HostPluginStateFile {
    /// 用户覆写的启停：`true` 启用 / `false` 停用；缺省回落按来源语义（见模块头）。
    #[serde(default)]
    pub enabled: HashMap<String, bool>,
    /// 用户排序（顺序即 UI / 加载顺序）。
    #[serde(default)]
    pub order: Vec<String>,
    /// 每插件选项（覆盖清单 `defaultOptions`）；只经 `optionsSchema` 校验。
    #[serde(default)]
    pub options: HashMap<String, Value>,
    /// 用户显式信任决策（id → trusted）；缺省回落按来源语义。
    #[serde(default)]
    pub trusted: HashMap<String, bool>,
    /// 用户钉扎的 SHA-256（id → hex）；缺省回落清单 `trust.sha256`。
    #[serde(default)]
    pub sha256: HashMap<String, String>,
}

impl HostPluginStateFile {
    /// 清单当前是否应启用：状态覆写优先；缺省按来源回落（内置 true / 外部 false）。
    pub fn effective_enabled(&self, manifest: &PluginManifest, source: PluginSource) -> bool {
        let default = match source {
            PluginSource::Bundled => true,
            PluginSource::External => false,
        };
        self.enabled
            .get(&manifest.id)
            .copied()
            .unwrap_or(default)
    }

    /// 清单当前是否被信任：状态信任决策优先；缺省按来源回落（内置 true / 外部 false）。
    pub fn is_trusted(&self, manifest: &PluginManifest, source: PluginSource) -> bool {
        let default = match source {
            PluginSource::Bundled => true,
            PluginSource::External => false,
        };
        self.trusted
            .get(&manifest.id)
            .copied()
            .unwrap_or(default)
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

    /// 从状态文件加载：文件缺失 ⇒ 出厂默认；解析失败 ⇒ 返回错误（调用方可备份原文）。
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = match std::fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(_) => return Ok(Self::default()),
        };
        let state: Self = serde_json::from_str(&raw)
            .map_err(|error| format!("插件状态文件解析失败：{error}"))?;
        Ok(state)
    }

    /// 原子落盘：先建父目录，临时文件 + rename；序列化 / 写盘失败不改动既有文件。
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|error| format!("创建状态目录失败：{error}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|error| format!("序列化插件状态失败：{error}"))?;
        atomic_write(path, &json).map_err(|error| format!("写入插件状态文件失败：{error}"))
    }

    /// 按清单 `optionsSchema` 校验选项（fail-closed）。
    ///
    /// 覆盖 spec §2.4 的 JSON Schema 子集：type / enum / minimum / maximum / required，
    /// 以及嵌套 object.properties / array.items；schema 未列出的键拒绝。
    pub fn validate_options(
        manifest: &PluginManifest,
        options: &Value,
    ) -> Result<(), String> {
        let options = options
            .as_object()
            .ok_or_else(|| "插件选项必须是对象".to_string())?;
        let schema = match manifest.options_schema.as_ref() {
            Some(schema) => schema,
            None => return Ok(()),
        };
        if schema.get("properties").and_then(Value::as_object).is_none() {
            return Err("optionsSchema 缺 properties".to_string());
        }
        validate_options_value(schema, &Value::Object(options.clone()), "选项")
    }
}

/// 递归校验一个选项值（仅覆盖项目允许的 schema 子集；未知子 schema 不拦截）。
fn validate_options_value(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    if let Some(r#type) = schema.get("type").and_then(Value::as_str) {
        let type_ok = match r#type {
            "integer" | "number" => value.is_i64() || value.is_u64() || value.is_f64(),
            "boolean" => value.is_boolean(),
            "string" => value.is_string(),
            "object" => value.is_object(),
            "array" => value.is_array(),
            _ => true,
        };
        if !type_ok {
            return Err(format!("{path} 类型应为 {type}"));
        }
    }
    if let Some(enums) = schema.get("enum").and_then(Value::as_array) {
        if !enums.contains(value) {
            return Err(format!("{path} 不在枚举内"));
        }
    }
    if let Some(min) = schema.get("minimum").and_then(Value::as_f64) {
        if let Some(n) = value.as_f64() {
            if n < min {
                return Err(format!("{path} 小于最小值 {min}"));
            }
        }
    }
    if let Some(max) = schema.get("maximum").and_then(Value::as_f64) {
        if let Some(n) = value.as_f64() {
            if n > max {
                return Err(format!("{path} 大于最大值 {max}"));
            }
        }
    }
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        if let Some(obj) = value.as_object() {
            for key in required.iter().filter_map(Value::as_str) {
                if !obj.contains_key(key) {
                    return Err(format!("{path} 缺少必填项 `{key}`"));
                }
            }
        }
    }
    if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
        if let Some(obj) = value.as_object() {
            for (key, child) in obj {
                let prop = properties
                    .get(key)
                    .ok_or_else(|| format!("{path}.{key} 未在 optionsSchema 声明"))?;
                validate_options_value(prop, child, &format!("{path}.{key}"))?;
            }
        }
    }
    if let Some(items) = schema.get("items") {
        if let Some(arr) = value.as_array() {
            for (index, item) in arr.iter().enumerate() {
                validate_options_value(items, item, &format!("{path}[{index}]"))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::plugins::{PluginManifest, PluginSource};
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

        let state = HostPluginStateFile::load(&path).expect("旧状态文件应可读");
        assert_eq!(state.enabled.get("alpha"), Some(&true));
        assert_eq!(state.order, vec!["alpha"]);
        assert!(state.options.is_empty());
        assert!(state.trusted.is_empty());
        assert!(state.sha256.is_empty());
    }

    #[test]
    fn missing_state_file_defaults() {
        let path = test_path("missing");
        let state = HostPluginStateFile::load(&path).expect("缺失文件应回落默认");
        assert!(state.enabled.is_empty());
        assert!(state.options.is_empty());
    }

    #[test]
    fn corrupt_state_file_reports_error() {
        let path = test_path("corrupt");
        std::fs::write(&path, "{ not valid json").expect("写入损坏状态文件");
        let result = HostPluginStateFile::load(&path);
        assert!(result.is_err(), "损坏文件必须显式报错");
    }

    #[test]
    fn state_roundtrips_through_disk() {
        let path = test_path("roundtrip");
        let mut state = HostPluginStateFile::default();
        state.enabled.insert("alpha".into(), true);
        state.trusted.insert("alpha".into(), true);
        state
            .options
            .insert("alpha".into(), serde_json::json!({ "maxToolLength": 12000 }));
        state.sha256.insert("alpha".into(), "deadbeef".into());
        state.order = vec!["alpha".into()];
        state.save(&path).expect("状态落盘应成功");

        let reopened = HostPluginStateFile::load(&path).expect("重开状态应成功");
        assert_eq!(reopened, state);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn external_plugin_defaults_to_disabled_and_untrusted() {
        let mut manifest = PluginManifest::default();
        manifest.id = "external-x".into();
        manifest.enabled = false;
        let state = HostPluginStateFile::default();
        assert!(!state.effective_enabled(&manifest, PluginSource::External));
        assert!(!state.is_trusted(&manifest, PluginSource::External));
        assert!(state.pinned_sha256(&manifest).is_none());
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn builtin_defaults_to_enabled_and_trusted() {
        let mut manifest = PluginManifest::default();
        manifest.id = "builtin-x".into();
        manifest.enabled = false;
        manifest.trust.trusted = false;
        let state = HostPluginStateFile::default();
        assert!(state.effective_enabled(&manifest, PluginSource::Bundled));
        assert!(state.is_trusted(&manifest, PluginSource::Bundled));
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn state_override_disables_builtin() {
        let mut manifest = PluginManifest::default();
        manifest.id = "builtin-x".into();
        let mut state = HostPluginStateFile::default();
        state.enabled.insert(manifest.id.clone(), false);
        assert!(!state.effective_enabled(&manifest, PluginSource::Bundled));
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn options_validation_checks_type_and_enum() {
        let mut manifest = PluginManifest::default();
        manifest.id = "mw-x".into();
        manifest.options_schema = Some(serde_json::json!({
            "type": "object",
            "properties": {
                "maxToolLength": { "type": "integer", "minimum": 200 },
                "collapseBlankLines": { "type": "boolean" },
                "mode": { "enum": ["keep", "reject"] }
            }
        }));

        let ok = serde_json::json!({ "maxToolLength": 12000, "collapseBlankLines": true, "mode": "keep" });
        assert!(HostPluginStateFile::validate_options(&manifest, &ok).is_ok());

        let bad_type = serde_json::json!({ "maxToolLength": "12000" });
        assert!(HostPluginStateFile::validate_options(&manifest, &bad_type).is_err());

        let bad_enum = serde_json::json!({ "mode": "drop" });
        assert!(HostPluginStateFile::validate_options(&manifest, &bad_enum).is_err());

        let unknown_key = serde_json::json!({ "unknown": 1 });
        assert!(HostPluginStateFile::validate_options(&manifest, &unknown_key).is_err());
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn options_validation_enforces_bounds_required_and_nested() {
        let mut manifest = PluginManifest::default();
        manifest.id = "mw-nested".into();
        manifest.options_schema = Some(serde_json::json!({
            "type": "object",
            "required": ["maxToolLength", "nested"],
            "properties": {
                "maxToolLength": { "type": "integer", "minimum": 200, "maximum": 12000 },
                "nested": {
                    "type": "object",
                    "required": ["enabled"],
                    "properties": {
                        "enabled": { "type": "boolean" },
                        "tags": { "type": "array", "items": { "type": "string" } }
                    }
                }
            }
        }));

        let ok = serde_json::json!({
            "maxToolLength": 200,
            "nested": { "enabled": true, "tags": ["a", "b"] }
        });
        assert!(HostPluginStateFile::validate_options(&manifest, &ok).is_ok());

        for bad in [
            serde_json::json!({ "maxToolLength": 199, "nested": { "enabled": true } }),
            serde_json::json!({ "maxToolLength": 12001, "nested": { "enabled": true } }),
            serde_json::json!({ "maxToolLength": 200 }),
            serde_json::json!({ "maxToolLength": 200, "nested": {} }),
            serde_json::json!({ "maxToolLength": 200, "nested": { "enabled": true, "tags": [1] } }),
            serde_json::json!({ "maxToolLength": 200, "nested": { "enabled": true, "unknown": 1 } }),
        ] {
            assert!(
                HostPluginStateFile::validate_options(&manifest, &bad).is_err(),
                "非法选项应被拒绝：{bad}"
            );
        }
    }
}
