//! 上游环境变量兼容与优先级解析（COMP-05）。
//!
//! 优先级铁律（附录 G）：`BUDDY_SWITCH_*` 规范主变量 > 上游兼容变量（`MAGPIE_*` /
//! cc-switch 旧名）> 配置默认值。隐私硬开关（`DO_NOT_TRACK`、`MAGPIE_NO_STATS`、
//! `BUDDY_SWITCH_NO_STATS`）优先级高于 settings，置位即强制关闭一切外部统计。
//!
//! 解析全部为纯函数：不直接读全局 `env`，通过注入的 `lookup` 闭包取值，
//! 便于确定性测试。

use super::env_table_generated::{CC_RUNTIME_ENV_ALIASES, CC_TEST_ONLY_ENV_NAMES, MAGPIE_ENV_REGISTRY};

/// 上游变量到本仓规范变量的兼容映射类别（附录 G G.1/G.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvMapping {
    /// 映射到本仓规范变量 `BUDDY_SWITCH_<后缀>`，读取时兼容上游名。
    BuddySwitchAlias,
    /// 遥测硬禁开关：置位即强制关闭统计，优先级高于 settings。
    HardDisableStats,
    /// 仅上游 GUI 内部使用，本仓不建立规范别名（保留备查）。
    GuiInternalOnly,
}

/// 解析取值的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvSource {
    /// `BUDDY_SWITCH_*` 原生规范变量。
    Native,
    /// 上游兼容别名变量。
    UpstreamAlias,
    /// 配置默认值。
    Default,
}

/// 一次解析的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvResolution {
    pub value: String,
    pub source: EnvSource,
    /// 实际命中的环境变量名（默认值来源为空字符串）。
    pub source_key: String,
}

/// 上游 truthy 判定（对齐 magpie `internal/stats/stats.go` `Off()`）：
/// 原始值非空、且不等于 `0`、不等于 `false`（精确大小写、不做 trim，与上游一致）即视为置位。
fn is_truthy(raw: &str) -> bool {
    !raw.is_empty() && raw != "0" && raw != "false"
}

/// 判断取值是否为“已设置”：空串或纯空白视为未设置（上游空串语义）。
fn is_set(raw: Option<&str>) -> Option<&str> {
    match raw {
        Some(v) if !v.trim().is_empty() => Some(v),
        _ => None,
    }
}

/// 按优先级解析配置项。
///
/// 1. `canonical_buddy_key`（`BUDDY_SWITCH_*` 原生键）；
/// 2. `upstream_alias`（上游旧名，仅当原生键未设置）；
/// 3. `default`（兜底默认值）。
pub fn resolve_setting(
    canonical_buddy_key: &str,
    upstream_alias: Option<&str>,
    lookup: &dyn Fn(&str) -> Option<String>,
    default: Option<&str>,
) -> EnvResolution {
    if let Some(native) = is_set(lookup(canonical_buddy_key).as_deref()) {
        return EnvResolution {
            value: native.to_string(),
            source: EnvSource::Native,
            source_key: canonical_buddy_key.to_string(),
        };
    }
    if let Some(alias) = upstream_alias {
        if let Some(upstream) = is_set(lookup(alias).as_deref()) {
            return EnvResolution {
                value: upstream.to_string(),
                source: EnvSource::UpstreamAlias,
                source_key: alias.to_string(),
            };
        }
    }
    EnvResolution {
        value: default.unwrap_or_default().to_string(),
        source: EnvSource::Default,
        source_key: String::new(),
    }
}

/// 隐私硬开关清单：任一 truthy 即强制关闭外部统计。
const HARD_DISABLE_KEYS: &[&str] = &["DO_NOT_TRACK", "MAGPIE_NO_STATS", "BUDDY_SWITCH_NO_STATS"];

/// 是否被环境变量强制禁用遥测/统计。
pub fn telemetry_hard_disabled(lookup: &dyn Fn(&str) -> Option<String>) -> bool {
    HARD_DISABLE_KEYS
        .iter()
        .any(|k| lookup(k).map(|v| is_truthy(&v)).unwrap_or(false))
}

