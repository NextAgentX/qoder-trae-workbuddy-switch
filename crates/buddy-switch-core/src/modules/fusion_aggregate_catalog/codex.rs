//! Codex `model_catalog` 合成器内核。
//!
//! 忠实移植上游固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`
//! `src-tauri/src/codex_config.rs` 的纯规则部分：spec 解析、工具 profile、模板骨架、
//! 条目字段合成、推理档位 canonical 化、模态推断、`base_instructions` REQUIRED 语义与
//! 显式覆盖优先级。官方目录镜像、CLI 探测、主模型补发等宿主接线逻辑不在本内核范围。

use serde_json::{json, Value};

/// 默认上下文窗口（上游 `128_000`）。
pub const DEFAULT_CONTEXT_WINDOW: u64 = 128_000;

/// Codex 工具 profile（对齐上游 `CodexCatalogToolProfile`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CodexProfile {
    NativeResponses,
    ProxyChat,
    Copilot,
    Anthropic,
    GeminiNative,
}

impl CodexProfile {
    /// 从配置 slug 解析（预览入口用）。
    pub fn from_slug(value: &str) -> Self {
        match value {
            "native_responses" | "native" | "anthropic_native" => CodexProfile::NativeResponses,
            "proxy_chat" | "proxychat" | "proxy" => CodexProfile::ProxyChat,
            "copilot" | "github_copilot" => CodexProfile::Copilot,
            "anthropic" => CodexProfile::Anthropic,
            "gemini_native" | "gemini" => CodexProfile::GeminiNative,
            _ => CodexProfile::ProxyChat,
        }
    }

    /// 归一化 slug。
    pub fn as_slug(self) -> &'static str {
        match self {
            CodexProfile::NativeResponses => "native_responses",
            CodexProfile::ProxyChat => "proxy_chat",
            CodexProfile::Copilot => "copilot",
            CodexProfile::Anthropic => "anthropic",
            CodexProfile::GeminiNative => "gemini_native",
        }
    }
}

/// 目录条目 spec（对齐上游 `CodexCatalogModelSpec`）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CodexSpec {
    pub model: String,
    pub display_name: Option<String>,
    pub context_window: Option<u64>,
    pub supports_parallel_tool_calls: Option<bool>,
    pub input_modalities: Option<Vec<String>>,
    pub base_instructions: Option<String>,
    pub reasoning_levels: Option<Vec<String>>,
    pub default_reasoning_level: Option<String>,
}

fn non_empty(value: Option<&str>) -> Option<String> {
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

/// 从 `modelCatalog.models[]` 条目解析 spec（兼容 camelCase / snake_case 键名）。
pub fn parse_specs(settings: &Value) -> Vec<CodexSpec> {
    let Some(models) = settings
        .get("modelCatalog")
        .and_then(|catalog| catalog.get("models"))
        .and_then(|models| models.as_array())
    else {
        return Vec::new();
    };

    let mut seen = std::collections::HashSet::new();
    let mut specs = Vec::new();

    for model_config in models {
        let Some(model) = model_config
            .get("model")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !seen.insert(model.to_string()) {
            continue;
        }

        let display_name = non_empty(
            model_config
                .get("displayName")
                .or_else(|| model_config.get("display_name"))
                .and_then(Value::as_str),
        );
        let context_window = parse_u64(
            model_config
                .get("contextWindow")
                .or_else(|| model_config.get("context_window")),
        );
        let supports_parallel_tool_calls = model_config
            .get("supportsParallelToolCalls")
            .or_else(|| model_config.get("supports_parallel_tool_calls"))
            .and_then(Value::as_bool);
        let input_modalities = parse_string_list(
            model_config
                .get("inputModalities")
                .or_else(|| model_config.get("input_modalities")),
        );
        let base_instructions = non_empty(
            model_config
                .get("baseInstructions")
                .or_else(|| model_config.get("base_instructions"))
                .and_then(Value::as_str),
        );
        let reasoning_levels = parse_string_list(
            model_config
                .get("reasoningLevels")
                .or_else(|| model_config.get("reasoning_levels")),
        );
        let default_reasoning_level = non_empty(
            model_config
                .get("defaultReasoningLevel")
                .or_else(|| model_config.get("default_reasoning_level"))
                .and_then(Value::as_str),
        );

        specs.push(CodexSpec {
            model: model.to_string(),
            display_name,
            context_window,
            supports_parallel_tool_calls,
            input_modalities: (!input_modalities.is_empty()).then_some(input_modalities),
            base_instructions,
            reasoning_levels: (!reasoning_levels.is_empty()).then_some(reasoning_levels),
            default_reasoning_level,
        });
    }

    specs
}

/// Canonical 推理档位及官方描述（对齐上游 `CODEX_REASONING_LEVEL_DESCRIPTIONS`）。
const CODEX_REASONING_LEVEL_DESCRIPTIONS: &[(&str, &str)] = &[
    ("none", "Disable Thinking"),
    ("minimal", "Minimal reasoning"),
    ("low", "Fast responses with lighter reasoning"),
    ("medium", "Balances speed and reasoning depth for everyday tasks"),
    ("high", "Greater reasoning depth for complex problems"),
    ("xhigh", "Extra high reasoning depth for complex problems"),
    ("max", "Maximum reasoning depth for the hardest problems"),
    ("ultra", "Ultra reasoning depth"),
];

fn reasoning_description(effort: &str) -> Option<&'static str> {
    CODEX_REASONING_LEVEL_DESCRIPTIONS
        .iter()
        .find(|(candidate, _)| *candidate == effort)
        .map(|(_, description)| *description)
}

