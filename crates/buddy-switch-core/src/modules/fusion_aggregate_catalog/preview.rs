//! 跨层预览入口：供后续 Tauri / HTTP 接线直接调用的纯 JSON 合成函数。
//!
//! 这些函数不触碰数据库、文件系统或网络；输入为 JSON 字符串，输出为 `serde_json::Value`。

use serde_json::Value;

use super::codex::{self, CodexProfile};
use super::member::{self, AggregationCatalog, AggregationMember};
use super::prefix::AppType;

fn parse_json(input: &str, label: &str) -> Result<Value, String> {
    serde_json::from_str::<Value>(input.trim())
        .map_err(|e| format!("invalid {label} JSON: {e}"))
}

fn members_from_value(value: &Value) -> Vec<AggregationMember> {
    let array = value
        .get("members")
        .and_then(|v| v.as_array())
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default();
    array.iter().filter_map(AggregationMember::from_json).collect()
}

fn catalog_entry_to_json(entry: &super::member::CatalogEntry) -> Value {
    serde_json::json!({
        "published_id": entry.published_id,
        "member_key": entry.member_key,
        "provider": entry.provider,
        "upstream_model": entry.upstream_model,
        "upstream_raw": entry.upstream_raw,
        "display_name": entry.display_name,
        "context_window": entry.context_window,
        "supports_1m": entry.supports_1m,
        "reasoning_levels": entry.reasoning_levels,
        "default_reasoning_level": entry.default_reasoning_level,
        "input_modalities": entry.input_modalities,
        "base_instructions": entry.base_instructions,
        "merged": entry.merged,
    })
}

