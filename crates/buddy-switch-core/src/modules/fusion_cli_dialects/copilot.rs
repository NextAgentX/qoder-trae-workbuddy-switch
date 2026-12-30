//! GitHub Copilot CLI 混合方言（CC-CLI-15）。
//!
//! 上游口径（cc-switch `copilot_config.rs`）：
//! - **官方登录卡**（分类官方，或卡片没有 `provider` 节点）：启动式，只拉起终端，
//!   绝不写 `providers.json` / `settings.json`；模型由 Copilot CLI 自己的 GitHub 登录导入。
//! - **BYOK 自带模型卡**：累加式。`providers.json` 里只归属本卡片的供应商条目（`name` == 卡片 id）
//!   与模型条目（`provider` == 卡片 id）原位替换；其余条目、顶层键与顺序原样保留。
//! - `reasoningEffort` 只用于启动命令 `--reasoning-effort`，**不写进** `providers.json`。
//! - 写前按 Copilot 自己的规则校验整份结果文档，不过就不写（fail-closed）。
//!
//! 注意：CLI / HTTP 入口尚未挂载，本模块只产出方言计划与校验，落盘由事务层接线。

use std::collections::HashSet;
use std::path::Path;

use serde_json::{json, Map, Value};

use super::error::DialectError;
use super::ports;

/// 旧版 BYOK 进程环境变量清单（启动官方卡时全部清掉，避免 Copilot 忽略 `providers.json`）。
pub const BYOK_ENV_KEYS: &[&str] = &[
    "COPILOT_PROVIDER_BASE_URL",
    "COPILOT_PROVIDER_TYPE",
    "COPILOT_PROVIDER_API_KEY",
    "COPILOT_PROVIDER_BEARER_TOKEN",
    "COPILOT_PROVIDER_WIRE_API",
    "COPILOT_PROVIDER_TRANSPORT",
    "COPILOT_PROVIDER_AZURE_API_VERSION",
    "COPILOT_PROVIDER_MODEL_ID",
    "COPILOT_PROVIDER_WIRE_MODEL",
    "COPILOT_PROVIDER_MAX_PROMPT_TOKENS",
    "COPILOT_PROVIDER_MAX_OUTPUT_TOKENS",
    "COPILOT_PROVIDER_HEADERS",
];

/// 模型选择环境变量（`settings.json` 启动式透传）。
pub const MODEL_ENV: &str = "COPILOT_MODEL";
pub const BASE_URL_ENV: &str = "COPILOT_PROVIDER_BASE_URL";
pub const API_KEY_ENV: &str = "COPILOT_PROVIDER_API_KEY";
pub const BEARER_TOKEN_ENV: &str = "COPILOT_PROVIDER_BEARER_TOKEN";
/// 非空时 Copilot 改读这个路径的供应商文件。
pub const PROVIDERS_CONFIG_ENV: &str = "COPILOT_PROVIDERS_CONFIG";
pub const REASONING_EFFORT_KEY: &str = "reasoningEffort";

/// 合法推理强度档位（上游 `REASONING_EFFORTS`）。
pub const REASONING_EFFORTS: &[&str] = &[
    "none", "minimal", "low", "medium", "high", "xhigh", "max",
];

/// Copilot 认的供应商条目键（additionalProperties: false）。
const PROVIDER_KEYS: &[&str] = &[
    "name", "type", "wireApi", "transport", "baseUrl", "apiKey", "bearerToken", "azure",
    "headers", "modelProvider", "hasBearerTokenProvider",
];

/// Copilot 认的模型条目键（additionalProperties: false）。
const MODEL_KEYS: &[&str] = &[
    "id", "provider", "wireModel", "modelId", "name", "maxPromptTokens",
    "maxContextWindowTokens", "maxOutputTokens", "capabilities", "systemMessage", "metadata",
];

/// 卡片 id 长度上限（也是 `providers.json` 里的供应商名）。
const MAX_CARD_ID_CHARS: usize = 64;

/// VSCode / CLI 同步前备份后缀（上游 `copilot_vscode.rs::backup_original`）。
pub const BACKUP_SUFFIX: &str = "json.cc-switch-copilot-cli.bak";

