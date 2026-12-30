//! 归一化卡片 → 各客户端原生方言片段投影（COMP-03 核心字段映射）。
//!
//! 字段路径 / 键名对齐固定 SHA 上游与本仓 `agent_wiring` 既有映射：
//! - cc-switch `*_config.rs`、`copilot_config.rs`、`qoder_models.rs`
//! - Magpie `internal/agents/` 对应客户端方言 fixture
//!
//! 本模块只产出托管片段（JSON / YAML / TOML 文本 / `.env` 行）；**不触碰文件系统**，
//! 预检、块外字节保留、symlink 安全写入由 `fusion_cfg_env` 与调用方事务层完成。

use serde_json::Value;
use toml_edit::DocumentMut;

use super::copilot::{self, CopilotCard};
use super::error::DialectError;
use super::model::{DialectFile, DialectSpec, WireModel, WireProvider, WritePolicy};
use super::ports;
use super::qoder;

/// 单个目标文件的托管片段。
#[derive(Debug, Clone)]
pub struct FileFragment {
    /// 目标文件规格。
    pub file: DialectFile,
    /// 片段体；`Skip` 表示该文件为只读边界，调用方不得写入。
    pub body: FragmentBody,
    /// 本文件写入语义。
    pub write_policy: WritePolicy,
}

/// 方言片段体档位。
#[derive(Debug, Clone)]
pub enum FragmentBody {
    /// JSON 托管对象 / 数组。
    Json(Value),
    /// YAML 托管 mapping。
    Yaml(serde_yaml::Value),
    /// 已渲染 TOML 文档文本（标记块内 upsert）。
    Toml(String),
    /// `.env` `KEY=VALUE` 行。
    Env(String),
    /// 只读 / 启动式：不写。
    Skip,
}

fn first_model(provider: &WireProvider) -> WireModel {
    provider
        .models
        .first()
        .cloned()
        .unwrap_or_else(|| WireModel {
            id: provider.model_hint(),
            name: String::new(),
            ..Default::default()
        })
}

impl WireProvider {
    /// 回退模型 id（空串时由方言层报错或留空）。
    fn model_hint(&self) -> String {
        self.models
            .iter()
            .find(|m| !m.id.is_empty())
            .map(|m| m.id.clone())
            .unwrap_or_default()
    }
}

/// 去掉 base_url 末尾的 `/v1` 段，得到 Anthropic 系客户端自拼端点用的根地址。
fn root_url(base_url: &str) -> String {
    let trimmed = base_url.trim_end_matches('/');
    match trimmed.strip_suffix("/v1") {
        Some(rest) => rest.to_string(),
        None => trimmed.to_string(),
    }
}

/// 线协议落档：`responses` 透传，其余默认 `chat`。
fn wire_api(provider: &WireProvider) -> &str {
    match provider.wire_api.as_deref() {
        Some("responses") => "responses",
        _ => "chat",
    }
}

fn model_name(model: &WireModel) -> String {
    if model.name.is_empty() {
        model.id.clone()
    } else {
        model.name.clone()
    }
}

// ---------------------------------------------------------------------------
// 各客户端投影
// ---------------------------------------------------------------------------

fn claude_fragment(provider: &WireProvider) -> Result<FileFragment, DialectError> {
    let model = first_model(provider);
    let env = serde_json::json!({
        "ANTHROPIC_BASE_URL": root_url(&provider.base_url),
        "ANTHROPIC_AUTH_TOKEN": provider.api_key,
        "ANTHROPIC_MODEL": model.id,
    });
    Ok(FileFragment {
        file: super::model::CLAUDE,
        body: FragmentBody::Json(env),
        write_policy: WritePolicy::AdditiveManagedBlock,
    })
}