/// 综合 settings 开关与环境硬开关，返回是否允许上报统计。
///
/// - settings 关闭 → 恒为 `false`；
/// - settings 开启但任一硬开关 truthy → `false`（fail-closed）；
/// - 否则跟随 settings。
pub fn effective_stats_enabled(settings_enabled: bool, lookup: &dyn Fn(&str) -> Option<String>) -> bool {
    if !settings_enabled {
        return false;
    }
    !telemetry_hard_disabled(lookup)
}

/// OTEL 透传白名单前缀（附录 G G.2 + OpenTelemetry 标准变量族）。
const OTEL_PREFIXES: &[&str] = &[
    "OTEL_EXPORTER_OTLP_",
    "OTEL_METRICS_",
    "OTEL_LOGS_",
    "OTEL_TRACES_",
];
/// OTEL 白名单中的整名变量。
const OTEL_EXACT: &[&str] = &["OTEL_SERVICE_NAME", "OTEL_RESOURCE_ATTRIBUTES"];

/// 判断是否为应透传给子进程/导出器的 OTEL 环境变量。
pub fn is_otel_whitelisted(key: &str) -> bool {
    OTEL_EXACT.contains(&key) || OTEL_PREFIXES.iter().any(|p| key.starts_with(p))
}

/// 过滤出 OTEL 透传白名单内的环境变量对。
pub fn filter_otel_env(pairs: &[(String, String)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .filter(|(k, _)| is_otel_whitelisted(k))
        .cloned()
        .collect()
}

/// 含密钥的 OTEL 键名（头信息/令牌/密钥/授权），明文日志中必须脱敏。
fn is_secret_otel_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower.ends_with("_headers")
        || lower.contains("token")
        || lower.ends_with("_key")
        || lower.contains("authorization")
        || lower.contains("secret")
}