/// 归一化 Copilot 卡片。
#[derive(Debug, Clone, Default)]
pub struct CopilotCard {
    /// 卡片 id（即供应商名）。
    pub id: String,
    /// 是否官方登录卡：`true` 时启动式不写盘。
    pub official: bool,
    /// BYOK 供应商节点（不含 `name`，由本模块补上）；官方卡为 `None`。
    pub provider: Option<Value>,
    /// BYOK 模型条目（不含 `provider`，由本模块补上）；官方卡为空。
    pub models: Vec<Value>,
    /// 推理强度（启动命令用，不落盘）。
    pub reasoning_effort: Option<String>,
}

/// 写入计划：`write_providers == false` 表示官方卡，不触碰 `providers.json`。
#[derive(Debug, Clone, Default)]
pub struct CopilotPlan {
    pub write_providers: bool,
    pub provider_entry: Option<Value>,
    pub model_entries: Vec<Value>,
    pub reasoning_effort: Option<String>,
}

/// 判断卡片是否 BYOK：带 `provider` 对象节点。
pub fn is_byok_settings(settings: &Value) -> bool {
    settings
        .get("provider")
        .is_some_and(Value::is_object)
}

fn invalid(message: impl Into<String>) -> DialectError {
    DialectError::invalid(message)
}

/// 校验卡片 id：非空、不含 `/`、无空白 / 控制字符、不超过 64 字符。
pub fn validate_card_id(id: &str) -> Result<(), DialectError> {
    if id.is_empty()
        || id.contains('/')
        || id.chars().any(|c| c.is_whitespace() || c.is_control())
        || id.chars().count() > MAX_CARD_ID_CHARS
    {
        return Err(invalid("供应商 ID 不可用：不能为空，不能含 /、空白或控制字符，且最多 64 个字符"));
    }
    Ok(())
}

fn validate_reasoning_effort(value: Option<&str>) -> Result<(), DialectError> {
    match value.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(()),
        Some(v) if REASONING_EFFORTS.contains(&v) => Ok(()),
        Some(_) => Err(invalid(format!(
            "推理强度只能是 {}",
            REASONING_EFFORTS.join(" / ")
        ))),
    }
}

/// 生成写入计划并按 Copilot 规则校验整份结果文档。
pub fn plan(card: &CopilotCard) -> Result<CopilotPlan, DialectError> {
    validate_reasoning_effort(card.reasoning_effort.as_deref())?;

    if card.official || card.provider.is_none() {
        // 官方登录卡：启动式，不写任何配置文件。
        return Ok(CopilotPlan {
            write_providers: false,
            provider_entry: None,
            model_entries: Vec::new(),
            reasoning_effort: card.reasoning_effort.clone(),
        });
    }

    validate_card_id(&card.id)?;
    let provider = card.provider.as_ref().ok_or_else(|| invalid("缺少 BYOK provider 节点"))?;
    if !provider.is_object() {
        return Err(invalid("BYOK provider 必须是对象"));
    }
    if card.models.is_empty() {
        return Err(invalid("BYOK 供应商至少要有一个模型"));
    }

    let entry = provider_entry(&card.id, provider)?;
    let entries = model_entries(&card.id, &card.models)?;

    let document = json!({
        "providers": [entry.clone()],
        "models": entries.clone(),
    });
    validate_document(&document, Some(&card.id))?;

    Ok(CopilotPlan {
        write_providers: true,
        provider_entry: Some(entry),
        model_entries: entries,
        reasoning_effort: card.reasoning_effort.clone(),
    })
}

/// 供应商条目：`name` = 卡片 id（置于最前），其余键透传（剥离自带 `name`）。
fn provider_entry(id: &str, provider: &Value) -> Result<Value, DialectError> {
    let mut entry = Map::new();
    entry.insert("name".into(), json!(id));
    if let Some(obj) = provider.as_object() {
        for (k, v) in obj {
            if k != "name" {
                entry.insert(k.clone(), v.clone());
            }
        }
    }
    Ok(Value::Object(entry))
}

/// 模型条目：`provider` = 卡片 id（紧跟 `id`），其余键透传。
fn model_entries(id: &str, models: &[Value]) -> Result<Vec<Value>, DialectError> {
    let mut out = Vec::with_capacity(models.len());
    for model in models {
        let Some(obj) = model.as_object() else {
            return Err(invalid("每个模型都必须是对象"));
        };
        let mut entry = Map::new();
        if let Some(model_id) = obj.get("id") {
            entry.insert("id".into(), model_id.clone());
        }
        entry.insert("provider".into(), json!(id));
        for (k, v) in obj {
            if k != "id" && k != "provider" {
                entry.insert(k.clone(), v.clone());
            }
        }
        out.push(Value::Object(entry));
    }
    Ok(out)
}

