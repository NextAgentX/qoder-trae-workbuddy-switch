//! Qoder BYOK 方言（CC-CLI-19）。
//!
//! 上游口径（cc-switch `qoder_config.rs` / `qoder_models.rs`）：
//! - 国际版 / 国内版是同一应用，数据目录、账号、会话互相独立，按 edition 选目录；
//! - BYOK provider 累加进所选版本 `settings.json` 的 `providers` 对象；
//! - 除 `providers` / `model` 外的用户已有字段原样保留；
//! - 官方 OAuth 设备登录凭据落 `<data>/.auth/`，本模块只读导入，绝不写回。
//!
//! 注意：CLI / HTTP 入口尚未挂载，本模块只做方言投影与校验，落盘由事务层接线。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::error::DialectError;

/// Qoder 设备版本。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QoderEdition {
    Global,
    Cn,
}

impl QoderEdition {
    /// 全部版本（按上游 `QoderEdition::ALL` 顺序）。
    pub const ALL: [QoderEdition; 2] = [QoderEdition::Global, QoderEdition::Cn];

    /// 目录覆盖环境变量名。
    pub fn env_var(&self) -> &'static str {
        match self {
            QoderEdition::Global => "QODER_CONFIG_DIR",
            QoderEdition::Cn => "QODERCN_CONFIG_DIR",
        }
    }

    /// 兜底相对目录段。
    pub fn fallback_rel(&self) -> &'static [&'static str] {
        match self {
            QoderEdition::Global => &[".qoder"],
            QoderEdition::Cn => &[".qoder-cn"],
        }
    }

    /// 应用工具 ID（安装 / 升级 / 版本探测用）。
    pub fn command(&self) -> &'static str {
        match self {
            QoderEdition::Global => "qoder",
            QoderEdition::Cn => "qodercn",
        }
    }

    /// CLI 本体可执行文件名。
    pub fn cli_executable(&self) -> &'static str {
        match self {
            QoderEdition::Global => "qodercli",
            QoderEdition::Cn => "qoderclicn",
        }
    }

    /// 解析配置目录：环境变量非空优先，否则 home 兜底。
    pub fn data_dir(&self, home: &Path, env: &super::model::EnvLookup) -> PathBuf {
        if let Some(value) = env(self.env_var()) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        home.join(PathBuf::from_iter(self.fallback_rel().iter().copied()))
    }

    /// `settings.json` 绝对路径。
    pub fn settings_path(&self, home: &Path, env: &super::model::EnvLookup) -> PathBuf {
        self.data_dir(home, env).join("settings.json")
    }
}

/// 从字符串解析版本；未识别返回 `None`。
pub fn edition_from_str(s: &str) -> Option<QoderEdition> {
    match s.to_ascii_lowercase().as_str() {
        "global" | "intl" | "international" => Some(QoderEdition::Global),
        "cn" | "china" => Some(QoderEdition::Cn),
        _ => None,
    }
}

/// 官方自动选模标识（上游 `AUTO_MODEL`）。
pub const AUTO_MODEL: &str = "auto";

fn invalid(message: impl Into<String>) -> DialectError {
    DialectError::invalid(message)
}

/// 校验供应商 id：首字符字母 / 数字；仅字母数字、`.`、`_`、`-`；保留字不可用。
pub fn validate_provider_id(id: &str) -> Result<(), DialectError> {
    let starts_alnum = id
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric());
    let chars_ok = id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    let reserved = matches!(id, "qoder" | "constructor" | "prototype");
    if id.is_empty() || !starts_alnum || !chars_ok || reserved {
        return Err(invalid("供应商 ID 必须以字母或数字开头，仅含字母数字、`.`、`_`、`-`，保留字不可用"));
    }
    Ok(())
}

/// 轻量 http(s) URL 校验（core 无 `url` 依赖，按上游允许口径做子集检查）：
/// 必须有 http/https scheme、host；不含 userinfo / query / fragment。
fn validate_base_url(value: &str) -> Result<(), DialectError> {
    let rest = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
        .ok_or_else(|| invalid("baseUrl 必须是 http(s) 地址"))?;
    if rest.is_empty() || rest.contains('@') || rest.contains('?') || rest.contains('#') {
        return Err(invalid("baseUrl 不能含凭据、查询参数或片段"));
    }
    let host = rest.split('/').next().unwrap_or_default();
    if host.is_empty() {
        return Err(invalid("baseUrl 缺少主机名"));
    }
    Ok(())
}

