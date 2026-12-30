//! 聚合成员模型合并引擎。
//!
//! 规则对齐上游 `commands/provider.rs::suggested_claude_desktop_routes`：
//! 多个别名指向同一后端上游时合并成一条 route，`supports_1m` 取 OR；
//! 独立上游不合并。发布 id 冲突时保留首条并记录冲突明细，保证最终目录无重复对外 ID。

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::one_m::{has_one_m_marker, strip_one_m_suffix};
use super::prefix::{encode, AppType};

/// 聚合成员下的单个模型配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberModel {
    /// 上游模型 id（配置原值，可能带 `[1m]`）。
    pub model: String,
    /// 显示名（行里配的，没有则取模型名）。
    pub display_name: Option<String>,
    /// 上下文窗口（token），未配置时由目录合成层回退。
    pub context_window: Option<u64>,
    /// 是否声明 1M 能力（与模型 id 上的 `[1m]` 标记取并集）。
    pub supports_1m: bool,
    /// 声明的推理档位（canonical 化在 Codex 目录层处理）。
    pub reasoning_levels: Vec<String>,
    /// 默认推理档位。
    pub default_reasoning_level: Option<String>,
    /// 声明的模态能力。
    pub input_modalities: Vec<String>,
    /// 行内显式 base_instructions 覆盖。
    pub base_instructions: Option<String>,
}

/// 聚合成员（一家供应商 / 一张聚合卡片）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AggregationMember {
    /// 成员 key（用于前缀编码，对应上游 `allocate_key` 产生的 key）。
    pub id: String,
    /// 成员显示名。
    pub label: String,
    /// 禁用成员整组跳过（不进目录）。
    pub enabled: bool,
    /// 所属供应商名。
    pub provider: String,
    pub models: Vec<MemberModel>,
}

/// 合并后的目录条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    /// 对外发布的聚合 id（带保留前缀）。
    pub published_id: String,
    /// 保留下来的首条所属成员 key。
    pub member_key: String,
    /// 所属供应商名。
    pub provider: String,
    /// 去掉 1M 标记的上游模型名。
    pub upstream_model: String,
    /// 发往上游的原值（1M 模型带标记）。
    pub upstream_raw: String,
    pub display_name: Option<String>,
    pub context_window: Option<u64>,
    pub supports_1m: bool,
    pub reasoning_levels: Vec<String>,
    pub default_reasoning_level: Option<String>,
    pub input_modalities: Vec<String>,
    pub base_instructions: Option<String>,
    /// 是否由跨成员共享上游合并而来。
    pub merged: bool,
}

/// 发布 id 冲突明细。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogConflict {
    /// 冲突的对外模型 id。
    pub conflict_id: String,
    /// 保留下来的成员 key。
    pub kept_member: String,
    /// 被丢弃的成员 key。
    pub dropped_member: String,
    /// 冲突条目对应的上游模型名。
    pub upstream_model: String,
}

/// 聚合目录合成结果。
#[derive(Debug, Clone, Default)]
pub struct AggregationCatalog {
    pub entries: Vec<CatalogEntry>,
    pub conflicts: Vec<CatalogConflict>,
}

fn non_empty_string(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn parse_u64(value: Option<&Value>) -> Option<u64> {
    value.and_then(|v| match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    })
}

fn parse_string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

impl MemberModel {
    /// 从 JSON 配置解析（兼容 camelCase / snake_case 键名）。
    pub fn from_json(value: &Value) -> Option<Self> {
        let model = value
            .get("model")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())?
            .to_string();