/// 供应商条目身份键：`name`。
pub fn provider_identity(item: &Value) -> Option<String> {
    item.get("name").and_then(Value::as_str).map(str::to_string)
}

/// 模型条目身份键：`<provider>:<id>` 复合键。
pub fn model_identity(item: &Value) -> Option<String> {
    let provider = item.get("provider").and_then(Value::as_str)?;
    let id = item.get("id").and_then(Value::as_str)?;
    Some(format!("{provider}:{id}"))
}

fn check_enum(
    entry: &Map<String, Value>,
    where_: &str,
    key: &str,
    options: &[&str],
) -> Result<(), DialectError> {
    let Some(value) = entry.get(key).and_then(Value::as_str) else {
        return Ok(());
    };
    if !options.contains(&value) {
        return Err(invalid(format!("{where_} 的 `{key}` 取值不在允许档位内")));
    }
    Ok(())
}

fn check_kind(
    entry: &Map<String, Value>,
    where_: &str,
    key: &str,
    expect: &str,
    ok: impl Fn(&Value) -> bool,
) -> Result<(), DialectError> {
    match entry.get(key) {
        Some(value) if !ok(value) => {
            Err(invalid(format!("{where_} 的 `{key}` 必须是 {expect}")))
        }
        _ => Ok(()),
    }
}

fn check_unknown_keys(
    entry: &Map<String, Value>,
    where_: &str,
    allowed: &[&str],
) -> Result<(), DialectError> {
    for key in entry.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(invalid(format!("{where_} 含未知键 `{key}`")));
        }
    }
    Ok(())
}