/// 用户声明的档位归约到 canonical 档位（按 lowest → highest 顺序），未知档位丢弃。
pub fn canonical_efforts(levels: &[String]) -> Vec<&str> {
    CODEX_REASONING_LEVEL_DESCRIPTIONS
        .iter()
        .filter(|(effort, _)| levels.iter().any(|candidate| candidate == effort))
        .map(|(effort, _)| *effort)
        .collect()
}

fn supported_reasoning_levels(levels: &[String]) -> Value {
    let entries: Vec<Value> = canonical_efforts(levels)
        .into_iter()
        .map(|effort| {
            let description = reasoning_description(effort).expect("canonical effort always has a description");
            json!({ "effort": effort, "description": description })
        })
        .collect();
    json!(entries)
}

/// 已确认纯文本模型尾名（对齐上游 `is_confirmed_text_only_model` 的 CONFIRMED_TAILS）。
const CONFIRMED_TEXT_ONLY_TAILS: &[&str] = &[
    "ark-code-latest",
    "deepseek-chat",
    "deepseek-reasoner",
    "deepseek-v4-flash-0731",
    "glm-5.1",
    "glm-5.2",
    "glm-5.3",
    "kat-coder",
    "kat-coder-pro",
    "kat-coder-pro v1",
    "kat-coder-pro v2",
    "kat-coder-pro-v1",
    "kat-coder-pro-v2",
    "ling-2.5-1t",
    "ling-2.6-1t",
    "longcat-2.0",
    "longcat-flash-chat",
    "minimax-m2.7",
    "minimax-m2.7-highspeed",
    "mimo-v2.5-pro",
    "qwen3-coder-480b",
    "qwen3-coder-480b-a35b-instruct",
    "qwen3-coder-flash",
    "qwen3-coder-next",
    "qwen3-coder-plus",
    "step-3.5-flash",
    "step-3.5-flash-2603",
    "us.deepseek.r1-v1",
];

fn normalized_tail(model: &str) -> String {
    let normalized = model.to_ascii_lowercase();
    normalized
        .rsplit('/')
        .next()
        .unwrap_or(normalized.as_str())
        .to_string()
}

fn is_confirmed_text_only(model: &str) -> bool {
    let tail = normalized_tail(model);
    CONFIRMED_TEXT_ONLY_TAILS.contains(&tail.as_str())
}

