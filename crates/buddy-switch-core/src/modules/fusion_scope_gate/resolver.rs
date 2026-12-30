//! 作用域优先级链求值：从具体到通用取第一条合法取值，环境变量覆写最高优先。
//!
//! # 上游口径
//!
//! - cc-switch `src-tauri/src/scope.rs:118-151`：功能先看自己的开关，再看依赖功能；
//!   应用名单 `None`＝全部启用。
//! - Magpie `internal/settings/settings.go`：`Compose` 对越界/非法值**忽略并回退默认**，
//!   不因为一条坏值把整份配置判死；秘密字段导出时掩码（`settings_mcp.go:83`）。
//!
//! 本模块的非法值口径：某一层存了非法值 → 记一条 warning，继续沿链向上层回退；
//! 全部非法或缺省时回退注册表默认值。

use std::collections::BTreeMap;

use serde_json::Value;

use super::model::{ScopeKey, ScopeLevel};
use super::registry::{Registry, SettingSpec, ValueKind, validate_value};

/// 求值上下文：各作用域已存的值 + 环境变量覆写。
#[derive(Debug, Clone, Default)]
pub struct ResolveContext {
    /// 作用域 → 规范键 → 已存值。
    pub stored: BTreeMap<ScopeKey, BTreeMap<String, Value>>,
    /// 环境变量覆写：规范键 → 值；优先级高于任何已存作用域。
    pub env_overrides: BTreeMap<String, Value>,
}

/// 取值来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginKind {
    /// 注册表默认值兜底。
    Default,
    /// 来自某个已存作用域。
    Stored,
    /// 环境变量覆写。
    EnvOverride,
}

/// 单个键的求值结果。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedValue {
    pub value: Value,
    pub source: Option<ScopeKey>,
    pub origin: OriginKind,
    pub applied_env_override: bool,
    pub warnings: Vec<String>,
}

/// 求值错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    /// 未在注册表登记的键。
    UnknownKey(String),
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::UnknownKey(k) => write!(f, "未登记的设置键 `{k}`"),
        }
    }
}

impl std::error::Error for ResolveError {}

/// 把宽松字符串取值按类型做一次可复现的归一；无法归一则返回 `None`。
fn coerce(kind: &ValueKind, value: &Value) -> Option<Value> {
    match kind {
        ValueKind::Bool => {
            if let Some(b) = value.as_bool() {
                return Some(Value::Bool(b));
            }
            let s = value.as_str()?.to_ascii_lowercase();
            match s.as_str() {
                "true" | "on" | "yes" | "1" => Some(Value::Bool(true)),
                "false" | "off" | "no" | "0" => Some(Value::Bool(false)),
                _ => None,
            }
        }
        ValueKind::Int { .. } => {
            if let Some(n) = value.as_i64() {
                return Some(Value::from(n));
            }
            let s = value.as_str()?;
            s.trim().parse::<i64>().ok().map(Value::from)
        }
        ValueKind::Float => {
            if let Some(n) = value.as_f64() {
                return Some(serde_json::json!(n));
            }
            let s = value.as_str()?;
            s.trim().parse::<f64>().ok().map(|n| serde_json::json!(n))
        }
        ValueKind::StringEnum { .. } => value.as_str().map(|s| Value::String(s.to_string())),
        ValueKind::StringList => {
            if value.is_array() {
                return Some(value.clone());
            }
            value
                .as_str()
                .map(|s| Value::Array(vec![Value::String(s.to_string())]))
        }
    }
}

/// 校验单个键：先归一，再过类型/范围。
pub fn normalize(kind: &ValueKind, value: &Value) -> Result<Value, String> {
    let coerced = coerce(kind, value).ok_or_else(|| "无法按类型归一".to_string())?;
    validate_value(kind, &coerced)?;
    Ok(coerced)
}

impl ResolveContext {
    pub fn new() -> Self {
        Self::default()
    }

    /// 在指定作用域写入一个已存值（测试/装配用）。
    pub fn put_stored(&mut self, scope: ScopeKey, key: &str, value: Value) {
        self.stored
            .entry(scope)
            .or_default()
            .insert(key.to_string(), value);
    }

    pub fn put_env(&mut self, key: &str, value: Value) {
        self.env_overrides.insert(key.to_string(), value);
    }
}

