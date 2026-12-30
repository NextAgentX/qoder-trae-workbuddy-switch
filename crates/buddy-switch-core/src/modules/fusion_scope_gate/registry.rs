//! 设置项 / 特性开关注册表：类型化 schema、默认值、覆写权、别名归一与敏感标记。
//!
//! # 上游锚点
//!
//! - cc-switch `src-tauri/src/settings.rs`：设置字段分散在 `AppSettings` 各字段，
//!   名单类字段只经 `set_app_managed` / `set_feature_enabled` 改（`:1719-1767`）；
//!   未知功能 ID 原样保留、不影响别的功能（`:1008-1013`、`:1037-1042`）。
//! - Magpie `internal/settings/settings.go`：单源设置 schema，越界非法值回退默认；
//!   秘密字段不回明文（`internal/gateway/settings_mcp.go:83`）。
//!
//! 注册表是本模块的**单源 schema**：求值（[`super::resolver`]）与批量预检
//! （[`super::policy`]）都只认这里登记过的键，避免 GUI/CLI/后端两套口径漂移。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 设置值类型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ValueKind {
    /// 布尔。
    Bool,
    /// 整数，带可选上下界（闭区间）。
    Int {
        min: Option<i64>,
        max: Option<i64>,
    },
    /// 浮点。
    Float,
    /// 字符串枚举白名单。
    StringEnum { choices: Vec<String> },
    /// 字符串列表。
    StringList,
}

/// 一个设置项的 schema。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingSpec {
    /// 规范键名（注册表内唯一）。
    pub key: String,
    pub kind: ValueKind,
    /// 缺省值（必须通过类型校验）。
    pub default: Value,
    /// 所属域（如 `app` / `feature` / `proxy` / `privacy`）。
    pub domain: String,
    /// 是否允许被更具体的下层作用域覆写；`false` 时只取设备级及以上。
    pub overridable: bool,
    /// 废弃别名：读取时归一到 `key`，写入仍写规范键。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// schema 版本号。
    pub schema_version: u32,
    /// 敏感秘密标记：导出快照/审计 diff 时掩码，绝不回明文。
    pub is_secret: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// 注册表错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// 键重复注册。
    DuplicateKey(String),
    /// 别名与已有键/别名冲突。
    DuplicateAlias { alias: String, existing: String },
    /// 缺省值不满足类型/范围约束。
    InvalidDefault { key: String, reason: String },
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegistryError::DuplicateKey(k) => write!(f, "设置键 `{k}` 重复注册"),
            RegistryError::DuplicateAlias { alias, existing } => {
                write!(f, "别名 `{alias}` 与已有 `{existing}` 冲突")
            }
            RegistryError::InvalidDefault { key, reason } => {
                write!(f, "`{key}` 缺省值非法：{reason}")
            }
        }
    }
}

impl std::error::Error for RegistryError {}

/// 类型/范围校验；返回 `Err(原因)` 时调用方应回退上一层或默认值。
pub fn validate_value(kind: &ValueKind, value: &Value) -> Result<(), String> {
    match kind {
        ValueKind::Bool => {
            if value.as_bool().is_some() {
                Ok(())
            } else {
                Err("期望布尔值".to_string())
            }
        }
        ValueKind::Int { min, max } => {
            let n = value
                .as_i64()
                .ok_or_else(|| "期望整数".to_string())?;
            if let Some(lo) = min {
                if n < *lo {
                    return Err(format!("整数 {n} 小于下界 {lo}"));
                }
            }
            if let Some(hi) = max {
                if n > *hi {
                    return Err(format!("整数 {n} 大于上界 {hi}"));
                }
            }
            Ok(())
        }
        ValueKind::Float => {
            if value.as_f64().is_some() {
                Ok(())
            } else {
                Err("期望数值".to_string())
            }
        }
        ValueKind::StringEnum { choices } => {
            let s = value
                .as_str()
                .ok_or_else(|| "期望字符串枚举值".to_string())?;
            if choices.iter().any(|c| c == s) {
                Ok(())
            } else {
                Err(format!("`{s}` 不在白名单 {}", choices.join("/")))
            }
        }
        ValueKind::StringList => {
            let arr = value
                .as_array()
                .ok_or_else(|| "期望字符串列表".to_string())?;
            for item in arr {
                if item.as_str().is_none() {
                    return Err("列表元素必须是字符串".to_string());
                }
            }
            Ok(())
        }
    }
}