/// 校验 BYOK provider 记录字段（对齐上游 `validate_provider`）。
pub fn validate_provider(id: &str, provider: &Value) -> Result<(), DialectError> {
    validate_provider_id(id)?;
    let object = provider
        .as_object()
        .ok_or_else(|| invalid("Qoder provider 必须是对象"))?;

    for (field, options) in [
        ("type", &["openai-compatible", "alibaba", "aliyun-bailian"][..]),
        ("protocol", &["openai", "openai-responses", "anthropic"][..]),
        ("authType", &["bearer", "api-key"][..]),
    ] {
        if let Some(value) = object.get(field).and_then(Value::as_str) {
            if !options.contains(&value) {
                return Err(invalid(format!("Qoder `{field}` 取值不在允许档位内")));
            }
        }
    }

    let base_url = object
        .get("baseUrl")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("baseUrl 缺失"))?;
    validate_base_url(base_url)?;

    let api_key = object
        .get("apiKey")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("apiKey 缺失（本地服务可留空字符串）"))?;
    if api_key.is_empty() {
        // 本地服务允许空 key；上游同样放行空串。
    }

    if let Some(models) = object.get("models").and_then(Value::as_array) {
        for model in models {
            let ok = model
                .get("model")
                .and_then(Value::as_str)
                .is_some_and(|m| !m.is_empty());
            if !ok {
                return Err(invalid("每个 Qoder 模型必须声明字符串 `model` id"));
            }
        }
    }
    Ok(())
}

/// 当前默认模型（`model.name`，缺省 `auto`）。
pub fn current_model(doc: &Value) -> String {
    doc.pointer("/model/name")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .unwrap_or(AUTO_MODEL)
        .to_string()
}

/// 默认模型属于哪家供应商：按第一个 `/` 切分（id 不含 `/`）。
pub fn model_owner(model: &str) -> Option<&str> {
    model.split_once('/').map(|(id, _)| id).filter(|id| !id.is_empty())
}

/// 供应商默认模型：`model` 字段，否则模型列表第一个的 `model`。
pub fn default_model(provider: &Value) -> Option<&str> {
    provider
        .get("model")
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            provider
                .get("models")?
                .as_array()?
                .first()?
                .get("model")?
                .as_str()
        })
}

fn has_model(provider: &Value, id: &str) -> bool {
    provider.get("model").and_then(Value::as_str) == Some(id)
        || provider.get("models").and_then(Value::as_array).is_some_and(|models| {
            models
                .iter()
                .any(|m| m.get("model").and_then(Value::as_str) == Some(id))
        })
}

/// 写入（或替换）一家供应商；保留其余顶层字段。
///
/// 若当前默认模型指着这家、但改完后已不含那个模型，把默认模型改指这家的默认模型。
pub fn put_provider_in(
    doc: &mut Value,
    id: &str,
    provider: Value,
) -> Result<(), DialectError> {
    validate_provider(id, &provider)?;
    if doc.get("providers").is_none() {
        doc["providers"] = json!({});
    }
    let current = current_model(doc);
    let default = default_model(&provider)
        .ok_or_else(|| invalid("先给 Qoder provider 添加至少一个模型"))?
        .to_string();
    let lost_default = current
        .strip_prefix(&format!("{id}/"))
        .is_some_and(|model| !has_model(&provider, model));
    doc["providers"][id] = provider;
    if lost_default {
        set_model_in(doc, &format!("{id}/{default}"))?;
    }
    Ok(())
}

/// 从 settings.json 拿掉一家供应商；默认模型指着它时拒绝。
pub fn remove_provider_in(doc: &mut Value, id: &str) -> Result<(), DialectError> {
    if model_owner(&current_model(doc)) == Some(id) {
        return Err(invalid("该供应商持有 Qoder 默认模型；先换一个默认模型再移除"));
    }
    if let Some(providers) = doc.get_mut("providers").and_then(Value::as_object_mut) {
        providers.remove(id);
    }
    Ok(())
}

