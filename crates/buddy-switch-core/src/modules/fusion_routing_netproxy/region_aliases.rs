//! MG-04-01 · `regionAliases` / `movedEndpoints` 地址别名与端点迁移。
//!
//! 上游固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`，`internal/provider/presets.go`：
//! - `RegionID(preset, id)`：`presets.go:1185-1190`，别名表按 `strings.ToLower(id)` 归一查找，
//!   未命中原样返回 `id`。
//! - `regionAliases`：`presets.go:1178-1180`，`"tencent-cloud": {"enterprise": "plan"}`。
//! - `movedEndpoints`：`presets.go:1171-1174`，旧 base URL → 新 host 的 chat/responses/anthropic
//!   三端点；迁移值取 `cmp.Or(chat, responses, anthropic)`（presets.go:1208）。
//! - 上游只迁移**预设官方地址**（`p.Preset` 非空且为内置预设），用户自定义 / 中转地址不动；
//!   该护栏属于调用层，本模块提供纯 URL 归一函数，调用方按预设身份决定是否套用。
//!
//! 两张表由 `target/agent-coord/verify-h3/extract_golden.py` 从上游固定源码提取为
//! [`GOLDEN_JSON`]，Rust 侧 `include_str!` 嵌入；测试逐条对拍 golden 全量记录。

use std::collections::BTreeMap;
use std::sync::OnceLock;

/// 上游 golden 表原文（`region_aliases_golden.json`，由提取脚本生成，禁止手改）。
pub const GOLDEN_JSON: &str = include_str!("region_aliases_golden.json");

/// 单条 `movedEndpoints` golden 记录。
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct MovedEndpointGolden {
    pub original: String,
    pub chat: String,
    pub responses: String,
    pub anthropic: String,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct GoldenFile {
    #[serde(rename = "regionAliases")]
    region_aliases: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(rename = "movedEndpoints")]
    moved_endpoints: Vec<MovedEndpointGolden>,
}

fn golden() -> &'static GoldenFile {
    static G: OnceLock<GoldenFile> = OnceLock::new();
    G.get_or_init(|| {
        serde_json::from_str(GOLDEN_JSON).expect("golden JSON 必须可解析")
    })
}

/// 别名表全量记录（`preset` → `原始 region id` → `归一 region id`）。
pub fn region_aliases_golden() -> &'static BTreeMap<String, BTreeMap<String, String>> {
    &golden().region_aliases
}

/// 端点迁移表全量记录。
pub fn moved_endpoints_golden() -> &'static [MovedEndpointGolden] {
    &golden().moved_endpoints
}

/// 别名条目总数（提取脚本同口径）。
pub fn region_alias_count() -> usize {
    golden()
        .region_aliases
        .values()
        .map(|m| m.len())
        .sum()
}

/// 端点迁移条目总数（提取脚本同口径）。
pub fn moved_endpoint_count() -> usize {
    golden().moved_endpoints.len()
}

/// 归一 region 别名（上游 `RegionID`，presets.go:1185-1190）：
/// 别名按大小写不敏感查找；未命中返回原始 `alias`。
pub fn normalize_region_alias(preset: &str, alias: &str) -> String {
    let aliases = match golden().region_aliases.get(preset) {
        Some(a) => a,
        None => return alias.to_string(),
    };
    let lower = alias.to_ascii_lowercase();
    match aliases.get(&lower) {
        Some(target) => target.clone(),
        None => alias.to_string(),
    }
}

/// 端点迁移结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointMigration {
    /// 原始 URL（未改动）。
    pub original: String,
    /// 归一后的 URL（未迁移时与 `original` 相同）。
    pub resolved: String,
    /// 是否命中迁移表。
    pub moved: bool,
    /// 命中的迁移表键（原始 URL，大小写未归一）。
    pub matched_key: Option<String>,
}