/// 设置项注册表（单源 schema）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Registry {
    specs: BTreeMap<String, SettingSpec>,
    alias_to_key: BTreeMap<String, String>,
    schema_version: u32,
}

impl Registry {
    pub fn new(schema_version: u32) -> Self {
        Registry {
            specs: BTreeMap::new(),
            alias_to_key: BTreeMap::new(),
            schema_version,
        }
    }

    /// 注册表 schema 版本号。
    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }

    /// 登记一个设置项；重复键/别名拒绝，缺省值非法拒绝。
    pub fn register(&mut self, spec: SettingSpec) -> Result<(), RegistryError> {
        validate_value(&spec.kind, &spec.default).map_err(|reason| {
            RegistryError::InvalidDefault {
                key: spec.key.clone(),
                reason,
            }
        })?;

        if self.specs.contains_key(&spec.key) {
            return Err(RegistryError::DuplicateKey(spec.key.clone()));
        }
        for alias in &spec.aliases {
            if alias == &spec.key {
                return Err(RegistryError::DuplicateAlias {
                    alias: alias.clone(),
                    existing: spec.key.clone(),
                });
            }
            if let Some(existing) = self.alias_to_key.get(alias) {
                return Err(RegistryError::DuplicateAlias {
                    alias: alias.clone(),
                    existing: existing.clone(),
                });
            }
            if self.specs.contains_key(alias) {
                return Err(RegistryError::DuplicateAlias {
                    alias: alias.clone(),
                    existing: alias.clone(),
                });
            }
        }

        for alias in &spec.aliases {
            self.alias_to_key.insert(alias.clone(), spec.key.clone());
        }
        self.specs.insert(spec.key.clone(), spec);
        Ok(())
    }

    /// 按规范键或别名解析到规范键；未登记返回 `None`。
    pub fn resolve_key<'a>(&'a self, input: &'a str) -> Option<&'a str> {
        if self.specs.contains_key(input) {
            Some(input)
        } else {
            self.alias_to_key.get(input).map(|s| s.as_str())
        }
    }

    /// 取设置项 schema（接受规范键或别名）。
    pub fn get(&self, key: &str) -> Option<&SettingSpec> {
        self.resolve_key(key).and_then(|k| self.specs.get(k))
    }

    /// 是否已登记该键（含别名）。
    pub fn contains(&self, key: &str) -> bool {
        self.resolve_key(key).is_some()
    }

    /// 全部规范键，按字典序。
    pub fn keys(&self) -> Vec<&str> {
        self.specs.keys().map(|s| s.as_str()).collect()
    }

    /// 已登记项数量。
    pub fn len(&self) -> usize {
        self.specs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.specs.is_empty()
    }
}