/// 改默认模型：`auto` 或已存在的 `<供应商>/<模型>`。
pub fn set_model_in(doc: &mut Value, model: &str) -> Result<(), DialectError> {
    if model == AUTO_MODEL || model == current_model(doc) {
        return Ok(());
    }
    let (owner, model_id) = model
        .split_once('/')
        .ok_or_else(|| invalid("选择一个可用的 Qoder 模型"))?;
    let provider = doc
        .get("providers")
        .and_then(|p| p.get(owner))
        .ok_or_else(|| invalid("先把该供应商添加到 Qoder"))?;
    if !has_model(provider, model_id) {
        return Err(invalid("Qoder 模型已不在配置中，请刷新供应商列表"));
    }
    if doc.get("model").is_none() {
        doc["model"] = json!({});
    }
    doc["model"]["name"] = json!(model);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider() -> Value {
        json!({
            "type": "openai-compatible",
            "protocol": "openai",
            "authType": "api-key",
            "baseUrl": "https://api.example.com/v1",
            "apiKey": "sk-qoder-secret",
            "models": [{"model": "m1"}, {"model": "m2"}],
        })
    }

    #[test]
    fn edition_dirs_and_env_vars() {
        let home = std::path::Path::new("/home/u");
        let env = |_: &str| None;
        assert_eq!(
            QoderEdition::Global.data_dir(home, &env),
            PathBuf::from("/home/u/.qoder")
        );
        assert_eq!(
            QoderEdition::Cn.data_dir(home, &env),
            PathBuf::from("/home/u/.qoder-cn")
        );
        let env = |v: &str| {
            if v == "QODER_CONFIG_DIR" {
                Some("/opt/q".to_string())
            } else {
                None
            }
        };
        assert_eq!(
            QoderEdition::Global.data_dir(home, &env),
            PathBuf::from("/opt/q")
        );
    }

    #[test]
    fn put_provider_preserves_other_top_level_fields() {
        let mut doc = json!({
            "privacy": { "usageStatisticsEnabled": true },
            "model": { "name": "auto" },
            "skills": { "disabled": ["x"] },
        });
        put_provider_in(&mut doc, "buddy-switch", provider()).unwrap();
        // 非本仓字段保留。
        assert_eq!(doc["privacy"]["usageStatisticsEnabled"], true);
        assert_eq!(doc["skills"]["disabled"], json!(["x"]));
        assert_eq!(doc["providers"]["buddy-switch"]["baseUrl"], "https://api.example.com/v1");
    }

    #[test]
    fn put_replaces_existing_provider_in_place() {
        let mut doc = json!({ "providers": { "buddy-switch": { "old": true } } });
        put_provider_in(&mut doc, "buddy-switch", provider()).unwrap();
        assert!(doc["providers"]["buddy-switch"].get("old").is_none());
        assert_eq!(doc["providers"]["buddy-switch"]["apiKey"], "sk-qoder-secret");
    }

    #[test]
    fn invalid_provider_id_rejected() {
        assert!(validate_provider_id("qoder").is_err());
        assert!(validate_provider_id("bad/id").is_err());
        assert!(validate_provider_id("1good").is_ok());
    }

    #[test]
    fn invalid_base_url_rejected() {
        let mut p = provider();
        p["baseUrl"] = json!("ftp://files.example.com");
        assert!(validate_provider("buddy-switch", &p).is_err());
        p["baseUrl"] = json!("https://user:pass@example.com/v1");
        assert!(validate_provider("buddy-switch", &p).is_err());
    }

    #[test]
    fn remove_refused_while_holding_default_model() {
        let mut doc = json!({
            "providers": { "buddy-switch": provider() },
            "model": { "name": "buddy-switch/m1" },
        });
        assert!(remove_provider_in(&mut doc, "buddy-switch").is_err());
        doc["model"]["name"] = json!("auto");
        remove_provider_in(&mut doc, "buddy-switch").unwrap();
        assert!(doc["providers"].as_object().unwrap().is_empty());
    }

    #[test]
    fn lost_default_model_falls_back_to_provider_default() {
        let mut doc = json!({
            "providers": { "buddy-switch": provider() },
            "model": { "name": "buddy-switch/old" },
        });
        put_provider_in(&mut doc, "buddy-switch", provider()).unwrap();
        assert_eq!(doc["model"]["name"], "buddy-switch/m1");
    }

    #[test]
    fn existing_user_fields_survive_round_trip() {
        let text = r#"{ "//": "keep comment", "privacy": { "otherOption": "keep" }, "providers": {} }"#;
        let mut doc: Value = serde_json::from_str(text).unwrap();
        put_provider_in(&mut doc, "buddy-switch", provider()).unwrap();
        let out = serde_json::to_string(&doc).unwrap();
        assert!(out.contains("otherOption"));
        assert!(out.contains("keep"));
    }

    #[test]
    fn api_key_not_echoed_in_validation_error() {
        let mut p = provider();
        p["baseUrl"] = json!("not-a-url");
        let err = validate_provider("buddy-switch", &p).unwrap_err();
        assert!(!err.message.contains("sk-qoder-secret"));
    }
}