        let display_name = non_empty_string(
            value
                .get("displayName")
                .or_else(|| value.get("display_name"))
                .and_then(Value::as_str),
        );
        let context_window = parse_u64(
            value
                .get("contextWindow")
                .or_else(|| value.get("context_window")),
        );
        let supports_1m = value
            .get("supports1m")
            .or_else(|| value.get("supports_1m"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || has_one_m_marker(&model);
        let reasoning_levels = parse_string_list(
            value
                .get("reasoningLevels")
                .or_else(|| value.get("reasoning_levels")),
        );
        let default_reasoning_level = non_empty_string(
            value
                .get("defaultReasoningLevel")
                .or_else(|| value.get("default_reasoning_level"))
                .and_then(Value::as_str),
        );
        let input_modalities = parse_string_list(
            value
                .get("inputModalities")
                .or_else(|| value.get("input_modalities")),
        );
        let base_instructions = non_empty_string(
            value
                .get("baseInstructions")
                .or_else(|| value.get("base_instructions"))
                .and_then(Value::as_str),
        );

        Some(MemberModel {
            model,
            display_name,
            context_window,
            supports_1m,
            reasoning_levels,
            default_reasoning_level,
            input_modalities,
            base_instructions,
        })
    }
}

impl AggregationMember {
    /// 从 JSON 对象解析。
    pub fn from_json(value: &Value) -> Option<Self> {
        let id = value
            .get("id")
            .or_else(|| value.get("key"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())?
            .to_string();
        let label = non_empty_string(value.get("label").and_then(Value::as_str))
            .unwrap_or_else(|| id.clone());
        let enabled = value
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let provider = non_empty_string(value.get("provider").and_then(Value::as_str))
            .unwrap_or_else(|| label.clone());
        let models = value
            .get("models")
            .and_then(|v| v.as_array())
            .map(|items| items.iter().filter_map(MemberModel::from_json).collect())
            .unwrap_or_default();
        Some(AggregationMember {
            id,
            label,
            enabled,
            provider,
            models,
        })
    }
}

/// 把两份档位/模态列表并集去重，保留先出现的顺序。
fn union_unique(a: &mut Vec<String>, b: &[String]) {
    for item in b {
        if !a.contains(item) {
            a.push(item.clone());
        }
    }
}

/// 合并两份可选标量：保留首条非空值。
fn merge_first_present<T: Clone>(a: &mut Option<T>, b: Option<T>) {
    if a.is_none() {
        *a = b;
    }
}

/// 按对外发布 id 去重：同一 id 保留首条，被丢弃条目记入 conflicts（对齐上游
/// `dedup_by(|a, b| a.route_id == b.route_id)` 保留首条的策略）。
pub fn dedup_by_published_id(
    entries: Vec<CatalogEntry>,
) -> (Vec<CatalogEntry>, Vec<CatalogConflict>) {
    let mut kept: Vec<CatalogEntry> = Vec::with_capacity(entries.len());
    let mut conflicts: Vec<CatalogConflict> = Vec::new();
    let mut used: HashSet<String> = HashSet::new();

    for entry in entries {
        if !used.insert(entry.published_id.clone()) {
            let kept_member = kept
                .iter()
                .find(|e| e.published_id == entry.published_id)
                .map(|e| e.member_key.clone())
                .unwrap_or_else(|| entry.member_key.clone());
            conflicts.push(CatalogConflict {
                conflict_id: entry.published_id.clone(),
                kept_member,
                dropped_member: entry.member_key.clone(),
                upstream_model: entry.upstream_model.clone(),
            });
            continue;
        }
        kept.push(entry);
    }

    (kept, conflicts)
}

/// 构建聚合目录：禁用成员跳过、共享上游 OR 合并、发布 id 去重与冲突记录。
pub fn build_aggregation_catalog(members: &[AggregationMember], app: AppType) -> AggregationCatalog {
    let mut collected: Vec<CatalogEntry> = Vec::new();

    // 共享上游合并桶：key = 归一化上游模型名；保留首条成员信息。
    let mut upstream_buckets: HashMap<String, usize> = HashMap::new();

    for member in members {
        if !member.enabled {
            continue;
        }
        for model in &member.models {
            let upstream_model = strip_one_m_suffix(&model.model).trim().to_string();
            if upstream_model.is_empty() {
                continue;
            }
            let one_m = model.supports_1m;
            let published_id = encode(app, &member.id, &upstream_model, one_m);

            if let Some(&bucket_idx) = upstream_buckets.get(&upstream_model) {
                // 共享上游合并：supports_1m OR，能力列表并集，首条保留身份字段。
                let entry = &mut collected[bucket_idx];
                entry.supports_1m = entry.supports_1m || one_m;
                union_unique(&mut entry.reasoning_levels, &model.reasoning_levels);
                union_unique(&mut entry.input_modalities, &model.input_modalities);
                merge_first_present(&mut entry.display_name, model.display_name.clone());
                merge_first_present(&mut entry.context_window, model.context_window);
                merge_first_present(&mut entry.base_instructions, model.base_instructions.clone());
                merge_first_present(&mut entry.default_reasoning_level, model.default_reasoning_level.clone());
                entry.merged = true;
                continue;
            }

            let idx = collected.len();
            upstream_buckets.insert(upstream_model.clone(), idx);
            collected.push(CatalogEntry {
                published_id,
                member_key: member.id.clone(),
                provider: member.provider.clone(),
                upstream_model,
                upstream_raw: model.model.clone(),
                display_name: model.display_name.clone(),
                context_window: model.context_window,
                supports_1m: one_m,
                reasoning_levels: model.reasoning_levels.clone(),
                default_reasoning_level: model.default_reasoning_level.clone(),
                input_modalities: model.input_modalities.clone(),
                base_instructions: model.base_instructions.clone(),
                merged: false,
            });
        }
    }

    let (entries, conflicts) = dedup_by_published_id(collected);
    AggregationCatalog { entries, conflicts }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: &str, enabled: bool, models: &[(&str, bool)]) -> AggregationMember {
        AggregationMember {
            id: id.to_string(),
            label: format!("Label {id}"),
            enabled,
            provider: format!("Provider {id}"),
            models: models
                .iter()
                .map(|(model, one_m)| MemberModel {
                    model: model.to_string(),
                    display_name: None,
                    context_window: None,
                    supports_1m: *one_m,
                    reasoning_levels: Vec::new(),
                    default_reasoning_level: None,
                    input_modalities: Vec::new(),
                    base_instructions: None,
                })
                .collect(),
        }
    }