fn codex_fragment(provider: &WireProvider) -> Result<FileFragment, DialectError> {
    let model = first_model(provider);
    let fields = serde_json::json!({
        "base_url": provider.base_url,
        "experimental_bearer_token": provider.api_key,
        "wire_api": wire_api(provider),
        "model": model.id,
    });
    let mut doc = DocumentMut::new();
    ports::upsert_toml_table(&mut doc, "model_providers", &provider.id, &fields)?;
    Ok(FileFragment {
        file: super::model::CODEX_CONFIG,
        body: FragmentBody::Toml(ports::render_toml(&doc)?),
        write_policy: WritePolicy::AdditiveManagedBlock,
    })
}

fn gemini_fragment(provider: &WireProvider) -> Result<Vec<FileFragment>, DialectError> {
    let model = first_model(provider);
    let env_lines = ports::render_env_lines(&std::collections::BTreeMap::from([
        ("GOOGLE_GEMINI_BASE_URL".to_string(), provider.base_url.clone()),
        ("GEMINI_API_KEY".to_string(), provider.api_key.clone()),
    ]));
    let settings = serde_json::json!({
        "model": { "name": model.id },
        "security": { "auth": { "selectedType": "gemini-api-key" } },
    });
    Ok(vec![
        FileFragment {
            file: super::model::GEMINI_ENV,
            body: FragmentBody::Env(env_lines),
            write_policy: WritePolicy::AdditiveManagedBlock,
        },
        FileFragment {
            file: super::model::GEMINI_SETTINGS,
            body: FragmentBody::Json(settings),
            write_policy: WritePolicy::AdditiveRootMerge,
        },
    ])
}

fn pi_fragment(provider: &WireProvider) -> Result<FileFragment, DialectError> {
    let models: Vec<Value> = provider
        .models
        .iter()
        .map(|m| {
            serde_json::json!({
                "id": m.id,
                "name": model_name(m),
                "reasoning": m.reasoning.clone().unwrap_or(Value::Bool(true)),
            })
        })
        .collect();
    let mut record = serde_json::json!({
        "name": provider.display_name_or_id(),
        "baseUrl": provider.base_url,
        "api": "openai-completions",
        "apiKey": provider.api_key,
        "compat": { "sendSessionAffinityHeaders": true },
        "models": models,
    });
    if let Some(script) = &provider.usage_script {
        record["usageScript"] = serde_json::to_value(script).map_err(|e| DialectError::shape(e.to_string()))?;
    }
    let managed = serde_json::json!({ provider.id.clone(): record });
    Ok(FileFragment {
        file: super::model::PI_MODELS,
        body: FragmentBody::Json(managed),
        write_policy: WritePolicy::AccumulateObject,
    })
}

fn mcode_fragment(provider: &WireProvider) -> Result<FileFragment, DialectError> {
    let model = first_model(provider);
    let models_map = serde_json::Map::from_iter([(
        model.id.clone(),
        serde_json::json!({ "name": model_name(&model) }),
    )]);
    let record = serde_json::json!({
        "name": provider.display_name_or_id(),
        "kind": "custom",
        "enabled": true,
        "api": "anthropic-messages",
        "options": {
            "apiKey": provider.api_key,
            "baseURL": provider.base_url,
            "authMode": "api-key",
            "headers": { "User-Agent": "minimax-code" },
        },
        "models": Value::Object(models_map),
    });
    let managed = serde_yaml::to_value(serde_json::json!({ provider.id.clone(): record }))
        .map_err(|e| DialectError::shape(e.to_string()))?;
    Ok(FileFragment {
        file: super::model::MCODE_CONFIG,
        body: FragmentBody::Yaml(managed),
        write_policy: WritePolicy::AccumulateObject,
    })
}

fn kimi_fragment(provider: &WireProvider) -> Result<FileFragment, DialectError> {
    let fields = serde_json::json!({
        "type": "kimi",
        "base_url": provider.base_url,
        "api_key": provider.api_key,
    });
    let mut doc = DocumentMut::new();
    ports::upsert_toml_table(&mut doc, "providers", &provider.id, &fields)?;
    Ok(FileFragment {
        file: super::model::KIMI_CONFIG,
        body: FragmentBody::Toml(ports::render_toml(&doc)?),
        write_policy: WritePolicy::AdditiveManagedBlock,
    })
}