/// 按 Copilot 规则校验整份 `providers.json` 文档（`own` 为归属本工具的供应商名，只查它的未知键）。
pub fn validate_document(document: &Value, own: Option<&str>) -> Result<(), DialectError> {
    let obj = document
        .as_object()
        .ok_or_else(|| DialectError::shape("providers.json 必须是 JSON 对象"))?;

    let providers = match obj.get("providers") {
        None => &[] as &[Value],
        Some(value) => value
            .as_array()
            .ok_or_else(|| DialectError::shape("providers.json 的 providers 必须是数组"))?,
    };
    let models = match obj.get("models") {
        None => &[] as &[Value],
        Some(value) => value
            .as_array()
            .ok_or_else(|| DialectError::shape("providers.json 的 models 必须是数组"))?,
    };

    let mut names = HashSet::new();
    for (index, entry) in providers.iter().enumerate() {
        let where_ = format!("providers[{index}]");
        let entry = entry
            .as_object()
            .ok_or_else(|| DialectError::shape(format!("{where_} 必须是对象")))?;
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty())
            .ok_or_else(|| DialectError::invalid(format!("{where_} 缺少 name")))?;
        let where_named = format!("供应商「{name}」");
        if own == Some(name) {
            check_unknown_keys(entry, &where_named, PROVIDER_KEYS)?;
        }
        if name.contains('/') {
            return Err(invalid(format!("{where_named} 的名字不能含 /")));
        }
        if !names.insert(name.to_string()) {
            return Err(invalid(format!("{where_named} 重名")));
        }
        check_enum(entry, &where_named, "type", &["openai", "azure", "anthropic"])?;
        check_enum(entry, &where_named, "wireApi", &["completions", "responses"])?;
        check_enum(entry, &where_named, "transport", &["http", "websockets"])?;
        if entry.get("transport").and_then(Value::as_str) == Some("websockets")
            && entry.get("wireApi").and_then(Value::as_str) != Some("responses")
        {
            return Err(invalid(format!(
                "{where_named} 用 websockets 时 wireApi 必须是 responses"
            )));
        }
        let base_url = entry.get("baseUrl").and_then(Value::as_str).unwrap_or_default();
        if base_url.trim().is_empty() {
            return Err(invalid(format!("{where_named} 缺少 baseUrl")));
        }
        for key in ["apiKey", "bearerToken", "modelProvider"] {
            check_kind(entry, &where_named, key, "字符串", Value::is_string)?;
        }
        check_kind(entry, &where_named, "hasBearerTokenProvider", "布尔", Value::is_boolean)?;
        check_kind(entry, &where_named, "azure", "对象", Value::is_object)?;
        check_kind(entry, &where_named, "headers", "字符串对象", |v| {
            v.as_object()
                .is_some_and(|h| h.values().all(Value::is_string))
        })?;
    }

    let mut model_ids = HashSet::new();
    for (index, entry) in models.iter().enumerate() {
        let where_ = format!("models[{index}]");
        let entry = entry
            .as_object()
            .ok_or_else(|| DialectError::shape(format!("{where_} 必须是对象")))?;
        let id = entry
            .get("id")
            .and_then(Value::as_str)
            .filter(|i| !i.trim().is_empty())
            .ok_or_else(|| DialectError::invalid(format!("{where_} 缺少 id")))?;
        let provider = entry
            .get("provider")
            .and_then(Value::as_str)
            .ok_or_else(|| DialectError::invalid(format!("模型「{id}」缺少 provider")))?;
        if !names.contains(provider) {
            return Err(invalid(format!(
                "模型「{id}」引用了不存在的供应商「{provider}」"
            )));
        }
        if !model_ids.insert((provider.to_string(), id.to_string())) {
            return Err(invalid(format!("供应商「{provider}」下的模型「{id}」重复")));
        }
        let where_model = format!("模型「{provider}/{id}」");
        if own == Some(provider) {
            check_unknown_keys(entry, &where_model, MODEL_KEYS)?;
        }
        for key in ["wireModel", "modelId", "name"] {
            check_kind(entry, &where_model, key, "字符串", Value::is_string)?;
        }
        for key in ["maxPromptTokens", "maxContextWindowTokens", "maxOutputTokens"] {
            check_kind(entry, &where_model, key, "0..=u32 整数", |v| {
                v.as_f64().is_some_and(|n| {
                    n.is_finite() && n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(&n)
                })
            })?;
        }
        for key in ["capabilities", "systemMessage", "metadata"] {
            check_kind(entry, &where_model, key, "对象", Value::is_object)?;
        }
        if own == Some(provider) {
            if let (Some(context), Some(output)) = (
                entry.get("maxContextWindowTokens").and_then(Value::as_f64),
                entry.get("maxOutputTokens").and_then(Value::as_f64),
            ) {
                if output >= context {
                    return Err(invalid(format!(
                        "{where_model} 的最大输出必须小于上下文窗口"
                    )));
                }
            }
        }
    }
    Ok(())
}

/// 解析 `providers.json` 路径：`COPILOT_PROVIDERS_CONFIG` 非空优先，否则 `<copilot_dir>/providers.json`。
pub fn providers_path(home: &Path, env: &super::model::EnvLookup) -> std::path::PathBuf {
    if let Some(value) = env(PROVIDERS_CONFIG_ENV) {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return std::path::PathBuf::from(trimmed);
        }
    }
    let dir = if let Some(value) = env("COPILOT_HOME") {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            home.join(".copilot")
        } else {
            std::path::PathBuf::from(trimmed)
        }
    } else {
        home.join(".copilot")
    };
    dir.join("providers.json")
}

/// 计算 VSCode 同步备份路径（`chatLanguageModels.json` 同名 `.bak`）。
pub fn backup_path(target: &Path) -> std::path::PathBuf {
    target.with_extension(BACKUP_SUFFIX)
}