/// 旧端点 URL 迁移（上游 `moveEndpoints` 的 URL 层，presets.go:1198-1210）：
/// 键按大小写不敏感匹配；命中时迁移值取 chat → responses → anthropic 首个非空；
/// 未命中原样返回。
pub fn migrate_moved_endpoint(url: &str) -> EndpointMigration {
    let lower = url.trim().to_ascii_lowercase();
    for rec in &golden().moved_endpoints {
        if rec.original.to_ascii_lowercase() == lower {
            let resolved = if !rec.chat.is_empty() {
                rec.chat.clone()
            } else if !rec.responses.is_empty() {
                rec.responses.clone()
            } else if !rec.anthropic.is_empty() {
                rec.anthropic.clone()
            } else {
                url.trim().to_string()
            };
            return EndpointMigration {
                original: url.trim().to_string(),
                resolved,
                moved: true,
                matched_key: Some(rec.original.clone()),
            };
        }
    }
    EndpointMigration {
        original: url.trim().to_string(),
        resolved: url.trim().to_string(),
        moved: false,
        matched_key: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_counts_match_extraction() {
        assert_eq!(region_alias_count(), 1);
        assert_eq!(moved_endpoint_count(), 2);
    }

    #[test]
    fn region_alias_full_golden_roundtrip() {
        // 全量逐条对拍：golden 中每条别名都能被归一到目标值。
        for (preset, aliases) in region_aliases_golden() {
            for (alias, target) in aliases {
                assert_eq!(normalize_region_alias(preset, alias), *target);
                // 大小写不敏感：大写别名也能归一。
                assert_eq!(normalize_region_alias(preset, &alias.to_ascii_uppercase()), *target);
            }
        }
    }

    #[test]
    fn region_alias_miss_returns_original() {
        assert_eq!(normalize_region_alias("tencent-cloud", "intl"), "intl");
        assert_eq!(normalize_region_alias("unknown-preset", "enterprise"), "enterprise");
        assert_eq!(normalize_region_alias("tencent-cloud", ""), "");
    }

    #[test]
    fn moved_endpoint_full_golden_roundtrip() {
        // 全量逐条对拍：每条 golden 记录命中迁移表，resolved 等于上游给出的目标。
        for rec in moved_endpoints_golden() {
            let migrated = migrate_moved_endpoint(&rec.original);
            assert!(migrated.moved);
            assert_eq!(migrated.matched_key.as_deref(), Some(rec.original.as_str()));
            let expected = if !rec.chat.is_empty() {
                rec.chat.clone()
            } else if !rec.responses.is_empty() {
                rec.responses.clone()
            } else {
                rec.anthropic.clone()
            };
            assert_eq!(migrated.resolved, expected);
        }
    }

    #[test]
    fn moved_endpoint_case_insensitive_match() {
        let migrated = migrate_moved_endpoint("HTTPS://API.LKEAP.CLOUD.TENCENT.COM/PLAN/V3");
        assert!(migrated.moved);
        assert_eq!(
            migrated.resolved,
            "https://tokenhub.tencentmaas.com/plan/v3"
        );
    }

    #[test]
    fn moved_endpoint_miss_returns_original() {
        let own = "https://my-relay.example.com/v1";
        let m = migrate_moved_endpoint(own);
        assert!(!m.moved);
        assert_eq!(m.resolved, own);
        assert!(m.matched_key.is_none());
        // 空串原样返回。
        let m2 = migrate_moved_endpoint("");
        assert!(!m2.moved);
        assert_eq!(m2.resolved, "");
    }

    #[test]
    fn anthropic_only_endpoint_maps_to_anthropic() {
        let rec = moved_endpoints_golden()
            .iter()
            .find(|r| r.original.ends_with("/plan/anthropic"))
            .expect("anthropic 端点记录存在");
        let m = migrate_moved_endpoint(&rec.original);
        assert_eq!(m.resolved, rec.anthropic);
        assert!(!m.resolved.is_empty());
    }
}