fn dsh_fragments(provider: &WireProvider) -> Result<Vec<FileFragment>, DialectError> {
    // DSH 专用三件联动在本仓 `agent_wiring/dsh.rs` 独立分派；本方言层给出共享 provider 记录，
    // 其余 profile / refs / .env 联动由专用分支消费。
    let model = first_model(provider);
    let record = serde_json::json!({
        "id": provider.id,
        "name": provider.display_name_or_id(),
        "baseUrl": provider.base_url,
        "apiKey": provider.api_key,
        "models": [{ "id": model.id, "name": model_name(&model) }],
    });
    let managed = serde_yaml::to_value(serde_json::json!({ provider.id.clone(): record }))
        .map_err(|e| DialectError::shape(e.to_string()))?;
    Ok(vec![
        FileFragment {
            file: super::model::DSH_PATCH,
            body: FragmentBody::Yaml(managed),
            write_policy: WritePolicy::AccumulateObject,
        },
        FileFragment {
            file: super::model::DSH_CREDENTIALS,
            body: FragmentBody::Skip,
            write_policy: WritePolicy::Extra,
        },
        FileFragment {
            file: super::model::DSH_ENV,
            body: FragmentBody::Skip,
            write_policy: WritePolicy::Extra,
        },
    ])
}

fn agy_fragment(provider: &WireProvider) -> Result<FileFragment, DialectError> {
    let model = first_model(provider);
    let root = serde_json::json!({
        "gateway": {
            "enabled": true,
            "url": provider.base_url,
            "apiKey": provider.api_key,
            "wireProtocol": "openai",
        },
        "models": { "defaultModelId": model.id },
    });
    Ok(FileFragment {
        file: super::model::AGY_CONFIG,
        body: FragmentBody::Json(root),
        write_policy: WritePolicy::AdditiveRootMerge,
    })
}

fn omp_fragment(provider: &WireProvider) -> Result<FileFragment, DialectError> {
    let models: Vec<Value> = provider
        .models
        .iter()
        .map(|m| {
            serde_json::json!({
                "id": m.id,
                "name": model_name(m),
                "api": "openai-completions",
                "baseUrl": provider.base_url,
            })
        })
        .collect();
    let record = serde_json::json!({
        "baseUrl": provider.base_url,
        "api": "openai-completions",
        "apiKey": provider.api_key,
        "models": models,
    });
    let managed = serde_yaml::to_value(serde_json::json!({ provider.id.clone(): record }))
        .map_err(|e| DialectError::shape(e.to_string()))?;
    Ok(FileFragment {
        file: super::model::OMP_MODELS,
        body: FragmentBody::Yaml(managed),
        write_policy: WritePolicy::AccumulateObject,
    })
}

fn copilot_fragments(provider: &WireProvider) -> Result<Vec<FileFragment>, DialectError> {
    let card = CopilotCard {
        id: provider.id.clone(),
        official: provider
            .extra
            .get("official")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        provider: Some(serde_json::json!({
            "type": provider.protocol.clone().unwrap_or_else(|| "openai".into()),
            "baseUrl": provider.base_url,
            "apiKey": provider.api_key,
        })),
        models: provider
            .models
            .iter()
            .map(|m| {
                serde_json::json!({
                    "id": m.id,
                    "name": model_name(m),
                })
            })
            .collect(),
        reasoning_effort: provider.reasoning_effort.clone(),
    };
    let plan = copilot::plan(&card)?;
    let mut files = Vec::new();
    if plan.write_providers {
        let mut doc = serde_json::json!({ "providers": [], "models": [] });
        if let Some(entry) = plan.provider_entry {
            ports::upsert_json_array(&mut doc, "providers", &[entry], copilot::provider_identity)?;
        }
        if !plan.model_entries.is_empty() {
            ports::upsert_json_array(&mut doc, "models", &plan.model_entries, copilot::model_identity)?;
        }
        files.push(FileFragment {
            file: super::model::COPILOT_PROVIDERS,
            body: FragmentBody::Json(doc),
            write_policy: WritePolicy::AccumulateArray,
        });
    } else {
        files.push(FileFragment {
            file: super::model::COPILOT_PROVIDERS,
            body: FragmentBody::Skip,
            write_policy: WritePolicy::LauncherOnly,
        });
    }
    // settings.json / mcp-config.json 由启动式 / 附加联动消费，本层不投影正文。
    files.push(FileFragment {
        file: super::model::COPILOT_SETTINGS,
        body: FragmentBody::Skip,
        write_policy: WritePolicy::Extra,
    });
    files.push(FileFragment {
        file: super::model::COPILOT_MCP,
        body: FragmentBody::Skip,
        write_policy: WritePolicy::Extra,
    });
    Ok(files)
}