/// 为明文日志准备 OTEL 环境变量：保留白名单键，但对密钥类值脱敏。
pub fn redact_otel_for_log(pairs: &[(String, String)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .filter(|(k, _)| is_otel_whitelisted(k))
        .map(|(k, v)| {
            if is_secret_otel_key(k) {
                (k.clone(), "<redacted>".to_string())
            } else {
                (k.clone(), v.clone())
            }
        })
        .collect()
}

/// 查表：上游 `MAGPIE_*` 名称是否已登记。
pub fn magpie_registry_contains(name: &str) -> bool {
    MAGPIE_ENV_REGISTRY.iter().any(|s| s.name == name)
}

/// 查表：CC 测试专用名称是否在隔离名单内。
pub fn cc_test_only_contains(name: &str) -> bool {
    CC_TEST_ONLY_ENV_NAMES.contains(&name)
}

/// 运行期 CC 别名与测试专用名单交集必须为空（核心安全不变量）。
pub fn cc_runtime_test_only_disjoint() -> bool {
    CC_RUNTIME_ENV_ALIASES
        .iter()
        .all(|a| !CC_TEST_ONLY_ENV_NAMES.contains(&a.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn lookup_from(map: &BTreeMap<String, String>) -> impl Fn(&str) -> Option<String> + '_ {
        |k: &str| map.get(k).cloned()
    }

    #[test]
    fn native_beats_alias_and_default() {
        let mut map = BTreeMap::new();
        map.insert("BUDDY_SWITCH_ADDR".to_string(), "127.0.0.1:9".to_string());
        map.insert("MAGPIE_ADDR".to_string(), "10.0.0.1:1".to_string());
        let r = resolve_setting(
            "BUDDY_SWITCH_ADDR",
            Some("MAGPIE_ADDR"),
            &lookup_from(&map),
            Some("127.0.0.1:80"),
        );
        assert_eq!(r.source, EnvSource::Native);
        assert_eq!(r.value, "127.0.0.1:9");
    }

    #[test]
    fn alias_wins_over_default_when_native_absent() {
        let mut map = BTreeMap::new();
        map.insert("MAGPIE_ADDR".to_string(), "10.0.0.1:1".to_string());
        let r = resolve_setting(
            "BUDDY_SWITCH_ADDR",
            Some("MAGPIE_ADDR"),
            &lookup_from(&map),
            Some("default"),
        );
        assert_eq!(r.source, EnvSource::UpstreamAlias);
        assert_eq!(r.value, "10.0.0.1:1");
    }

    #[test]
    fn default_when_nothing_set() {
        let map = BTreeMap::new();
        let r = resolve_setting(
            "BUDDY_SWITCH_ADDR",
            Some("MAGPIE_ADDR"),
            &lookup_from(&map),
            Some("default"),
        );
        assert_eq!(r.source, EnvSource::Default);
        assert_eq!(r.value, "default");
    }

    #[test]
    fn empty_and_whitespace_treated_unset() {
        let mut map = BTreeMap::new();
        map.insert("BUDDY_SWITCH_ADDR".to_string(), "   ".to_string());
        map.insert("MAGPIE_ADDR".to_string(), "".to_string());
        let r = resolve_setting(
            "BUDDY_SWITCH_ADDR",
            Some("MAGPIE_ADDR"),
            &lookup_from(&map),
            Some("default"),
        );
        assert_eq!(r.source, EnvSource::Default);
    }

    #[test]
    fn hard_disabled_truthy_matrix() {
        let cases = [
            ("1", true),
            ("true", true),
            ("yes", true),
            ("on", true),
            ("0", false),
            ("false", false),
            ("", false),
            ("  ", true),
            ("FALSE", true),
        ];
        for (raw, want) in cases {
            let mut map = BTreeMap::new();
            map.insert("DO_NOT_TRACK".to_string(), raw.to_string());
            assert_eq!(
                telemetry_hard_disabled(&lookup_from(&map)),
                want,
                "DO_NOT_TRACK={raw:?}"
            );
        }
    }

    #[test]
    fn settings_on_forced_off_by_env_hard_switch() {
        let mut map = BTreeMap::new();
        map.insert("MAGPIE_NO_STATS".to_string(), "1".to_string());
        assert!(!effective_stats_enabled(true, &lookup_from(&map)));
        // settings 关闭恒为 false。
        assert!(!effective_stats_enabled(false, &lookup_from(&map)));
    }

    #[test]
    fn settings_on_stays_on_without_hard_switch() {
        let map = BTreeMap::new();
        assert!(effective_stats_enabled(true, &lookup_from(&map)));
    }

    #[test]
    fn otel_whitelist_and_filter() {
        let pairs: Vec<(String, String)> = vec![
            ("OTEL_SERVICE_NAME".into(), "svc".into()),
            ("OTEL_RESOURCE_ATTRIBUTES".into(), "k=v".into()),
            ("OTEL_EXPORTER_OTLP_ENDPOINT".into(), "http://x".into()),
            ("OTEL_EXPORTER_OTLP_HEADERS".into(), "Authorization=Bearer x".into()),
            ("MAGPIE_OTHER".into(), "skip".into()),
            ("PATH".into(), "/bin".into()),
        ];
        let filtered = filter_otel_env(&pairs);
        let keys: Vec<_> = filtered.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"OTEL_SERVICE_NAME"));
        assert!(keys.contains(&"OTEL_EXPORTER_OTLP_HEADERS"));
        assert!(!keys.contains(&"MAGPIE_OTHER"));
        assert!(!keys.contains(&"PATH"));

        let redacted = redact_otel_for_log(&pairs);
        let headers = redacted
            .iter()
            .find(|(k, _)| k == "OTEL_EXPORTER_OTLP_HEADERS")
            .unwrap();
        assert_eq!(headers.1, "<redacted>");
        // 非密钥值保留。
        let endpoint = redacted
            .iter()
            .find(|(k, _)| k == "OTEL_EXPORTER_OTLP_ENDPOINT")
            .unwrap();
        assert_eq!(endpoint.1, "http://x");
    }

    #[test]
    fn registry_covers_all_fact_names_and_disjoint() {
        assert_eq!(MAGPIE_ENV_REGISTRY.len(), 99);
        assert_eq!(CC_TEST_ONLY_ENV_NAMES.len(), 26);
        assert!(cc_runtime_test_only_disjoint());
        // 抽几个关键名称在册。
        assert!(magpie_registry_contains("MAGPIE_ADDR"));
        assert!(magpie_registry_contains("MAGPIE_ZED_PROCESS_NAMES"));
        assert!(cc_test_only_contains("S3_TEST_AK"));
    }
}