/// 内置注册表：把上游设备级名单/开关与融合侧常用设置项登记为单源 schema。
///
/// 键名对齐上游字段语义；`managed_apps` / `disabled_features` 是黑名单/白名单口径，
/// 取值为字符串列表。
pub fn builtin_registry() -> Registry {
    let mut reg = Registry::new(1);
    let specs = [
        SettingSpec {
            key: "managed_apps".to_string(),
            kind: ValueKind::StringList,
            default: serde_json::json!([]),
            domain: "app".to_string(),
            overridable: true,
            aliases: vec!["managedApps".to_string()],
            schema_version: 1,
            is_secret: false,
            description: "启用的应用名单；空＝全部启用（上游 managed_apps）".to_string(),
        },
        SettingSpec {
            key: "disabled_features".to_string(),
            kind: ValueKind::StringList,
            default: serde_json::json!([]),
            domain: "feature".to_string(),
            overridable: true,
            aliases: vec!["disabledFeatures".to_string()],
            schema_version: 1,
            is_secret: false,
            description: "关掉的功能黑名单；空＝全部开启（上游 disabled_features）".to_string(),
        },
        SettingSpec {
            key: "usage_import_enabled".to_string(),
            kind: ValueKind::Bool,
            default: serde_json::json!(true),
            domain: "feature".to_string(),
            overridable: true,
            aliases: vec![],
            schema_version: 1,
            is_secret: false,
            description: "会话日志用量导入开关（对应 Usage 功能）".to_string(),
        },
        SettingSpec {
            key: "proxy_listen_port".to_string(),
            kind: ValueKind::Int {
                min: Some(0),
                max: Some(65535),
            },
            default: serde_json::json!(0),
            domain: "proxy".to_string(),
            overridable: true,
            aliases: vec![],
            schema_version: 1,
            is_secret: false,
            description: "本地代理端口；0＝默认端口".to_string(),
        },
        SettingSpec {
            key: "feature_access_token".to_string(),
            kind: ValueKind::StringList,
            default: serde_json::json!([]),
            domain: "privacy".to_string(),
            overridable: false,
            aliases: vec![],
            schema_version: 1,
            is_secret: true,
            description: "敏感凭据示例项：导出快照掩码".to_string(),
        },
    ];
    for spec in specs {
        // 内置表在编译期即为合法；登记失败属于内部缺陷，panic 留给测试暴露。
        reg.register(spec).expect("builtin spec 合法");
    }
    reg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_and_get_round_trip() {
        let mut reg = Registry::new(1);
        let spec = SettingSpec {
            key: "theme".into(),
            kind: ValueKind::StringEnum {
                choices: vec!["light".into(), "dark".into()],
            },
            default: serde_json::json!("light"),
            domain: "ui".into(),
            overridable: true,
            aliases: vec!["theme_mode".into()],
            schema_version: 1,
            is_secret: false,
            description: String::new(),
        };
        reg.register(spec).unwrap();
        assert!(reg.contains("theme"));
        assert_eq!(reg.resolve_key("theme_mode"), Some("theme"));
        assert!(reg.get("theme_mode").unwrap().is_secret == false);
    }

    #[test]
    fn duplicate_key_rejected() {
        let mut reg = Registry::new(1);
        let mk = || SettingSpec {
            key: "k".into(),
            kind: ValueKind::Bool,
            default: serde_json::json!(true),
            domain: "d".into(),
            overridable: true,
            aliases: vec![],
            schema_version: 1,
            is_secret: false,
            description: String::new(),
        };
        reg.register(mk()).unwrap();
        assert!(matches!(
            reg.register(mk()).unwrap_err(),
            RegistryError::DuplicateKey(_)
        ));
    }

    #[test]
    fn duplicate_alias_rejected() {
        let mut reg = Registry::new(1);
        let a = SettingSpec {
            key: "a".into(),
            kind: ValueKind::Bool,
            default: serde_json::json!(true),
            domain: "d".into(),
            overridable: true,
            aliases: vec!["shared".into()],
            schema_version: 1,
            is_secret: false,
            description: String::new(),
        };
        let b = SettingSpec {
            key: "b".into(),
            kind: ValueKind::Bool,
            default: serde_json::json!(false),
            domain: "d".into(),
            overridable: true,
            aliases: vec!["shared".into()],
            schema_version: 1,
            is_secret: false,
            description: String::new(),
        };
        reg.register(a).unwrap();
        assert!(matches!(
            reg.register(b).unwrap_err(),
            RegistryError::DuplicateAlias { .. }
        ));
    }

    #[test]
    fn invalid_default_rejected() {
        let mut reg = Registry::new(1);
        let spec = SettingSpec {
            key: "n".into(),
            kind: ValueKind::Int {
                min: Some(10),
                max: Some(20),
            },
            default: serde_json::json!(1),
            domain: "d".into(),
            overridable: true,
            aliases: vec![],
            schema_version: 1,
            is_secret: false,
            description: String::new(),
        };
        assert!(matches!(
            reg.register(spec).unwrap_err(),
            RegistryError::InvalidDefault { .. }
        ));
    }

    #[test]
    fn unknown_key_get_none() {
        let reg = Registry::new(1);
        assert!(reg.get("nope").is_none());
        assert!(!reg.contains("nope"));
    }

    #[test]
    fn validate_int_bounds_and_enum() {
        assert!(validate_value(
            &ValueKind::Int {
                min: Some(1),
                max: Some(5),
            },
            &serde_json::json!(3)
        )
        .is_ok());
        assert!(validate_value(
            &ValueKind::Int {
                min: Some(1),
                max: Some(5),
            },
            &serde_json::json!(9)
        )
        .is_err());
        assert!(validate_value(
            &ValueKind::StringEnum {
                choices: vec!["a".into()]
            },
            &serde_json::json!("b")
        )
        .is_err());
    }

    #[test]
    fn builtin_registry_compiles_and_marks_secret() {
        let reg = builtin_registry();
        assert!(reg.contains("managed_apps"));
        assert!(reg.contains("disabled_features"));
        let secret = reg.get("feature_access_token").unwrap();
        assert!(secret.is_secret);
        assert!(!reg.get("managed_apps").unwrap().is_secret);
    }
}