fn codebuddy_fragment(provider: &WireProvider) -> Result<FileFragment, DialectError> {
    let endpoint = format!("{}/chat/completions", provider.base_url.trim_end_matches('/'));
    let entries: Vec<Value> = provider
        .models
        .iter()
        .map(|m| {
            serde_json::json!({
                "id": m.id,
                "name": "buddy-switch",
                "vendor": "buddy-switch",
                "apiKey": provider.api_key,
                "url": endpoint,
                "supportsToolCall": true,
            })
        })
        .collect();
    Ok(FileFragment {
        file: super::model::CODEBUDDY_MODELS,
        body: FragmentBody::Json(Value::Array(entries)),
        write_policy: WritePolicy::AccumulateArray,
    })
}

fn zcode_fragment(provider: &WireProvider) -> Result<FileFragment, DialectError> {
    let model = first_model(provider);
    let api_type = match wire_api(provider) {
        "responses" => "openai-responses",
        _ => "openai-chat-completions",
    };
    let managed = serde_json::json!({
        "providerRule": {
            "providerId": "buddy-switch",
            "providerName": "buddy-switch",
            "enabled": true,
            "config": {
                "group": "standard-personal",
                "access": { "type": "api-key", "apiKey": provider.api_key },
                "api": { "type": api_type, "baseUrl": provider.base_url },
                "personalModelIds": [model.id.clone()],
                "modelOrder": [model.id.clone()],
            },
        },
        "modelRule": {
            "providerId": "buddy-switch",
            "modelId": model.id,
            "config": { "properties": { "inputFormat": { "supportsImage": false } } },
        },
    });
    Ok(FileFragment {
        file: super::model::ZCODE_PROVIDER,
        body: FragmentBody::Json(managed),
        write_policy: WritePolicy::AdditiveManagedBlock,
    })
}

fn qoder_fragment(provider: &WireProvider) -> Result<FileFragment, DialectError> {
    let model = first_model(provider);
    let record = serde_json::json!({
        "type": provider.extra.get("type").and_then(Value::as_str).unwrap_or("openai-compatible"),
        "protocol": provider.protocol.clone().unwrap_or_else(|| "openai".into()),
        "authType": provider.extra.get("authType").and_then(Value::as_str).unwrap_or("api-key"),
        "baseUrl": provider.base_url,
        "apiKey": provider.api_key,
        "models": [{ "model": model.id }],
    });
    qoder::validate_provider(&provider.id, &record)?;
    let managed = serde_json::json!({ provider.id.clone(): record });
    Ok(FileFragment {
        file: super::model::QODER_SETTINGS,
        body: FragmentBody::Json(managed),
        write_policy: WritePolicy::AccumulateObject,
    })
}

impl WireProvider {
    fn display_name_or_id(&self) -> String {
        if self.display_name.is_empty() {
            self.id.clone()
        } else {
            self.display_name.clone()
        }
    }
}