/// 把 BYOK 条目合并进现有 `providers.json` 文档；失败时不改动返回的文档。
pub fn apply_plan(
    existing: Option<&[u8]>,
    card: &CopilotCard,
) -> Result<Option<Value>, DialectError> {
    let plan = plan(card)?;
    if !plan.write_providers {
        return Ok(None);
    }
    let mut doc = ports::parse_json_or_empty(existing)?;
    if let Some(entry) = plan.provider_entry {
        ports::upsert_json_array(&mut doc, "providers", &[entry], provider_identity)?;
    }
    if !plan.model_entries.is_empty() {
        ports::upsert_json_array(&mut doc, "models", &plan.model_entries, model_identity)?;
    }
    validate_document(&doc, Some(&card.id))?;
    Ok(Some(doc))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn byok_card() -> CopilotCard {
        CopilotCard {
            id: "buddy-switch".into(),
            official: false,
            provider: Some(json!({
                "type": "openai",
                "wireApi": "responses",
                "baseUrl": "https://api.example.com/v1",
                "apiKey": "sk-keep-secret",
            })),
            models: vec![json!({
                "id": "m1",
                "name": "M1",
                "maxContextWindowTokens": 128000,
                "maxOutputTokens": 16384,
            })],
            reasoning_effort: Some("low".into()),
        }
    }

    #[test]
    fn official_card_does_not_write_providers() {
        let card = CopilotCard {
            id: "github".into(),
            official: true,
            provider: None,
            models: Vec::new(),
            reasoning_effort: Some("none".into()),
        };
        let plan = plan(&card).unwrap();
        assert!(!plan.write_providers);
        assert!(plan.provider_entry.is_none());
        assert!(plan.model_entries.is_empty());
        assert_eq!(plan.reasoning_effort.as_deref(), Some("none"));
        // 官方卡计划即使被 apply 也不产出文档。
        assert!(apply_plan(None, &card).unwrap().is_none());
    }

    #[test]
    fn byok_card_builds_entry_and_validates() {
        let plan = plan(&byok_card()).unwrap();
        assert!(plan.write_providers);
        let entry = plan.provider_entry.as_ref().unwrap();
        assert_eq!(entry["name"], "buddy-switch");
        assert_eq!(entry["type"], "openai");
        let model = &plan.model_entries[0];
        assert_eq!(model["provider"], "buddy-switch");
        assert_eq!(model["id"], "m1");
    }

    #[test]
    fn unknown_key_on_own_provider_rejected() {
        let mut card = byok_card();
        card.provider = Some(json!({
            "type": "openai",
            "baseUrl": "https://api.example.com/v1",
            "bogusKey": 1,
        }));
        assert!(plan(&card).is_err());
    }

    #[test]
    fn slash_in_provider_name_rejected() {
        let mut card = byok_card();
        card.id = "bad/name".into();
        assert!(plan(&card).is_err());
    }

    #[test]
    fn websockets_requires_responses_wire_api() {
        let mut card = byok_card();
        card.provider = Some(json!({
            "type": "openai",
            "transport": "websockets",
            "wireApi": "completions",
            "baseUrl": "https://api.example.com/v1",
        }));
        assert!(plan(&card).is_err());
    }

    #[test]
    fn model_referencing_unknown_provider_rejected() {
        let doc = json!({
            "providers": [{"name": "other", "baseUrl": "https://x.example.com"}],
            "models": [{"id": "m", "provider": "ghost"}],
        });
        assert!(validate_document(&doc, None).is_err());
    }

    #[test]
    fn apply_keeps_other_providers_and_order() {
        let existing = json!({
            "providers": [{"name": "existing", "baseUrl": "https://old.example.com"}],
            "models": [{"id": "old", "provider": "existing"}],
        });
        let card = byok_card();
        let after = apply_plan(Some(existing.to_string().as_bytes()), &card).unwrap().unwrap();
        let providers = after["providers"].as_array().unwrap();
        assert_eq!(providers.len(), 2);
        assert_eq!(providers[0]["name"], "existing");
        assert_eq!(providers[1]["name"], "buddy-switch");
        // 既有条目字节内容不变。
        assert_eq!(providers[0], existing["providers"][0]);
    }

    #[test]
    fn corrupt_existing_document_fails_closed() {
        let broken = r#"{"providers": [ {"name": "x", "#;
        assert!(apply_plan(Some(broken.as_bytes()), &byok_card()).is_err());
    }

    #[test]
    fn invalid_reasoning_effort_rejected() {
        let mut card = byok_card();
        card.reasoning_effort = Some("turbo".into());
        assert!(plan(&card).is_err());
    }

    #[test]
    fn backup_path_uses_upstream_suffix() {
        let target = std::path::Path::new("/home/u/.copilot/chatLanguageModels.json");
        let b = backup_path(target);
        // Path::ends_with 按路径段匹配，这里按文件名字符串后缀核对上游备份名。
        let b_str = b.to_string_lossy();
        assert!(b_str.ends_with(BACKUP_SUFFIX));
    }
}
