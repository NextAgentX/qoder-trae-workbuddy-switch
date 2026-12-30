//! 13 条 CC-CLI golden 样例与 Codex 补充片段（COMP-03 尾款 ③）。
//!
//! 提供：
//! - H4 覆盖的 13 个客户端 id 常量列表；
//! - 每个客户端一条可落盘的样例 [`WireProvider`]（仅供测试 / 预览构造，不读真实家目录）；
//! - Codex `cc-switch-model-catalog.json` 模型条目构造器（推理档位元数据补齐）。

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::modules::fusion_cli_dialects::{UsageScript, WireModel, WireProvider};

/// 上游 Codex 认识的规范推理档位（最低 → 最高），顺序与上游
/// `CODEX_REASONING_LEVEL_DESCRIPTIONS` 对齐。
pub const CODEX_REASONING_LEVELS: [(&str, &str); 8] = [
    ("none", "Disable Thinking"),
    ("minimal", "Minimal reasoning"),
    ("low", "Fast responses with lighter reasoning"),
    ("medium", "Balances speed and reasoning depth for everyday tasks"),
    ("high", "Greater reasoning depth for complex problems"),
    ("xhigh", "Extra high reasoning depth for complex problems"),
    ("max", "Maximum reasoning depth for the hardest problems"),
    ("ultra", "Ultra reasoning depth"),
];

/// H4 覆盖的 13 个客户端 id（与 G1 `REGISTRY` 中 COMP-03 13 条方言一致）。
pub fn all_h4_clients() -> &'static [&'static str] {
    &[
        "claude", "codex", "gemini", "pi", "mcode", "kimi", "dsh", "agy", "omp",
        "copilot", "codebuddy", "zcode", "qoder",
    ]
}

fn sample_model() -> WireModel {
    WireModel {
        id: "sample-model".to_string(),
        name: "Sample Model".to_string(),
        context_window: Some(128_000),
        max_tokens: Some(4_096),
        reasoning: Some(json!({ "effort": "medium" })),
        input: vec!["text".to_string()],
    }
}

/// 构造某客户端的样例 provider（测试 / 预览用；`base_url` 为保留域名，密钥为占位符）。
pub fn h4_sample_provider(client_id: &str) -> WireProvider {
    let id = format!("sample-{client_id}");
    let mut extra: BTreeMap<String, Value> = BTreeMap::new();

    // 方言相关的补充字段随客户端注入，供投影测试断言。
    match client_id {
        "codex" => {
            extra.insert("wire_api".to_string(), json!("responses"));
        }
        "qoder" => {
            extra.insert("type".to_string(), json!("openai-compatible"));
            extra.insert("protocol".to_string(), json!("openai"));
        }
        "copilot" => {
            extra.insert("official".to_string(), json!(false));
        }
        _ => {}
    }

    WireProvider {
        id,
        display_name: "Sample Provider".to_string(),
        base_url: "https://example.invalid/v1".to_string(),
        api_key: "sk-test-placeholder".to_string(),
        models: vec![sample_model()],
        wire_api: Some("openai".to_string()),
        protocol: None,
        headers: BTreeMap::new(),
        usage_script: Some(UsageScript {
            enabled: false,
            language: "js".to_string(),
            code: String::new(),
            timeout: None,
            api_key: None,
            base_url: None,
            access_token: None,
            user_id: None,
        }),
        reasoning_effort: Some("medium".to_string()),
        extra,
    }
}

/// 构造 Codex 模型目录条目（`cc-switch-model-catalog.json` 内单个模型）。
///
/// 仅补齐模型 id / 名称 / 上下文窗口 / 推理档位元数据；上游模板匹配、模态裁剪、
/// 基础指令覆盖等复杂目录镜像逻辑不在本轨道。
pub fn build_codex_catalog_entry(
    model_id: &str,
    display_name: &str,
    context_window: u64,
    default_reasoning: Option<&str>,
) -> Value {
    let supported: Vec<Value> = CODEX_REASONING_LEVELS
        .iter()
        .map(|(effort, description)| {
            json!({ "effort": effort, "description": description })
        })
        .collect();

    let default_level = default_reasoning.unwrap_or("medium");
    json!({
        "id": model_id,
        "name": display_name,
        "context_window": context_window,
        "supported_reasoning_levels": supported,
        "default_reasoning_level": default_level,
        "input_modalities": ["text"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fusion_cli_dialects::build_targets;
    use crate::modules::fusion_cli_dialects::FragmentBody;
    use serde_json::json;

    #[test]
    fn all_thirteen_clients_project_at_least_one_target() {
        for client in all_h4_clients() {
            let provider = h4_sample_provider(client);
            let fragments = build_targets(client, &provider).expect("投影失败");
            assert!(!fragments.is_empty(), "{client} 没有片段");
            let writable = fragments
                .iter()
                .filter(|f| !matches!(f.body, FragmentBody::Skip))
                .count();
            assert!(writable >= 1, "{client} 无可写片段");
        }
    }

    #[test]
    fn codex_catalog_entry_carries_reasoning_metadata() {
        let entry = build_codex_catalog_entry("gpt-x", "GPT X", 200_000, Some("high"));
        assert_eq!(entry["id"], json!("gpt-x"));
        assert_eq!(entry["context_window"], json!(200_000));
        assert_eq!(entry["default_reasoning_level"], json!("high"));
        let levels = entry["supported_reasoning_levels"].as_array().unwrap();
        assert_eq!(levels.len(), CODEX_REASONING_LEVELS.len());
        assert!(levels.iter().any(|l| l["effort"] == json!("high")));
    }
}