fn catalog_to_json(catalog: &AggregationCatalog) -> Value {
    let entries = catalog.entries.iter().map(catalog_entry_to_json).collect::<Vec<_>>();
    let conflicts = catalog
        .conflicts
        .iter()
        .map(|c| {
            serde_json::json!({
                "conflict_id": c.conflict_id,
                "kept_member": c.kept_member,
                "dropped_member": c.dropped_member,
                "upstream_model": c.upstream_model,
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({ "entries": entries, "conflicts": conflicts })
}

/// 聚合目录预览：把成员模型列表合成对外发布目录（含共享上游合并与冲突明细）。
///
/// `members_json` 可以是成员数组，或 `{ "members": [...] }`；`opts_json` 可选，
/// 支持 `{"app": "codex"|"claude"|"agy"|"claude_desktop", "default_context_window": 128000}`。
pub fn aggregate_catalog_preview(
    members_json: String,
    opts_json: Option<String>,
) -> Result<Value, String> {
    let members_value = parse_json(&members_json, "members")?;
    let members = members_from_value(&members_value);

    let mut app = AppType::Codex;
    let mut _default_context_window: u64 = codex::DEFAULT_CONTEXT_WINDOW;
    if let Some(opts) = opts_json {
        if !opts.trim().is_empty() {
            let opts = parse_json(&opts, "options")?;
            if let Some(app_slug) = opts.get("app").and_then(|v| v.as_str()) {
                app = AppType::from_slug(app_slug);
            }
            if let Some(window) = opts
                .get("default_context_window")
                .and_then(|v| v.as_u64())
            {
                _default_context_window = window;
            }
        }
    }

    let catalog = member::build_aggregation_catalog(&members, app);
    let mut out = catalog_to_json(&catalog);
    out["app"] = serde_json::json!(app.as_slug());
    Ok(out)
}

/// Codex 目录预览：把 provider 卡片的 modelCatalog 合成为 Codex 外部目录条目。
///
/// `input_json` 形如：
/// `{ "modelCatalog": { "models": [...] }, "profile": "proxy_chat", "default_context_window": 128000 }`。
pub fn codex_catalog_preview(input_json: String) -> Result<Value, String> {
    let input = parse_json(&input_json, "codex catalog")?;
    let profile = input
        .get("profile")
        .and_then(|v| v.as_str())
        .map(CodexProfile::from_slug)
        .unwrap_or(CodexProfile::ProxyChat);
    let default_context_window = input
        .get("default_context_window")
        .and_then(|v| v.as_u64())
        .filter(|w| *w > 0)
        .unwrap_or(codex::DEFAULT_CONTEXT_WINDOW);

    let specs = codex::parse_specs(&input);
    let catalog = codex::build_catalog(&specs, profile, default_context_window);
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aggregate_preview_builds_codex_entries() {
        let members = serde_json::json!({
            "members": [
                {
                    "id": "kimi",
                    "label": "Kimi",
                    "provider": "Kimi For Coding",
                    "models": [
                        { "model": "kimi-k3[1M]", "displayName": "Kimi K3", "contextWindow": 256000 }
                    ]
                },
                {
                    "id": "grok",
                    "enabled": true,
                    "models": [ { "model": "grok-4", "supports1m": false } ]
                }
            ]
        });
        let out = aggregate_catalog_preview(members.to_string(), None).expect("ok");
        assert_eq!(out["app"], json!("codex"));
        let entries = out["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["published_id"], json!("ccs-kimi/kimi-k3"));
        assert_eq!(entries[0]["supports_1m"], json!(true));
        assert!(out["conflicts"].as_array().unwrap().is_empty());
    }

    #[test]
    fn aggregate_preview_accepts_plain_array() {
        let members = serde_json::json!([
            { "id": "a", "models": [ { "model": "m1" } ] }
        ]);
        let out = aggregate_catalog_preview(members.to_string(), Some(r#"{ "app": "claude" }"#.to_string()))
            .expect("ok");
        assert_eq!(out["app"], json!("claude"));
        assert_eq!(out["entries"][0]["published_id"], json!("ccs-claude-a--m1"));
    }

    #[test]
    fn aggregate_preview_disabled_member_excluded() {
        let members = serde_json::json!([
            { "id": "off", "enabled": false, "models": [ { "model": "m-x" } ] },
            { "id": "on", "models": [ { "model": "m-y" } ] }
        ]);
        let out = aggregate_catalog_preview(members.to_string(), None).expect("ok");
        assert_eq!(out["entries"].as_array().unwrap().len(), 1);
        assert_eq!(out["entries"][0]["member_key"], json!("on"));
    }

    #[test]
    fn aggregate_preview_reports_parse_errors() {
        let err = aggregate_catalog_preview("{ not json".to_string(), None).unwrap_err();
        assert!(err.contains("invalid members JSON"));
    }

    #[test]
    fn codex_preview_synthesizes_catalog() {
        let input = serde_json::json!({
            "profile": "proxy_chat",
            "modelCatalog": { "models": [
                { "model": "deepseek-v4-flash", "displayName": "DeepSeek V4 Flash", "contextWindow": "64000" },
                { "model": "kimi-k2", "baseInstructions": "be Kimi" }
            ] }
        });
        let catalog = codex_catalog_preview(input.to_string()).expect("ok");
        let models = catalog["models"].as_array().unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0]["slug"], json!("deepseek-v4-flash"));
        assert_eq!(models[0]["context_window"], json!(64_000));
        assert_eq!(models[1]["base_instructions"], json!("be Kimi"));
    }

    #[test]
    fn codex_preview_native_profile_strips_messages() {
        let input = serde_json::json!({
            "profile": "native_responses",
            "modelCatalog": { "models": [ { "model": "MiniMax-M3", "baseInstructions": "custom" } ] }
        });
        let catalog = codex_catalog_preview(input.to_string()).expect("ok");
        let entry = &catalog["models"][0];
        assert!(entry.get("model_messages").is_none());
        assert_eq!(entry["base_instructions"], json!("custom"));
    }

    #[test]
    fn codex_preview_default_window_applies() {
        let input = serde_json::json!({
            "default_context_window": 96_000,
            "modelCatalog": { "models": [ { "model": "m" } ] }
        });
        let catalog = codex_catalog_preview(input.to_string()).expect("ok");
        assert_eq!(catalog["models"][0]["context_window"], json!(96_000));
    }

    #[test]
    fn codex_preview_rejects_bad_json() {
        let err = codex_catalog_preview("[1, 2".to_string()).unwrap_err();
        assert!(err.contains("invalid codex catalog JSON"));
    }

    #[test]
    fn aggregate_preview_empty_input_yields_empty_entries() {
        let out = aggregate_catalog_preview("[]".to_string(), None).expect("ok");
        assert!(out["entries"].as_array().unwrap().is_empty());
        assert!(out["conflicts"].as_array().unwrap().is_empty());
    }
}