/// 由声明模态 + 纯文本注册表推断输入模态（对齐上游 `codex_catalog_input_modalities`）。
pub fn resolve_input_modalities(model: &str, declared: Option<&[String]>) -> Vec<String> {
    let declares_image = declared.map(|items| {
        items
            .iter()
            .any(|item| item.trim().eq_ignore_ascii_case("image"))
    });
    let modalities = match declares_image {
        Some(false) => vec!["text".to_string()],
        Some(true) => vec!["text".to_string(), "image".to_string()],
        None => {
            if is_confirmed_text_only(model) {
                vec!["text".to_string()]
            } else {
                vec!["text".to_string(), "image".to_string()]
            }
        }
    };
    let declares_audio = declared.is_some_and(|items| {
        items
            .iter()
            .any(|item| item.trim().eq_ignore_ascii_case("audio"))
    });
    let mut modalities = modalities;
    if declares_audio {
        modalities.push("audio".to_string());
    }
    modalities
}

/// 原生 Responses 模板骨架（中性默认，base_instructions 非空）。
fn native_template() -> Value {
    json!({
        "slug": "qwen3-coder-plus",
        "display_name": "qwen3-coder-plus",
        "description": "qwen3-coder-plus",
        "base_instructions": "You are Codex, a coding agent. You and the user share the same workspace and collaborate to achieve the user's goals.",
        "default_reasoning_level": "high",
        "supported_reasoning_levels": [
            { "effort": "none", "description": "Disable Thinking" },
            { "effort": "high", "description": "Greater reasoning depth for complex problems" }
        ],
        "shell_type": "shell_command",
        "visibility": "list",
        "supported_in_api": true,
        "priority": 1000,
        "supports_reasoning_summaries": true,
        "default_reasoning_summary": "none",
        "support_verbosity": false,
        "truncation_policy": { "mode": "bytes", "limit": 10000 },
        "supports_parallel_tool_calls": false,
        "supports_image_detail_original": false,
        "context_window": DEFAULT_CONTEXT_WINDOW,
        "max_context_window": DEFAULT_CONTEXT_WINDOW,
        "effective_context_window_percent": 95,
        "experimental_supported_tools": [],
        "input_modalities": ["text", "image"],
        "supports_search_tool": false
    })
}

/// 经典工具模板骨架（ProxyChat / Copilot 借用，base_instructions 非空）。
fn classic_template() -> Value {
    json!({
        "slug": "gpt-5.5",
        "display_name": "GPT-5.5",
        "description": "Frontier model",
        "base_instructions": "You are Codex, a coding agent based on GPT-5. You and the user share one workspace, and your job is to collaborate with them until their goal is genuinely handled.",
        "model_messages": {
            "instructions_template": "You are Codex, a coding agent based on GPT-5. You and the user share one workspace, and your job is to collaborate with them until their goal is genuinely handled."
        },
        "default_reasoning_level": "medium",
        "supported_reasoning_levels": [
            { "effort": "low", "description": "Fast responses with lighter reasoning" },
            { "effort": "medium", "description": "Balances speed and reasoning depth for everyday tasks" },
            { "effort": "high", "description": "Greater reasoning depth for complex problems" },
            { "effort": "xhigh", "description": "Extra high reasoning depth for complex problems" }
        ],
        "shell_type": "unified_exec",
        "visibility": "list",
        "supported_in_api": true,
        "priority": 1000,
        "additional_speed_tiers": ["fast"],
        "service_tiers": [],
        "availability_nux": null,
        "upgrade": null,
        "supports_reasoning_summaries": true,
        "default_reasoning_summary": "none",
        "support_verbosity": true,
        "truncation_policy": { "mode": "tokens", "limit": 10000 },
        "supports_parallel_tool_calls": true,
        "supports_image_detail_original": false,
        "context_window": DEFAULT_CONTEXT_WINDOW,
        "max_context_window": DEFAULT_CONTEXT_WINDOW,
        "effective_context_window_percent": 95,
        "experimental_supported_tools": [],
        "input_modalities": ["text", "image"],
        "supports_search_tool": true
    })
}

/// 推理档位覆盖：替换 supported_reasoning_levels；默认档位按
/// 显式值 → 模板默认（仍在列表内）→ canonical 最高优先级解析。
fn apply_reasoning_override(
    entry: &mut serde_json::Map<String, Value>,
    template_default: Option<&str>,
    spec: &CodexSpec,
) {
    let Some(levels) = spec.reasoning_levels.as_deref() else {
        return;
    };
    let canonical = canonical_efforts(levels);
    if canonical.is_empty() {
        return;
    }
    entry.insert("supported_reasoning_levels".to_string(), supported_reasoning_levels(levels));

    let default_level = spec
        .default_reasoning_level
        .as_deref()
        .filter(|level| canonical.contains(level))
        .or_else(|| template_default.filter(|level| canonical.contains(level)))
        .or_else(|| canonical.last().copied());
    if let Some(default_level) = default_level {
        entry.insert("default_reasoning_level".to_string(), json!(default_level));
    }
}