/// 求单个键。`query` 是当前询问作用域，沿其祖先链向上回退。
pub fn resolve(
    registry: &Registry,
    ctx: &ResolveContext,
    query: &ScopeKey,
    key: &str,
) -> Result<ResolvedValue, ResolveError> {
    let spec = registry
        .get(key)
        .ok_or_else(|| ResolveError::UnknownKey(key.to_string()))?;
    let canonical = registry.resolve_key(key).unwrap().to_string();
    let mut warnings = Vec::new();

    // 1) 环境覆写最高优先。
    if let Some(raw) = ctx.env_overrides.get(&canonical) {
        if let Ok(coerced) = normalize(&spec.kind, raw) {
            return Ok(ResolvedValue {
                value: coerced,
                source: None,
                origin: OriginKind::EnvOverride,
                applied_env_override: true,
                warnings,
            });
        }
        warnings.push(format!(
            "环境覆写 `{canonical}` 非法，已忽略并继续按作用域链求值"
        ));
    }

    // 2) 从具体到通用遍历祖先链。
    for ancestor in query.chain_from_specific() {
        let Some(scope_map) = ctx.stored.get(&ancestor) else {
            continue;
        };
        let Some(raw) = scope_map.get(&canonical) else {
            continue;
        };
        // 不可覆写的项：只接受设备级及以上的值，App/Resource 层跳过。
        if !spec.overridable && ancestor.level > ScopeLevel::Device {
            warnings.push(format!(
                "`{canonical}` 不允许在 {} 作用域覆写，已忽略",
                ancestor.level.as_str()
            ));
            continue;
        }
        match normalize(&spec.kind, raw) {
            Ok(coerced) => {
                return Ok(ResolvedValue {
                    value: coerced,
                    source: Some(ancestor),
                    origin: OriginKind::Stored,
                    applied_env_override: false,
                    warnings,
                });
            }
            Err(reason) => {
                warnings.push(format!(
                    "`{canonical}` 在 {} 作用域的值非法（{reason}），回退上一层",
                    ancestor.level.as_str()
                ));
            }
        }
    }

    // 3) 回退注册表默认值。
    Ok(ResolvedValue {
        value: spec.default.clone(),
        source: None,
        origin: OriginKind::Default,
        applied_env_override: false,
        warnings,
    })
}

/// 求注册表全部键，返回规范键 → 结果。
pub fn resolve_snapshot(
    registry: &Registry,
    ctx: &ResolveContext,
    query: &ScopeKey,
) -> BTreeMap<String, ResolvedValue> {
    let mut out = BTreeMap::new();
    for key in registry.keys() {
        if let Ok(resolved) = resolve(registry, ctx, query, key) {
            out.insert(key.to_string(), resolved);
        }
    }
    out
}

/// 生成脱敏快照：敏感项一律掩码，绝不回明文。
pub fn redacted_snapshot(
    registry: &Registry,
    snapshot: &BTreeMap<String, ResolvedValue>,
) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for (key, resolved) in snapshot {
        let masked = registry
            .get(key)
            .map(|s: &SettingSpec| s.is_secret)
            .unwrap_or(false);
        out.insert(
            key.clone(),
            if masked {
                Value::String("***".to_string())
            } else {
                resolved.value.clone()
            },
        );
    }
    out
}

