//! 路由策略注册表（core 共享，gateway 选号 / Provider 保存校验 / 管理面 API 同源）。
//!
//! ## 两类策略
//!
//! - **内置基础策略**：13 个规范名（`SUPPORTED_BASE_STRATEGIES`）+ 各自别名（`order` /
//!   `rotate` / `round-robin` / `rr` …，见 [`alias_map`]）。内置名由 gateway
//!   `RoutingStrategy::parse` 直接解析。
//! - **自定义策略**：`[a-z0-9][a-z0-9-]{0,31}` 格式的名字，经注册表映射到一个内置
//!   基础策略。映射来自统一网关配置 `custom_routings`，加载 / 保存后由
//!   [`sync_custom_strategies`] 批量同步。
//!
//! ## 错误码
//!
//! 错误字符串沿用 core `[code] 文案` 前缀约定（与 providers 模块一致）：
//! - `routing_strategy_invalid`：名字格式非法 / 占用内置或保留名 / 基础策略非法；
//! - `routing_strategy_unregistered`：格式合法但尚未在注册表 / 配置中注册；
//! - `routing_strategy_not_found`：删除一个不存在 / 内置 / 保留名；
//! - `routing_strategy_in_use`：策略仍被 `upstream_routing` 引用，拒绝删除。

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

/// 内置基础策略规范名（13 个，与 gateway `RoutingStrategy::as_str` 对齐）。
pub const SUPPORTED_BASE_STRATEGIES: &[&str] = &[
    "order",
    "rotate",
    "usage",
    "pace",
    "weight",
    "fast",
    "cheap",
    "drain",
    "pace-drain",
    "free",
    "expiring",
    "free-cheap",
    "fit",
];

/// 保留名（空 / 默认 / 自动语义 / 注册表占位），不可用作自定义策略名。
pub const RESERVED_NAMES: &[&str] = &[
    "smart", "default", "none", "custom", "auto", "off", "disable",
];

/// 构造别名 → 规范基础策略名映射（进程内静态表，不随配置变更）。
fn alias_map() -> &'static HashMap<&'static str, &'static str> {
    static ALIASES: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    ALIASES.get_or_init(|| {
        let mut map = HashMap::new();
        map.insert("round-robin", "rotate");
        map.insert("rr", "rotate");
        map.insert("least-used", "usage");
        map.insert("lru", "usage");
        map.insert("weighted", "weight");
        map.insert("fastest", "fast");
        map.insert("latency", "fast");
        map.insert("cheapest", "cheap");
        map.insert("pacedrain", "pace-drain");
        map.insert("free-first", "free");
        map.insert("free-expiring", "expiring");
        map.insert("freecheap", "free-cheap");
        map.insert("small-first", "fit");
        map
    })
}

/// 构造 `[code] 文案` 前缀错误串（与 providers 模块同口径）。
pub fn coded_error(code: &str, message: impl Into<String>) -> String {
    format!("[{code}] {}", message.into())
}

/// 该值是否为内置策略规范名或别名（保留名不算）。
pub fn is_builtin(value: &str) -> bool {
    let value = value.trim().to_ascii_lowercase();
    SUPPORTED_BASE_STRATEGIES.contains(&value.as_str()) || alias_map().contains_key(value.as_str())
}

/// 该值是否为保留名（默认 / 空 / 自动语义）。
pub fn is_reserved(value: &str) -> bool {
    let value = value.trim().to_ascii_lowercase();
    RESERVED_NAMES.contains(&value.as_str())
}

/// 解析内置别名到规范基础策略名；内置规范名原样返回；非内置返回 `None`。
pub fn canonical_base(value: &str) -> Option<&'static str> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(base) = alias_map().get(value.as_str()) {
        return Some(base);
    }
    SUPPORTED_BASE_STRATEGIES
        .iter()
        .copied()
        .find(|canonical| *canonical == value)
}

/// 校验自定义策略名：`[a-z0-9][a-z0-9-]{0,31}`，且不得占用内置 / 保留名。
pub fn validate_custom_name(name: &str) -> Result<(), String> {
    let len = name.len();
    if len == 0 || len > 32 {
        return Err(coded_error(
            "routing_strategy_invalid",
            "策略名长度需为 1..=32",
        ));
    }
    let mut chars = name.chars();
    let first = chars.next().ok_or_else(|| {
        coded_error("routing_strategy_invalid", "策略名不能为空")
    })?;
    if !first.is_ascii_digit() && !first.is_ascii_lowercase() {
        return Err(coded_error(
            "routing_strategy_invalid",
            "策略名需以小写字母或数字开头",
        ));
    }
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err(coded_error(
            "routing_strategy_invalid",
            "策略名仅允许小写字母、数字、连字符",
        ));
    }
    if is_builtin(name) || is_reserved(name) {
        return Err(coded_error(
            "routing_strategy_invalid",
            format!("策略名 `{name}` 为内置 / 保留名，不可用作自定义策略"),
        ));
    }
    Ok(())
}

