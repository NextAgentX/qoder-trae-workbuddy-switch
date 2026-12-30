//! 20 个 AppType 的 FieldSpec Schema 注册表。
//!
//! 每个应用的字段集对齐上游专属表单 / 配置文件：共享字段（名称、地址、凭据、请求头、
//! 模型列表、自定义 UA、上游流式、思考档位）来自 `field_spec` 预设；应用专属字段在
//! 本注册表内按上游配置键补全。注册表只产出后端 Schema，不挂载前端页面或 HTTP 路由。

use serde_json::{json, Value};

use super::app_type::AppType;
use super::error::SchemaError;
use super::field_spec::{
    account_id_field, api_key_field, base_url_field, default_model_field, env_vars_field,
    models_field, name_field, notes_field, reasoning_effort_field, request_headers_field,
    upstream_stream_mode_field, website_url_field, access_token_field, custom_user_agent_field,
    FieldCondition, FieldKind, FieldSpec, FieldValidation, ProviderSchema,
};

/// 构造单个应用的完整 Schema。
pub fn build_schema(app: AppType) -> ProviderSchema {
    let spec = app.spec();
    let mut fields = vec![name_field(), website_url_field(), notes_field()];
    let mut notes: Option<String> = None;

    match app {
        AppType::Claude => {
            fields.extend([
                base_url_field(false),
                api_key_field(),
                custom_user_agent_field(),
                upstream_stream_mode_field(),
                reasoning_effort_field(),
                request_headers_field(),
                models_field(),
            ]);
        }
        AppType::ClaudeDesktop => {
            fields.extend([
                base_url_field(false),
                api_key_field(),
                custom_user_agent_field(),
                reasoning_effort_field(),
                request_headers_field(),
                models_field(),
            ]);
            notes = Some("桌面端应用：改写配置后需重启客户端生效；路由经同一转发服务。".to_string());
        }
        AppType::Codex => {
            fields.extend([
                base_url_field(false),
                api_key_field(),
                access_token_field(),
                custom_user_agent_field(),
                upstream_stream_mode_field(),
                request_headers_field(),
                models_field(),
            ]);
        }
        AppType::Gemini => {
            fields.extend([base_url_field(false), api_key_field(), models_field()]);
            notes = Some("Google Generative AI 协议；模型列表默认每页 1000 条（pageSize=1000）。".to_string());
        }
        AppType::GrokBuild => {
            fields.extend([
                base_url_field(false),
                api_key_field(),
                request_headers_field(),
                models_field(),
            ]);
        }
        AppType::OpenCode => {
            fields.extend([base_url_field(false), api_key_field(), env_vars_field(), models_field()]);
        }
        AppType::OpenClaw => {
            fields.extend([
                base_url_field(false),
                api_key_field(),
                provider_api_field(),
                models_field(),
            ]);
        }
        AppType::Hermes => {
            fields.extend([base_url_field(false), api_key_field(), env_vars_field(), models_field()]);
        }
        AppType::Pi => {
            fields.extend([base_url_field(false), api_key_field(), models_field()]);
        }
        AppType::Mcode => {
            fields.extend([base_url_field(true), api_key_field(), models_field()]);
        }
        AppType::Kimi => {
            fields.extend([
                provider_type_field(vec!["openai".to_string(), "kimi".to_string()]),
                base_url_field(false),
                api_key_field(),
                api_key_env_field(),
                default_model_field(),
                models_field(),
            ]);
            notes = Some("apiKey 与 apiKeyEnv 二选一；OAuth 订阅账号走 accessToken 链路。".to_string());
        }
        AppType::Dsh => {
            fields.extend([base_url_field(false), api_key_field(), models_field()]);
        }
        AppType::Agy => {
            fields.extend([
                base_url_field(false),
                api_key_field(),
                request_headers_field(),
                models_field(),
            ]);
        }
        AppType::Omp => {
            fields.extend([base_url_field(false), api_key_field(), models_field()]);
        }
        AppType::Copilot => {
            fields.extend([
                access_token_field(),
                account_id_field(),
                model_field(),
                copilot_reasoning_field(),
            ]);
            notes = Some("GitHub Copilot CLI：官方登录卡为启动式；自带模型卡累加式写入 providers.json。".to_string());
        }
        AppType::WorkBuddy => {
            fields.extend([base_url_field(false), api_key_field(), models_field()]);
        }
        AppType::Codebuddy => {
            fields.extend([account_id_field(), access_token_field(), model_field()]);
        }
        AppType::ZCode => {
            fields.extend([
                base_url_field(false),
                api_key_field(),
                api_type_field(),
                models_field(),
            ]);
        }
        AppType::Qoder => {
            fields.extend([base_url_field(false), api_key_field(), account_id_field(), models_field()]);
        }
        AppType::StepCode => {
            fields.extend([base_url_field(false), api_key_field(), default_model_field(), models_field()]);
        }
    }

    ProviderSchema {
        app_type: spec.id.to_string(),
        display_name: app.display_name().to_string(),
        spec: Some(spec),
        fields,
        notes,
    }
}