    #[test]
    fn disabled_members_are_skipped() {
        let members = vec![
            member("a", false, &[("m1", false)]),
            member("b", true, &[("m2", false)]),
        ];
        let catalog = build_aggregation_catalog(&members, AppType::Codex);
        assert_eq!(catalog.entries.len(), 1);
        assert_eq!(catalog.entries[0].member_key, "b");
    }

    #[test]
    fn empty_member_models_do_not_appear() {
        let members = vec![AggregationMember {
            id: "a".to_string(),
            label: "A".to_string(),
            enabled: true,
            provider: "A".to_string(),
            models: Vec::new(),
        }];
        let catalog = build_aggregation_catalog(&members, AppType::Codex);
        assert!(catalog.entries.is_empty());
    }

    #[test]
    fn shared_upstream_merges_into_one_route_with_or_1m() {
        // 对齐上游测试 `route_aggregation_merges_shared_upstream_and_falls_back_to_anthropic_model`：
        // MiniMax-M2[1M] + MiniMax-M2 合并为一条，supports_1m = true。
        let members = vec![
            member("kimi", true, &[("MiniMax-M2[1M]", true)]),
            member("grok", true, &[("MiniMax-M2", false)]),
        ];
        let catalog = build_aggregation_catalog(&members, AppType::Codex);
        assert_eq!(catalog.entries.len(), 1);
        assert!(catalog.entries[0].supports_1m);
        assert!(catalog.entries[0].merged);
    }

    #[test]
    fn shared_upstream_or_false_false_is_false() {
        let members = vec![
            member("a", true, &[("MiniMax-M2", false)]),
            member("b", true, &[("MiniMax-M2", false)]),
        ];
        let catalog = build_aggregation_catalog(&members, AppType::Codex);
        assert_eq!(catalog.entries.len(), 1);
        assert!(!catalog.entries[0].supports_1m);
    }

    #[test]
    fn independent_upstreams_produce_separate_routes() {
        let members = vec![
            member("a", true, &[("GLM-4.6", false)]),
            member("b", true, &[("GLM-4-Air", false)]),
            member("c", true, &[("GLM-4-Flash", false)]),
        ];
        let catalog = build_aggregation_catalog(&members, AppType::Codex);
        assert_eq!(catalog.entries.len(), 3);
    }

    #[test]
    fn merged_entry_keeps_first_identity_and_unions_capabilities() {
        let first = AggregationMember {
            id: "alpha".to_string(),
            label: "Alpha".to_string(),
            enabled: true,
            provider: "Alpha".to_string(),
            models: vec![MemberModel {
                model: "shared".to_string(),
                display_name: Some("First Name".to_string()),
                context_window: Some(128_000),
                supports_1m: false,
                reasoning_levels: vec!["low".to_string(), "high".to_string()],
                default_reasoning_level: Some("low".to_string()),
                input_modalities: vec!["text".to_string()],
                base_instructions: Some("first instructions".to_string()),
            }],
        };
        let second = AggregationMember {
            id: "beta".to_string(),
            label: "Beta".to_string(),
            enabled: true,
            provider: "Beta".to_string(),
            models: vec![MemberModel {
                model: "shared".to_string(),
                display_name: None,
                context_window: None,
                supports_1m: true,
                reasoning_levels: vec!["high".to_string(), "medium".to_string()],
                default_reasoning_level: None,
                input_modalities: vec!["image".to_string()],
                base_instructions: None,
            }],
        };
        let catalog = build_aggregation_catalog(&[first, second], AppType::Codex);
        let e = &catalog.entries[0];
        assert_eq!(e.member_key, "alpha");
        assert_eq!(e.display_name.as_deref(), Some("First Name"));
        assert_eq!(e.context_window, Some(128_000));
        assert!(e.supports_1m);
        assert_eq!(e.reasoning_levels, vec!["low", "high", "medium"]);
        assert_eq!(e.input_modalities, vec!["text", "image"]);
        assert_eq!(e.base_instructions.as_deref(), Some("first instructions"));
        assert_eq!(e.default_reasoning_level.as_deref(), Some("low"));
    }