/// 资源绑定是否在当前询问作用域生效（并集口径）。
///
/// - 命中任一绑定祖先（含相等）即生效；
/// - 命中任一排除祖先（含相等）即失效（排除优先于包含）。
pub fn binding_active(
    bindings: &[ScopeKey],
    exclusions: &[ScopeKey],
    active: &ScopeKey,
) -> bool {
    if exclusions.iter().any(|ex| ex.is_ancestor_of(active)) {
        return false;
    }
    bindings.iter().any(|b| b.is_ancestor_of(active))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fusion_scope_gate::registry::{
        builtin_registry, Registry, SettingSpec, ValueKind,
    };

    fn test_registry() -> Registry {
        let mut reg = Registry::new(1);
        let specs = [
            SettingSpec {
                key: "quiet".into(),
                kind: ValueKind::Bool,
                default: serde_json::json!(false),
                domain: "ui".into(),
                overridable: true,
                aliases: vec![],
                schema_version: 1,
                is_secret: false,
                description: String::new(),
            },
            SettingSpec {
                key: "retries".into(),
                kind: ValueKind::Int {
                    min: Some(0),
                    max: Some(5),
                },
                default: serde_json::json!(2),
                domain: "net".into(),
                overridable: true,
                aliases: vec![],
                schema_version: 1,
                is_secret: false,
                description: String::new(),
            },
            SettingSpec {
                key: "region".into(),
                kind: ValueKind::StringEnum {
                    choices: vec!["cn".into(), "global".into()],
                },
                default: serde_json::json!("global"),
                domain: "net".into(),
                overridable: true,
                aliases: vec![],
                schema_version: 1,
                is_secret: false,
                description: String::new(),
            },
            SettingSpec {
                key: "endpoint".into(),
                kind: ValueKind::StringList,
                default: serde_json::json!([]),
                domain: "net".into(),
                overridable: true,
                aliases: vec![],
                schema_version: 1,
                is_secret: true,
                description: String::new(),
            },
            SettingSpec {
                key: "locked_flag".into(),
                kind: ValueKind::Bool,
                default: serde_json::json!(true),
                domain: "privacy".into(),
                overridable: false,
                aliases: vec![],
                schema_version: 1,
                is_secret: false,
                description: String::new(),
            },
        ];
        for s in specs {
            reg.register(s).unwrap();
        }
        reg
    }

    #[test]
    fn default_when_nothing_set() {
        let reg = test_registry();
        let ctx = ResolveContext::new();
        let q = ScopeKey::resource("mcp:notes");
        let r = resolve(&reg, &ctx, &q, "retries").unwrap();
        assert_eq!(r.value, serde_json::json!(2));
        assert_eq!(r.origin, OriginKind::Default);
        assert!(r.source.is_none());
    }

    #[test]
    fn device_value_overrides_global_default() {
        let reg = test_registry();
        let mut ctx = ResolveContext::new();
        ctx.put_stored(ScopeKey::device(), "retries", serde_json::json!(4));
        let r = resolve(&reg, &ctx, &ScopeKey::device(), "retries").unwrap();
        assert_eq!(r.value, serde_json::json!(4));
        assert_eq!(r.source, Some(ScopeKey::device()));
    }

    #[test]
    fn app_value_overrides_device() {
        let reg = test_registry();
        let mut ctx = ResolveContext::new();
        ctx.put_stored(ScopeKey::device(), "retries", serde_json::json!(4));
        ctx.put_stored(ScopeKey::app("codex"), "retries", serde_json::json!(1));
        let r = resolve(&reg, &ctx, &ScopeKey::app("codex"), "retries").unwrap();
        assert_eq!(r.value, serde_json::json!(1));
        assert_eq!(r.source, Some(ScopeKey::app("codex")));
    }

    #[test]
    fn resource_is_most_specific() {
        let reg = test_registry();
        let mut ctx = ResolveContext::new();
        ctx.put_stored(ScopeKey::app("codex"), "retries", serde_json::json!(1));
        ctx.put_stored(
            ScopeKey::resource("mcp:notes"),
            "retries",
            serde_json::json!(5),
        );
        let r = resolve(&reg, &ctx, &ScopeKey::resource("mcp:notes"), "retries").unwrap();
        assert_eq!(r.value, serde_json::json!(5));
    }

    #[test]
    fn env_override_beats_stored() {
        let reg = test_registry();
        let mut ctx = ResolveContext::new();
        ctx.put_stored(ScopeKey::device(), "retries", serde_json::json!(3));
        ctx.put_env("retries", serde_json::json!(0));
        let r = resolve(&reg, &ctx, &ScopeKey::device(), "retries").unwrap();
        assert_eq!(r.value, serde_json::json!(0));
        assert_eq!(r.origin, OriginKind::EnvOverride);
        assert!(r.applied_env_override);
    }

    #[test]
    fn bool_string_coercion_on_off() {
        let reg = test_registry();
        let mut ctx = ResolveContext::new();
        ctx.put_stored(ScopeKey::device(), "quiet", serde_json::json!("on"));
        let r = resolve(&reg, &ctx, &ScopeKey::device(), "quiet").unwrap();
        assert_eq!(r.value, serde_json::json!(true));
        ctx.put_stored(ScopeKey::device(), "quiet", serde_json::json!("off"));
        let r = resolve(&reg, &ctx, &ScopeKey::device(), "quiet").unwrap();
        assert_eq!(r.value, serde_json::json!(false));
    }

    #[test]
    fn illegal_value_falls_back_up_chain_with_warning() {
        let reg = test_registry();
        let mut ctx = ResolveContext::new();
        ctx.put_stored(ScopeKey::device(), "retries", serde_json::json!(3));
        ctx.put_stored(
            ScopeKey::app("codex"),
            "retries",
            serde_json::json!(99),
        );
        let r = resolve(&reg, &ctx, &ScopeKey::app("codex"), "retries").unwrap();
        assert_eq!(r.value, serde_json::json!(3));
        assert_eq!(r.source, Some(ScopeKey::device()));
        assert!(!r.warnings.is_empty());
    }

    #[test]
    fn illegal_enum_falls_back_to_default() {
        let reg = test_registry();
        let mut ctx = ResolveContext::new();
        ctx.put_stored(ScopeKey::device(), "region", serde_json::json!("moon"));
        let r = resolve(&reg, &ctx, &ScopeKey::device(), "region").unwrap();
        assert_eq!(r.value, serde_json::json!("global"));
        assert!(r.warnings.iter().any(|w| w.contains("非法")));
    }

    #[test]
    fn redacted_snapshot_masks_secret() {
        let reg = test_registry();
        let mut ctx = ResolveContext::new();
        ctx.put_stored(
            ScopeKey::device(),
            "endpoint",
            serde_json::json!(["https://token-secret.example"]),
        );
        let snap = resolve_snapshot(&reg, &ctx, &ScopeKey::device());
        let red = redacted_snapshot(&reg, &snap);
        assert_eq!(red.get("endpoint").unwrap(), &serde_json::json!("***"));
        assert!(red
            .get("endpoint")
            .unwrap()
            .as_str()
            .unwrap()
            .contains("***"));
    }

    #[test]
    fn unknown_key_errors() {
        let reg = test_registry();
        let ctx = ResolveContext::new();
        assert!(matches!(
            resolve(&reg, &ctx, &ScopeKey::device(), "nope").unwrap_err(),
            ResolveError::UnknownKey(_)
        ));
    }

    #[test]
    fn non_overridable_skips_app_scope() {
        let reg = test_registry();
        let mut ctx = ResolveContext::new();
        ctx.put_stored(ScopeKey::app("codex"), "locked_flag", serde_json::json!(false));
        let r = resolve(&reg, &ctx, &ScopeKey::app("codex"), "locked_flag").unwrap();
        assert_eq!(r.value, serde_json::json!(true));
        assert!(r.warnings.iter().any(|w| w.contains("不允许")));
    }

    #[test]
    fn binding_active_by_ancestor_and_exclusion() {
        let bindings = vec![ScopeKey::app("codex")];
        let exclusions = vec![ScopeKey::resource("mcp:notes")];
        let active = ScopeKey::resource("mcp:other");
        assert!(binding_active(&bindings, &exclusions, &active));
        let excluded = ScopeKey::resource("mcp:notes");
        assert!(!binding_active(&bindings, &exclusions, &excluded));
    }

    #[test]
    fn empty_binding_is_inactive() {
        let active = ScopeKey::app("codex");
        assert!(!binding_active(&[], &[], &active));
    }

    #[test]
    fn invalid_env_override_falls_back_to_stored() {
        let reg = test_registry();
        let mut ctx = ResolveContext::new();
        ctx.put_stored(ScopeKey::device(), "retries", serde_json::json!(3));
        ctx.put_env("retries", serde_json::json!(99));
        let r = resolve(&reg, &ctx, &ScopeKey::device(), "retries").unwrap();
        assert_eq!(r.value, serde_json::json!(3));
        assert_eq!(r.origin, OriginKind::Stored);
        assert!(r.warnings.iter().any(|w| w.contains("环境覆写")));
    }

    #[test]
    fn alias_key_resolves_to_canonical() {
        let mut reg = Registry::new(1);
        reg.register(SettingSpec {
            key: "quiet".into(),
            kind: ValueKind::Bool,
            default: serde_json::json!(false),
            domain: "ui".into(),
            overridable: true,
            aliases: vec!["quiet_alt".into()],
            schema_version: 1,
            is_secret: false,
            description: String::new(),
        })
        .unwrap();
        let mut ctx = ResolveContext::new();
        ctx.put_stored(ScopeKey::device(), "quiet", serde_json::json!(true));
        let r = resolve(&reg, &ctx, &ScopeKey::device(), "quiet_alt").unwrap();
        assert_eq!(r.value, serde_json::json!(true));
        assert_eq!(r.source, Some(ScopeKey::device()));
    }

    #[test]
    fn builtin_registry_resolves_known_keys() {
        let reg = builtin_registry();
        let ctx = ResolveContext::new();
        let q = ScopeKey::device();
        let snap = resolve_snapshot(&reg, &ctx, &q);
        assert!(snap.contains_key("managed_apps"));
        assert!(snap.contains_key("disabled_features"));
    }
}