/// 全部 20 个 Schema（按 `AppType::ALL` 顺序）。
pub fn all_schemas() -> Vec<ProviderSchema> {
    AppType::iter_all().map(build_schema).collect()
}

/// 按 AppType 取 Schema。
pub fn schema_for(app: AppType) -> ProviderSchema {
    build_schema(app)
}

/// 按标识（含别名）取 Schema。
pub fn schema_for_str(s: &str) -> Result<ProviderSchema, SchemaError> {
    let app = AppType::from_str(s)?;
    Ok(build_schema(app))
}

/// 序列化成脱敏 Schema 描述 JSON（secret 字段已带 `secret: true`，默认值不含真实密钥）。
pub fn describe(app: AppType) -> Result<Value, SchemaError> {
    let schema = build_schema(app);
    serde_json::to_value(&schema).map_err(|e| SchemaError::Persistence(e.to_string()))
}

// ---- 应用专属字段 ----

/// 供应商标识 / 协议类型（Kimi：openai / kimi）。
fn provider_type_field(choices: Vec<String>) -> FieldSpec {
    let mut f = FieldSpec::new("providerType", "供应商标识", FieldKind::Enum);
    f.group = Some("凭据".into());
    f.choices = Some(choices);
    f
}

/// OpenClaw 供应商 API 类型（上游 `OpenClawProviderConfig.api`）。
fn provider_api_field() -> FieldSpec {
    let mut f = FieldSpec::new("providerApi", "API 类型", FieldKind::String);
    f.group = Some("路由".into());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(64),
        ..Default::default()
    };
    f
}

/// 环境变量名（仅当 apiKey 为空时显示：与 apiKey 二选一）。
fn api_key_env_field() -> FieldSpec {
    let mut f = FieldSpec::new("apiKeyEnv", "API Key 环境变量名", FieldKind::String);
    f.group = Some("凭据".into());
    f.condition = Some(FieldCondition {
        depends_on: "apiKey".to_string(),
        equals: None,
        not_empty: false,
        empty: true,
    });
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(256),
        ..Default::default()
    };
    f
}

/// ZCode 接入 API 形态（上游内置模板：anthropic / paas）。
fn api_type_field() -> FieldSpec {
    let mut f = FieldSpec::new("apiType", "API 形态", FieldKind::Enum);
    f.group = Some("路由".into());
    f.choices = Some(vec!["anthropic".to_string(), "paas".to_string()]);
    f
}

/// Copilot 模型名（上游 env `COPILOT_MODEL` / settings `model`）。
fn model_field() -> FieldSpec {
    let mut f = FieldSpec::new("model", "模型", FieldKind::String);
    f.group = Some("模型".into());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(256),
        ..Default::default()
    };
    f
}

/// Copilot 思考档位（上游 `copilot_config.rs:64` 候选：none/minimal/low/medium/high/xhigh/max）。
fn copilot_reasoning_field() -> FieldSpec {
    let mut f = FieldSpec::new("reasoningEffort", "思考档位", FieldKind::Enum);
    f.group = Some("高级".into());
    f.choices = Some(vec![
        "none".to_string(),
        "minimal".to_string(),
        "low".to_string(),
        "medium".to_string(),
        "high".to_string(),
        "xhigh".to_string(),
        "max".to_string(),
    ]);
    f
}

/// 注册表自检：20 个 Schema 齐全、字段键不重复、secret 默认值安全、枚举候选项齐备。
pub fn registry_self_check() -> Result<(), SchemaError> {
    let schemas = all_schemas();
    if schemas.len() != 20 {
        return Err(SchemaError::GuardLimit(format!(
            "Schema 数量应为 20，实际 {}",
            schemas.len()
        )));
    }
    for schema in &schemas {
        let mut seen: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
        for field in &schema.fields {
            if !seen.insert(field.key.as_str()) {
                return Err(SchemaError::InvalidFieldSpec {
                    key: field.key.clone(),
                    reason: format!("{} 内字段键重复", schema.app_type),
                });
            }
            if field.kind == FieldKind::Enum && field.choices.is_none() {
                return Err(SchemaError::InvalidFieldSpec {
                    key: field.key.clone(),
                    reason: "枚举字段缺少候选项".to_string(),
                });
            }
            if !super::validation::secret_default_is_safe(field) {
                return Err(SchemaError::InvalidFieldSpec {
                    key: field.key.clone(),
                    reason: "secret 字段默认值携带真实密钥".to_string(),
                });
            }
        }
    }
    Ok(())
}