/// 校验基础策略（接受规范名或别名），返回规范基础策略名。
pub fn validate_base_strategy(base: &str) -> Result<&'static str, String> {
    canonical_base(base.trim()).ok_or_else(|| {
        coded_error(
            "routing_strategy_invalid",
            format!(
                "基础策略 `{base}` 不是内置策略（可选：{}）",
                SUPPORTED_BASE_STRATEGIES.join(" / ")
            ),
        )
    })
}

/// 自定义策略注册表：自定义策略名 → 内置规范基础策略名。
///
/// 进程内单例；配置加载 / 保存后经 [`sync_custom_strategies`] 批量同步。测试用
/// [`clear_custom_registry`] 隔离。
static REGISTRY: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

fn registry() -> &'static Mutex<HashMap<String, String>> {
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 注册 / 覆盖一个自定义策略：`name` 映射到内置基础策略 `base`（别名归一为规范名）。
pub fn register_custom_strategy(name: &str, base: &str) -> Result<(), String> {
    validate_custom_name(name)?;
    let canonical = validate_base_strategy(base)?;
    if let Ok(mut guard) = registry().lock() {
        guard.insert(name.to_string(), canonical.to_string());
    }
    Ok(())
}

/// 批量同步配置文件中的自定义策略映射（加载 / 保存后调用）。
///
/// 非法名或基础策略非内置的条目直接忽略，不污染注册表。
pub fn sync_custom_strategies(map: &BTreeMap<String, String>) {
    if let Ok(mut guard) = registry().lock() {
        guard.clear();
        for (name, base) in map {
            if validate_custom_name(name).is_ok() {
                if let Ok(canonical) = validate_base_strategy(base) {
                    guard.insert(name.clone(), canonical.to_string());
                }
            }
        }
    }
}

/// 移除一条自定义策略；存在并移除返回 `true`。
///
/// 不做引用检查（引用检查属于配置层，见 gateway `UnifiedGatewayConfig::remove_custom_routing`）。
pub fn remove_custom_strategy(name: &str) -> bool {
    registry()
        .lock()
        .ok()
        .map(|mut guard| guard.remove(name).is_some())
        .unwrap_or(false)
}

/// 解析自定义策略名到内置规范基础策略名；未注册返回 `None`。
pub fn resolve_custom_base(name: &str) -> Option<String> {
    registry()
        .lock()
        .ok()
        .and_then(|guard| guard.get(name).cloned())
}

/// 列出已注册自定义策略（`(name, base)`，按名字排序）。
pub fn list_custom_strategies() -> Vec<(String, String)> {
    let mut listed: Vec<(String, String)> = registry()
        .lock()
        .map(|guard| guard.iter().map(|(n, b)| (n.clone(), b.clone())).collect())
        .unwrap_or_default();
    listed.sort();
    listed
}

/// 清空自定义策略注册表（测试隔离 / 配置变更）。
pub fn clear_custom_registry() {
    if let Ok(mut guard) = registry().lock() {
        guard.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_aliases_resolve_to_canonical() {
        assert_eq!(canonical_base("round-robin"), Some("rotate"));
        assert_eq!(canonical_base("rr"), Some("rotate"));
        assert_eq!(canonical_base("least-used"), Some("usage"));
        assert_eq!(canonical_base("fastest"), Some("fast"));
        assert_eq!(canonical_base("freecheap"), Some("free-cheap"));
        assert_eq!(canonical_base("order"), Some("order"));
        assert!(canonical_base("nope").is_none());
        assert!(is_builtin("lru"));
        assert!(is_builtin("fit"));
        assert!(is_reserved("smart"));
    }

    #[test]
    fn custom_name_validation_rejects_invalid_and_reserved() {
        clear_custom_registry();
        assert!(validate_custom_name("fast-pool-a").is_ok());
        assert!(validate_custom_name("-leading").is_err());
        assert!(validate_custom_name("UPPER").is_err());
        assert!(validate_custom_name("").is_err());
        assert!(validate_custom_name("smart").is_err());
        assert!(validate_custom_name("order").is_err());
        assert!(validate_custom_name("a".repeat(33).as_str()).is_err());
    }

    #[test]
    fn register_sync_resolve_and_remove() {
        clear_custom_registry();
        register_custom_strategy("pool-a", "weight").expect("注册自定义策略");
        assert_eq!(resolve_custom_base("pool-a").as_deref(), Some("weight"));
        assert_eq!(list_custom_strategies(), vec![("pool-a".to_string(), "weight".to_string())]);

        // 别名基础策略归一为规范名。
        register_custom_strategy("pool-b", "fastest").expect("别名基础策略可注册");
        assert_eq!(resolve_custom_base("pool-b").as_deref(), Some("fast"));

        // 非法基础策略拒绝注册。
        assert!(register_custom_strategy("pool-c", "not-builtin").is_err());

        let map: BTreeMap<String, String> = BTreeMap::from([
            ("sync-a".to_string(), "cheap".to_string()),
            ("bad name".to_string(), "fast".to_string()),
        ]);
        sync_custom_strategies(&map);
        assert_eq!(
            list_custom_strategies(),
            vec![("sync-a".to_string(), "cheap".to_string())]
        );

        assert!(remove_custom_strategy("sync-a"));
        assert!(resolve_custom_base("sync-a").is_none());
        assert!(!remove_custom_strategy("missing"));
        clear_custom_registry();
    }
}