/// 显式非空 base_instructions 覆盖模板身份；`model_messages.instructions_template` 同步更新。
fn apply_base_instructions_override(
    entry: &mut serde_json::Map<String, Value>,
    spec: &CodexSpec,
) {
    let Some(base_instructions) = spec
        .base_instructions
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    entry.insert("base_instructions".to_string(), json!(base_instructions));
    if let Some(messages) = entry
        .get_mut("model_messages")
        .and_then(Value::as_object_mut)
    {
        messages.insert(
            "instructions_template".to_string(),
            json!(base_instructions),
        );
    }
}

/// 合成单个目录条目（对齐上游 `codex_catalog_model_entry`）。
pub fn build_entry(
    spec: &CodexSpec,
    priority: usize,
    profile: CodexProfile,
    default_context_window: u64,
) -> Value {
    let template = match profile {
        CodexProfile::NativeResponses | CodexProfile::Anthropic | CodexProfile::GeminiNative => {
            native_template()
        }
        CodexProfile::ProxyChat | CodexProfile::Copilot => classic_template(),
    };
    let mut entry = template.clone();
    let Some(obj) = entry.as_object_mut() else {
        return json!({});
    };

    let display_name = spec.display_name.as_deref().unwrap_or(&spec.model);
    let context_window = spec.context_window.unwrap_or(default_context_window);
    obj.insert("slug".to_string(), json!(spec.model));
    obj.insert("visibility".to_string(), json!("list"));
    obj.insert("display_name".to_string(), json!(display_name));
    obj.insert("description".to_string(), json!(display_name));
    obj.insert("context_window".to_string(), json!(context_window));
    obj.insert("max_context_window".to_string(), json!(context_window));
    obj.insert("priority".to_string(), json!(1000 + priority));
    obj.insert("additional_speed_tiers".to_string(), json!([]));
    obj.insert("service_tiers".to_string(), json!([]));
    obj.insert("availability_nux".to_string(), Value::Null);
    obj.insert("upgrade".to_string(), Value::Null);
    obj.insert(
        "input_modalities".to_string(),
        json!(resolve_input_modalities(&spec.model, spec.input_modalities.as_deref())),
    );

    apply_base_instructions_override(obj, spec);

    if !matches!(
        profile,
        CodexProfile::ProxyChat | CodexProfile::Copilot
    ) {
        // 原生 Responses / Anthropic 网关拒绝自由form apply_patch：剥除相关键，编辑走 shell_command。
        for key in [
            "apply_patch_tool_type",
            "web_search_tool_type",
            "tools",
            "model_messages",
        ] {
            obj.remove(key);
        }
        obj.insert("shell_type".to_string(), json!("shell_command"));
        if let Some(parallel) = spec.supports_parallel_tool_calls {
            obj.insert("supports_parallel_tool_calls".to_string(), json!(parallel));
        }
    }
    if profile == CodexProfile::GeminiNative {
        obj.insert("supports_search_tool".to_string(), json!(true));
    }
    if profile == CodexProfile::Copilot {
        obj.insert(
            "supports_parallel_tool_calls".to_string(),
            json!(spec.supports_parallel_tool_calls.unwrap_or(false)),
        );
    }
    if matches!(
        profile,
        CodexProfile::ProxyChat | CodexProfile::Copilot
    ) {
        obj.insert("supports_image_detail_original".to_string(), json!(false));
    }

    let template_default = template.get("default_reasoning_level").and_then(|v| v.as_str());
    apply_reasoning_override(obj, template_default, spec);

    // base_instructions 是 Codex 目录解析的 REQUIRED 字段：任何条目都必须非空。
    let base_empty = obj
        .get("base_instructions")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .is_none_or(|s| s.is_empty());
    if base_empty {
        let fallback = template
            .get("base_instructions")
            .and_then(|v| v.as_str())
            .unwrap_or("You are Codex, a coding agent.");
        obj.insert("base_instructions".to_string(), json!(fallback));
    }

    entry
}