/// 按客户端方言产出全部目标文件片段。
///
/// 只读边界文件返回 [`FragmentBody::Skip`]；调用方不得对其写入。
pub fn build_targets(
    client_id: &str,
    provider: &WireProvider,
) -> Result<Vec<FileFragment>, DialectError> {
    let spec = super::model::spec_for(client_id)?;
    let mut fragments = match client_id {
        "claude" => vec![claude_fragment(provider)?],
        "codex" => vec![codex_fragment(provider)?],
        "gemini" => gemini_fragment(provider)?,
        "pi" => vec![pi_fragment(provider)?],
        "mcode" => vec![mcode_fragment(provider)?],
        "kimi" => vec![kimi_fragment(provider)?],
        "dsh" => dsh_fragments(provider)?,
        "agy" => vec![agy_fragment(provider)?],
        "omp" => vec![omp_fragment(provider)?],
        "copilot" => copilot_fragments(provider)?,
        "codebuddy" => vec![codebuddy_fragment(provider)?],
        "zcode" => vec![zcode_fragment(provider)?],
        "qoder" => vec![qoder_fragment(provider)?],
        other => return Err(DialectError::unsupported(format!("未接入的客户端方言：{other}"))),
    };

    // 把规格表中尚未产出片段的文件（只读边界 / 本层不投影正文的附加联动）补齐为 Skip，
    // 保证调用方枚举完整；只读文件绝不允许被写盘。
    for file in spec.files {
        if !fragments.iter().any(|f| f.file.rel == file.rel) {
            fragments.push(FileFragment {
                file: *file,
                body: FragmentBody::Skip,
                write_policy: spec.write_policy,
            });
        }
    }
    Ok(fragments)
}