    fn entry(id: &str, member_key: &str, upstream: &str) -> CatalogEntry {
        CatalogEntry {
            published_id: id.to_string(),
            member_key: member_key.to_string(),
            provider: member_key.to_string(),
            upstream_model: upstream.to_string(),
            upstream_raw: upstream.to_string(),
            display_name: None,
            context_window: None,
            supports_1m: false,
            reasoning_levels: Vec::new(),
            default_reasoning_level: None,
            input_modalities: Vec::new(),
            base_instructions: None,
            merged: false,
        }
    }

    #[test]
    fn published_id_collision_keeps_first_and_reports_one_conflict() {
        // 两条不同成员映射到同一对外 id：保留首条，conflicts 精确一条，标明被丢弃成员。
        let entries = vec![
            entry("ccs-a/dup", "a", "dup-model"),
            entry("ccs-a/dup", "b", "dup-model"),
        ];
        let (kept, conflicts) = dedup_by_published_id(entries);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].member_key, "a");
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].conflict_id, "ccs-a/dup");
        assert_eq!(conflicts[0].kept_member, "a");
        assert_eq!(conflicts[0].dropped_member, "b");
    }

    #[test]
    fn build_catalog_has_no_duplicate_published_ids() {
        let members = vec![
            member("a", true, &[("dup-model", false)]),
            member("a", true, &[("dup-model", false)]),
        ];
        let catalog = build_aggregation_catalog(&members, AppType::Codex);
        let ids: Vec<&str> = catalog.entries.iter().map(|e| e.published_id.as_str()).collect();
        assert_eq!(ids.len(), ids.iter().collect::<HashSet<_>>().len());
    }

    #[test]
    fn codex_published_id_uses_prefix_encoding() {
        let members = vec![member("kimi", true, &[("kimi-k3", true)])];
        let catalog = build_aggregation_catalog(&members, AppType::Codex);
        assert_eq!(catalog.entries[0].published_id, "ccs-kimi/kimi-k3");
    }

    #[test]
    fn member_order_is_preserved() {
        let members = vec![
            member("zeta", true, &[("m-zeta", false)]),
            member("alpha", true, &[("m-alpha", false)]),
        ];
        let catalog = build_aggregation_catalog(&members, AppType::Codex);
        assert_eq!(
            catalog.entries.iter().map(|e| e.member_key.as_str()).collect::<Vec<_>>(),
            vec!["zeta", "alpha"]
        );
    }

    #[test]
    fn member_model_from_json_reads_camel_and_snake_case() {
        let value = serde_json::json!({
            "model": "glm-5.2v[1M]",
            "displayName": "GLM 5.2V",
            "contextWindow": 256000,
            "supports1m": true,
            "reasoningLevels": ["none", "high"],
            "defaultReasoningLevel": "high",
            "inputModalities": ["text", "image"],
            "baseInstructions": "be helpful"
        });
        let model = MemberModel::from_json(&value).expect("parsed");
        assert_eq!(model.model, "glm-5.2v[1M]");
        assert_eq!(model.display_name.as_deref(), Some("GLM 5.2V"));
        assert_eq!(model.context_window, Some(256_000));
        assert!(model.supports_1m);
        assert_eq!(model.reasoning_levels, vec!["none", "high"]);
        assert_eq!(model.input_modalities, vec!["text", "image"]);
        assert_eq!(model.base_instructions.as_deref(), Some("be helpful"));
    }

    #[test]
    fn member_model_from_json_rejects_empty_model() {
        let value = serde_json::json!({ "model": "  " });
        assert!(MemberModel::from_json(&value).is_none());
    }

    #[test]
    fn member_from_json_defaults_label_and_enabled() {
        let value = serde_json::json!({
            "id": "provider-x",
            "models": [{ "model": "m1" }]
        });
        let member = AggregationMember::from_json(&value).expect("parsed");
        assert_eq!(member.label, "provider-x");
        assert!(member.enabled);
        assert_eq!(member.provider, "provider-x");
        assert_eq!(member.models.len(), 1);
    }
}