/// 生成一份全量 Schema 描述 JSON（供宿主 / 前端初始化表单使用）。
pub fn describe_all() -> Value {
    json!(all_schemas())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fusion_provider_schema::validation::schema_secret_defaults_safe;

    #[test]
    fn registry_self_check_passes() {
        registry_self_check().expect("注册表自检应通过");
    }

    #[test]
    fn all_schemas_count_is_20() {
        assert_eq!(all_schemas().len(), 20);
    }

    #[test]
    fn every_schema_has_base_fields() {
        for schema in all_schemas() {
            let idx = schema.field_index();
            assert!(idx.contains_key("name"), "{} 缺少 name 字段", schema.app_type);
            assert!(idx.contains_key("websiteUrl"), "{} 缺少 websiteUrl 字段", schema.app_type);
            assert!(idx.contains_key("notes"), "{} 缺少 notes 字段", schema.app_type);
            let name = idx["name"];
            assert!(name.required);
        }
    }

    #[test]
    fn every_secret_field_is_marked_and_default_safe() {
        for schema in all_schemas() {
            assert!(schema_secret_defaults_safe(&schema), "{} secret 默认值不安全", schema.app_type);
            for field in &schema.fields {
                if field.kind == FieldKind::Secret {
                    assert!(field.secret, "{} 的 {} 未标记 secret", schema.app_type, field.key);
                }
            }
        }
    }

    #[test]
    fn describe_all_is_array_of_20() {
        let all = describe_all();
        let arr = all.as_array().expect("应为数组");
        assert_eq!(arr.len(), 20);
    }

    #[test]
    fn schema_for_str_resolves_alias() {
        let schema = schema_for_str("claude-desktop").expect("别名应可解析");
        assert_eq!(schema.app_type, "claude-desktop");
        assert!(schema_for_str("antigravity").is_ok());
    }

    #[test]
    fn schema_for_str_unknown_errors() {
        assert!(schema_for_str("nope").is_err());
    }

    #[test]
    fn describe_serializes_to_json_object() {
        let v = describe(AppType::Codex).expect("序列化应成功");
        assert_eq!(v["app_type"], json!("codex"));
        assert!(v["fields"].is_array());
    }

    fn check_schema(app: AppType, id: &str) {
        let schema = build_schema(app);
        assert_eq!(schema.app_type, id);
        assert!(!schema.display_name.is_empty());
        assert!(!schema.fields.is_empty());
        for field in &schema.fields {
            if field.kind == FieldKind::Enum {
                assert!(field.choices.is_some(), "{id} 枚举 {} 缺少候选", field.key);
            }
        }
        serde_json::to_value(&schema).expect("Schema 应可序列化");
    }

    #[test]
    fn schema_claude() { check_schema(AppType::Claude, "claude"); }
    #[test]
    fn schema_claude_desktop() { check_schema(AppType::ClaudeDesktop, "claude-desktop"); }
    #[test]
    fn schema_codex() { check_schema(AppType::Codex, "codex"); }
    #[test]
    fn schema_gemini() { check_schema(AppType::Gemini, "gemini"); }
    #[test]
    fn schema_grokbuild() { check_schema(AppType::GrokBuild, "grokbuild"); }
    #[test]
    fn schema_opencode() { check_schema(AppType::OpenCode, "opencode"); }
    #[test]
    fn schema_openclaw() { check_schema(AppType::OpenClaw, "openclaw"); }
    #[test]
    fn schema_hermes() { check_schema(AppType::Hermes, "hermes"); }
    #[test]
    fn schema_pi() { check_schema(AppType::Pi, "pi"); }
    #[test]
    fn schema_mcode() { check_schema(AppType::Mcode, "mcode"); }
    #[test]
    fn schema_kimi() { check_schema(AppType::Kimi, "kimi"); }
    #[test]
    fn schema_dsh() { check_schema(AppType::Dsh, "dsh"); }
    #[test]
    fn schema_agy() { check_schema(AppType::Agy, "agy"); }
    #[test]
    fn schema_omp() { check_schema(AppType::Omp, "omp"); }
    #[test]
    fn schema_copilot() { check_schema(AppType::Copilot, "copilot"); }
    #[test]
    fn schema_workbuddy() { check_schema(AppType::WorkBuddy, "workbuddy"); }
    #[test]
    fn schema_codebuddy() { check_schema(AppType::Codebuddy, "codebuddy"); }
    #[test]
    fn schema_zcode() { check_schema(AppType::ZCode, "zcode"); }
    #[test]
    fn schema_qoder() { check_schema(AppType::Qoder, "qoder"); }
    #[test]
    fn schema_stepcode() { check_schema(AppType::StepCode, "stepcode"); }

    #[test]
    fn app_specific_field_plans_are_present() {
        let by_type: std::collections::BTreeMap<String, ProviderSchema> =
            all_schemas().into_iter().map(|s| (s.app_type.clone(), s)).collect();

        let claude = &by_type["claude"];
        assert!(claude.field_index().contains_key("customUserAgent"));
        assert!(claude.field_index().contains_key("reasoningEffort"));

        let codex = &by_type["codex"];
        assert!(codex.field_index().contains_key("accessToken"));

        let copilot = &by_type["copilot"];
        assert!(copilot.field_index().contains_key("accessToken"));
        assert!(copilot.field_index().contains_key("reasoningEffort"));
        assert!(!copilot.field_index().contains_key("apiKey"));

        let kimi = &by_type["kimi"];
        assert!(kimi.field_index().contains_key("apiKeyEnv"));
        assert!(kimi.field_index().contains_key("providerType"));

        let zcode = &by_type["zcode"];
        assert!(zcode.field_index().contains_key("apiType"));
    }
}