/// 某方言的文件规格（测试 / 报告用）。
pub fn spec_files(spec: &DialectSpec) -> &'static [DialectFile] {
    spec.files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_provider() -> WireProvider {
        WireProvider {
            id: "buddy-switch".into(),
            display_name: "Buddy Switch".into(),
            base_url: "https://api.example.com/v1".into(),
            api_key: "sk-uni-secret".into(),
            models: vec![WireModel {
                id: "m1".into(),
                name: "M1".into(),
                ..Default::default()
            }],
            wire_api: Some("chat".into()),
            protocol: None,
            headers: Default::default(),
            usage_script: None,
            reasoning_effort: None,
            extra: Default::default(),
        }
    }

    #[test]
    fn every_registered_client_produces_fragments() {
        for spec in super::super::model::all_specs() {
            let fragments = build_targets(spec.client_id, &sample_provider()).unwrap();
            assert!(!fragments.is_empty(), "{} 无片段", spec.client_id);
            // 每个规格文件都有对应片段（含 Skip）。
            assert_eq!(fragments.len(), spec.files.len(), "{} 文件数不一致", spec.client_id);
        }
    }

    #[test]
    fn unknown_client_rejected() {
        assert!(build_targets("does-not-exist", &sample_provider()).is_err());
    }

    #[test]
    fn claude_env_block_maps_root_url_and_token() {
        let frag = &build_targets("claude", &sample_provider()).unwrap()[0];
        let env = match &frag.body {
            FragmentBody::Json(v) => v,
            _ => panic!("claude 应为 JSON"),
        };
        assert_eq!(env["ANTHROPIC_BASE_URL"], "https://api.example.com");
        assert_eq!(env["ANTHROPIC_AUTH_TOKEN"], "sk-uni-secret");
        assert_eq!(env["ANTHROPIC_MODEL"], "m1");
    }

    #[test]
    fn codex_toml_table_upsert_fields() {
        let frag = &build_targets("codex", &sample_provider()).unwrap()[0];
        let text = match &frag.body {
            FragmentBody::Toml(t) => t.as_str(),
            _ => panic!("codex 应为 TOML"),
        };
        assert!(text.contains("[model_providers.buddy-switch]"));
        assert!(text.contains("base_url = \"https://api.example.com/v1\""));
        assert!(text.contains("experimental_bearer_token = \"sk-uni-secret\""));
        assert!(text.contains("wire_api = \"chat\""));
    }

    #[test]
    fn gemini_emits_env_and_settings_root_merge() {
        let files = build_targets("gemini", &sample_provider()).unwrap();
        let env = match &files[0].body {
            FragmentBody::Env(s) => s.as_str(),
            _ => panic!("gemini 主文件应为 env"),
        };
        assert!(env.contains("GOOGLE_GEMINI_BASE_URL=https://api.example.com/v1"));
        assert!(env.contains("GEMINI_API_KEY=sk-uni-secret"));
        let settings = match &files[1].body {
            FragmentBody::Json(v) => v,
            _ => panic!("gemini 附加文件应为 JSON"),
        };
        assert_eq!(settings["model"]["name"], "m1");
    }

    #[test]
    fn pi_provider_carries_usage_script_when_present() {
        let mut p = sample_provider();
        p.usage_script = Some(super::super::model::UsageScript {
            enabled: true,
            language: "js".into(),
            code: "return 1".into(),
            timeout: Some(10),
            api_key: None,
            base_url: None,
            access_token: None,
            user_id: None,
        });
        let frag = &build_targets("pi", &p).unwrap()[0];
        let record = match &frag.body {
            FragmentBody::Json(v) => &v["buddy-switch"],
            _ => panic!("pi 应为 JSON"),
        };
        assert_eq!(record["usageScript"]["enabled"], true);
        assert_eq!(record["usageScript"]["language"], "js");
    }

    #[test]
    fn mcode_yaml_custom_provider_structure() {
        let files = build_targets("mcode", &sample_provider()).unwrap();
        let value = match &files[0].body {
            FragmentBody::Yaml(v) => v,
            _ => panic!("mcode 应为 YAML"),
        };
        let record = &value["buddy-switch"];
        assert_eq!(record["kind"], "custom");
        assert_eq!(record["options"]["authMode"], "api-key");
        assert!(record["models"].is_mapping());
    }

    #[test]
    fn kimi_toml_provider_fields() {
        let frag = &build_targets("kimi", &sample_provider()).unwrap()[0];
        let text = match &frag.body {
            FragmentBody::Toml(t) => t.as_str(),
            _ => panic!("kimi 应为 TOML"),
        };
        assert!(text.contains("[providers.buddy-switch]"));
        assert!(text.contains("type = \"kimi\""));
        assert!(text.contains("api_key = \"sk-uni-secret\""));
    }

    #[test]
    fn agy_root_merge_gateway_and_models() {
        let frag = &build_targets("agy", &sample_provider()).unwrap()[0];
        let root = match &frag.body {
            FragmentBody::Json(v) => v,
            _ => panic!("agy 应为 JSON"),
        };
        assert_eq!(root["gateway"]["url"], "https://api.example.com/v1");
        assert_eq!(root["models"]["defaultModelId"], "m1");
    }

    #[test]
    fn omp_yaml_provider_models_array() {
        let frag = &build_targets("omp", &sample_provider()).unwrap()[0];
        let value = match &frag.body {
            FragmentBody::Yaml(v) => v,
            _ => panic!("omp 应为 YAML"),
        };
        let record = &value["buddy-switch"];
        assert!(record["models"].is_sequence());
        assert_eq!(record["models"][0]["id"], "m1");
    }

    #[test]
    fn copilot_official_card_skips_providers_file() {
        let mut p = sample_provider();
        p.extra.insert("official".into(), Value::Bool(true));
        let files = build_targets("copilot", &p).unwrap();
        assert!(matches!(files[0].body, FragmentBody::Skip));
        assert_eq!(files[0].write_policy, WritePolicy::LauncherOnly);
    }

    #[test]
    fn copilot_byok_providers_array_entry() {
        let files = build_targets("copilot", &sample_provider()).unwrap();
        let doc = match &files[0].body {
            FragmentBody::Json(v) => v,
            _ => panic!("copilot 应为 JSON"),
        };
        assert_eq!(doc["providers"][0]["name"], "buddy-switch");
        assert_eq!(doc["models"][0]["provider"], "buddy-switch");
    }

    #[test]
    fn codebuddy_strict_json_array_entries() {
        let frag = &build_targets("codebuddy", &sample_provider()).unwrap()[0];
        let entries = match &frag.body {
            FragmentBody::Json(Value::Array(v)) => v,
            _ => panic!("codebuddy 应为数组"),
        };
        assert_eq!(entries[0]["url"], "https://api.example.com/v1/chat/completions");
        assert_eq!(entries[0]["vendor"], "buddy-switch");
    }

    #[test]
    fn zcode_personal_rule_structure() {
        let frag = &build_targets("zcode", &sample_provider()).unwrap()[0];
        let rule = match &frag.body {
            FragmentBody::Json(v) => v,
            _ => panic!("zcode 应为 JSON"),
        };
        assert_eq!(rule["providerRule"]["config"]["api"]["type"], "openai-chat-completions");
        assert_eq!(rule["modelRule"]["modelId"], "m1");
    }

    #[test]
    fn qoder_provider_record_validated_and_preserved() {
        let frag = &build_targets("qoder", &sample_provider()).unwrap()[0];
        let record = match &frag.body {
            FragmentBody::Json(v) => &v["buddy-switch"],
            _ => panic!("qoder 应为 JSON"),
        };
        assert_eq!(record["protocol"], "openai");
        assert_eq!(record["authType"], "api-key");
        assert_eq!(record["models"][0]["model"], "m1");
    }

    #[test]
    fn read_only_files_marked_skip() {
        for client in ["kimi", "zcode", "agy", "claude"] {
            let files = build_targets(client, &sample_provider()).unwrap();
            for f in files {
                if f.file.role == super::super::model::FileRole::ReadOnly {
                    assert!(matches!(f.body, FragmentBody::Skip), "{client} 只读文件未标记 Skip");
                }
            }
        }
    }

    #[test]
    fn secret_not_in_fragment_errors() {
        let mut p = sample_provider();
        p.base_url = "not-a-url".into();
        let err = build_targets("qoder", &p).unwrap_err();
        assert!(!err.message.contains("sk-uni-secret"));
    }

    #[test]
    fn gemini_multi_file_share_same_model_and_base_url() {
        let files = build_targets("gemini", &sample_provider()).unwrap();
        let env = match &files[0].body {
            FragmentBody::Env(s) => s.as_str(),
            _ => panic!("gemini 主文件应为 env"),
        };
        let settings = match &files[1].body {
            FragmentBody::Json(v) => v,
            _ => panic!("gemini 附加文件应为 JSON"),
        };
        assert!(env.contains("GOOGLE_GEMINI_BASE_URL=https://api.example.com/v1"));
        assert_eq!(settings["model"]["name"], "m1");
    }

    #[test]
    fn dsh_emits_profile_patch_and_linked_skip_targets() {
        let files = build_targets("dsh", &sample_provider()).unwrap();
        assert_eq!(files.len(), 3);
        assert!(matches!(files[0].body, FragmentBody::Yaml(_)));
        assert!(matches!(files[1].body, FragmentBody::Skip));
        assert!(matches!(files[2].body, FragmentBody::Skip));
    }

    #[test]
    fn copilot_emits_providers_plus_settings_and_mcp_targets() {
        let files = build_targets("copilot", &sample_provider()).unwrap();
        assert_eq!(files.len(), 3);
        assert!(matches!(files[0].body, FragmentBody::Json(_)));
        assert!(matches!(files[1].body, FragmentBody::Skip));
        assert!(matches!(files[2].body, FragmentBody::Skip));
    }

    #[test]
    fn qoder_preserves_existing_user_fields_through_round_trip() {
        let provider = sample_provider();
        let files = build_targets("qoder", &provider).unwrap();
        let managed = match &files[0].body {
            FragmentBody::Json(v) => v,
            _ => panic!("qoder 应为 JSON"),
        };
        let existing = serde_json::json!({
            "privacy": { "usageStatisticsEnabled": false },
            "providers": {},
        });
        let mut merged = existing.clone();
        ports::merge_json_block_object(&mut merged, "providers", managed.clone()).unwrap();
        assert_eq!(merged["privacy"]["usageStatisticsEnabled"], false);
        assert_eq!(merged["providers"]["buddy-switch"]["baseUrl"], "https://api.example.com/v1");
    }
}