/// 合成整个 Codex 目录（`{ "models": [...] }`）。
pub fn build_catalog(
    specs: &[CodexSpec],
    profile: CodexProfile,
    default_context_window: u64,
) -> Value {
    let entries: Vec<Value> = specs
        .iter()
        .enumerate()
        .map(|(index, spec)| build_entry(spec, index, profile, default_context_window))
        .collect();
    json!({ "models": entries })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spec(model: &str) -> CodexSpec {
        CodexSpec {
            model: model.to_string(),
            ..CodexSpec::default()
        }
    }

    #[test]
    fn parse_specs_reads_camel_and_snake_case() {
        let settings = serde_json::json!({
            "modelCatalog": { "models": [
                {
                    "model": "deepseek-v4-flash",
                    "displayName": "DeepSeek V4 Flash",
                    "contextWindow": "64000",
                    "supportsParallelToolCalls": true,
                    "inputModalities": ["text", "image"],
                    "baseInstructions": "custom instructions",
                    "reasoningLevels": ["none", "high"],
                    "defaultReasoningLevel": "high"
                },
                { "model": "kimi-k2", "display_name": "Kimi K2" }
            ] }
        });
        let specs = parse_specs(&settings);
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].display_name.as_deref(), Some("DeepSeek V4 Flash"));
        assert_eq!(specs[0].context_window, Some(64_000));
        assert_eq!(specs[0].supports_parallel_tool_calls, Some(true));
        assert_eq!(
            specs[0].input_modalities,
            Some(vec!["text".to_string(), "image".to_string()])
        );
        assert_eq!(specs[0].base_instructions.as_deref(), Some("custom instructions"));
        assert_eq!(specs[1].display_name.as_deref(), Some("Kimi K2"));
    }

    #[test]
    fn parse_specs_dedupes_model_ids() {
        let settings = serde_json::json!({
            "modelCatalog": { "models": [
                { "model": "m1" }, { "model": "m1" }, { "model": "  " }
            ] }
        });
        assert_eq!(parse_specs(&settings).len(), 1);
    }

    #[test]
    fn catalog_entries_carry_slug_visibility_and_window() {
        let first = CodexSpec {
            model: "deepseek-v4-flash".into(),
            context_window: Some(64_000),
            ..CodexSpec::default()
        };
        let specs = vec![first, spec("kimi-k2")];
        let catalog = build_catalog(&specs, CodexProfile::ProxyChat, DEFAULT_CONTEXT_WINDOW);
        let models = catalog["models"].as_array().expect("models");
        assert_eq!(models.len(), 2);
        assert_eq!(models[0]["slug"], json!("deepseek-v4-flash"));
        assert_eq!(models[0]["visibility"], json!("list"));
        assert_eq!(models[0]["context_window"], json!(64_000));
        assert_eq!(models[0]["max_context_window"], json!(64_000));
        assert_eq!(models[1]["context_window"], json!(128_000));
        assert_eq!(models[0]["priority"], json!(1000));
        assert_eq!(models[1]["priority"], json!(1001));
    }

    #[test]
    fn third_party_entries_do_not_inherit_speed_tiers_or_nux() {
        let specs = vec![spec("deepseek-v4-flash")];
        let catalog = build_catalog(&specs, CodexProfile::ProxyChat, DEFAULT_CONTEXT_WINDOW);
        let entry = &catalog["models"][0];
        assert_eq!(entry["additional_speed_tiers"], json!([]));
        assert!(entry["availability_nux"].is_null());
        assert!(entry["upgrade"].is_null());
    }

    #[test]
    fn base_instructions_always_present_non_empty() {
        let specs = vec![spec("qwen3-coder-plus")];
        let catalog = build_catalog(&specs, CodexProfile::NativeResponses, DEFAULT_CONTEXT_WINDOW);
        let base = catalog["models"][0]
            .get("base_instructions")
            .and_then(|v| v.as_str());
        assert!(base.is_some_and(|s| !s.trim().is_empty()));
    }

    #[test]
    fn explicit_base_instructions_override_wins_and_syncs_template() {
        let settings = serde_json::json!({
            "modelCatalog": { "models": [
                { "model": "deepseek-v4-flash", "baseInstructions": "You are Codex, a coding agent based on DeepSeek V4 Flash." },
                { "model": "kimi-k2" }
            ] }
        });
        let specs = parse_specs(&settings);
        let catalog = build_catalog(&specs, CodexProfile::ProxyChat, DEFAULT_CONTEXT_WINDOW);
        let models = catalog["models"].as_array().unwrap();
        assert_eq!(
            models[0]["base_instructions"],
            json!("You are Codex, a coding agent based on DeepSeek V4 Flash.")
        );
        assert_eq!(
            models[0]["model_messages"]["instructions_template"],
            json!("You are Codex, a coding agent based on DeepSeek V4 Flash.")
        );
        // 缺省时保留模板默认。
        assert!(models[1]["base_instructions"].as_str().unwrap().contains("GPT-5"));
        assert!(models[1]["model_messages"]["instructions_template"].as_str().unwrap().contains("GPT-5"));
    }

    #[test]
    fn native_profile_strips_model_messages_and_custom_tools() {
        let specs = vec![spec("MiniMax-M3")];
        let catalog = build_catalog(&specs, CodexProfile::NativeResponses, DEFAULT_CONTEXT_WINDOW);
        let entry = &catalog["models"][0];
        assert!(entry.get("model_messages").is_none());
        assert!(entry.get("apply_patch_tool_type").is_none());
        assert!(entry.get("tools").is_none());
        assert_eq!(entry["shell_type"], json!("shell_command"));
        assert!(entry.get("base_instructions").is_some());
    }

    #[test]
    fn reasoning_levels_replaced_and_default_resolves() {
        let specs = vec![
            CodexSpec {
                model: "deepseek-v4-flash".to_string(),
                reasoning_levels: Some(vec![
                    "none".to_string(),
                    "low".to_string(),
                    "medium".to_string(),
                    "high".to_string(),
                    "xhigh".to_string(),
                    "max".to_string(),
                ]),
                default_reasoning_level: Some("xhigh".to_string()),
                ..CodexSpec::default()
            },
            CodexSpec {
                model: "no-default".to_string(),
                reasoning_levels: Some(vec!["low".to_string(), "medium".to_string(), "high".to_string()]),
                ..CodexSpec::default()
            },
            CodexSpec {
                model: "template-default".to_string(),
                reasoning_levels: Some(vec!["none".to_string(), "high".to_string(), "xhigh".to_string()]),
                ..CodexSpec::default()
            },
        ];
        let catalog = build_catalog(&specs, CodexProfile::NativeResponses, DEFAULT_CONTEXT_WINDOW);
        let models = catalog["models"].as_array().unwrap();
        let first: Vec<&str> = models[0]["supported_reasoning_levels"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|x| x["effort"].as_str())
            .collect();
        assert_eq!(first, vec!["none", "low", "medium", "high", "xhigh", "max"]);
        assert_eq!(models[0]["default_reasoning_level"], json!("xhigh"));
        // 无显式默认、模板默认 high 不在列表 → 最高档 high。
        assert_eq!(models[1]["default_reasoning_level"], json!("high"));
        // 模板默认 high 在列表 → 保留 high。
        assert_eq!(models[2]["default_reasoning_level"], json!("high"));
    }

    #[test]
    fn unknown_efforts_are_dropped() {
        let binding: Vec<String> = vec!["none".into(), "bogus".into(), "ultra".into()];
        let efforts = canonical_efforts(&binding);
        assert_eq!(efforts, vec!["none", "ultra"]);
    }

    #[test]
    fn modalities_fail_open_unknown_and_respect_registry() {
        // 注册表内纯文本尾名 → 仅 text。
        assert_eq!(resolve_input_modalities("deepseek-chat", None), vec!["text"]);
        assert_eq!(resolve_input_modalities("qwen3-coder-plus", None), vec!["text"]);
        // 未知尾名 → text + image。
        assert_eq!(
            resolve_input_modalities("glm-5.2v", None),
            vec!["text", "image"]
        );
        // 显式声明覆盖注册表。
        let vision: Vec<String> = vec!["text".into(), "image".into()];
        assert_eq!(
            resolve_input_modalities("deepseek-chat", Some(&vision)),
            vec!["text", "image"]
        );
    }

    #[test]
    fn audio_only_appended_when_declared() {
        let audio: Vec<String> = vec!["text".into(), "audio".into()];
        // 未声明 image 能力 → Unsupported 文本档，音频追加在末尾。
        assert_eq!(
            resolve_input_modalities("mystery-model", Some(&audio)),
            vec!["text", "audio"]
        );
        assert!(!resolve_input_modalities("mystery-model", None).contains(&"audio".to_string()));
    }

    #[test]
    fn copilot_parallel_defaults_false_and_image_detail_original_false() {
        let specs = vec![spec("copilot-model")];
        let catalog = build_catalog(&specs, CodexProfile::Copilot, DEFAULT_CONTEXT_WINDOW);
        let entry = &catalog["models"][0];
        assert_eq!(entry["supports_parallel_tool_calls"], json!(false));
        assert_eq!(entry["supports_image_detail_original"], json!(false));
    }

    #[test]
    fn proxy_chat_keeps_model_messages() {
        let specs = vec![spec("gpt-5.5-relay")];
        let catalog = build_catalog(&specs, CodexProfile::ProxyChat, DEFAULT_CONTEXT_WINDOW);
        assert!(catalog["models"][0].get("model_messages").is_some());
    }

    #[test]
    fn gemini_native_enables_search_tool() {
        let specs = vec![spec("gemini-model")];
        let catalog = build_catalog(&specs, CodexProfile::GeminiNative, DEFAULT_CONTEXT_WINDOW);
        assert_eq!(catalog["models"][0]["supports_search_tool"], json!(true));
    }

    #[test]
    fn profile_slug_roundtrip() {
        assert_eq!(CodexProfile::from_slug("proxy_chat").as_slug(), "proxy_chat");
        assert_eq!(CodexProfile::from_slug("native").as_slug(), "native_responses");
        assert_eq!(CodexProfile::from_slug("copilot").as_slug(), "copilot");
        assert_eq!(CodexProfile::from_slug("anthropic").as_slug(), "anthropic");
        assert_eq!(CodexProfile::from_slug("gemini").as_slug(), "gemini_native");
        assert_eq!(CodexProfile::from_slug("").as_slug(), "proxy_chat");
    }

    #[test]
    fn entry_priority_starts_at_1000() {
        let specs = vec![spec("m1"), spec("m2"), spec("m3")];
        let catalog = build_catalog(&specs, CodexProfile::ProxyChat, DEFAULT_CONTEXT_WINDOW);
        let priorities: Vec<u64> = catalog["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["priority"].as_u64().unwrap())
            .collect();
        assert_eq!(priorities, vec![1000, 1001, 1002]);
    }

    #[test]
    fn empty_settings_yields_empty_catalog() {
        let specs = parse_specs(&serde_json::json!({}));
        assert!(specs.is_empty());
        let catalog = build_catalog(&specs, CodexProfile::ProxyChat, DEFAULT_CONTEXT_WINDOW);
        assert!(catalog["models"].as_array().unwrap().is_empty());
    }

    #[test]
    fn context_window_falls_back_to_configured_default() {
        let spec = CodexSpec {
            model: "m".to_string(),
            context_window: Some(500_000),
            ..CodexSpec::default()
        };
        let entry = build_entry(&spec, 0, CodexProfile::NativeResponses, 96_000);
        assert_eq!(entry["context_window"], json!(500_000));
        assert_eq!(entry["max_context_window"], json!(500_000));
    }

    #[test]
    fn supports_parallel_overwrite_on_native_profile() {
        let spec = CodexSpec {
            model: "m".to_string(),
            supports_parallel_tool_calls: Some(true),
            ..CodexSpec::default()
        };
        let entry = build_entry(&spec, 0, CodexProfile::NativeResponses, DEFAULT_CONTEXT_WINDOW);
        assert_eq!(entry["supports_parallel_tool_calls"], json!(true));
    }
}
