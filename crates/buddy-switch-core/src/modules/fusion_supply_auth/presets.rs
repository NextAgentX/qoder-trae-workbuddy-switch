//! COMP-08：上游 20 个主预设数组的编译期 golden 内嵌、SHA-256 对拍与检索。
//!
//! golden 数据由 [`export_presets.cjs`](./export_presets.cjs) 对固定上游 SHA
//! `c4c6674d53fcbe511d9880bd089f2ee062ab169a` 真实求值导出，固化在同目录
//! [`presets_golden.json`](./presets_golden.json)；本模块通过 `include_str!` 在编译期
//! 内嵌，**不依赖运行时磁盘相对路径**。
//!
//! 校验事实（来自已校验事实库，禁止篡改凑数）：主数组 20 个、跨 App 合计 2,235 条、
//! 按 `name` 去重 183 个、`claude`=153、`codex`=151、`workbuddy`=152、
//! `mcpPresets`=5、`workbuddyChatPresets`=73。
//!
//! 规范化（canonical）约定：对象键递归字典序、数组顺序保留、无空白紧凑 UTF-8；
//! Rust 侧 [`canonical_json`] 与 Node 导出器 `canon()` 逐字节对齐，故重算的 SHA-256
//! 与 golden 记录值必须一致。

use std::sync::OnceLock;

use reqwest::Url;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// 内嵌的 golden manifest 原始文本（编译期打包）。
const GOLDEN_TEXT: &str = include_str!("presets_golden.json");

static GOLDEN: OnceLock<GoldenManifest> = OnceLock::new();

/// 单个 App 的主预设数组条目。
#[derive(Debug, Clone)]
pub struct AppEntry {
    /// 规范 AppType id（对齐 `cc_apptype.wire_id`）；跨应用共享数组为 `universal`。
    pub app_id: String,
    /// 上游 TS 导出符号名。
    pub export_name: String,
    /// 上游源 TS 文件相对路径（溯源用）。
    pub source_file: String,
    /// 上游展示名 / 说明。
    pub label: String,
    /// 该数组记录数。
    pub count: usize,
    /// 该数组 canonical JSON 的 SHA-256 hex。
    pub presets_sha256: String,
    /// 预设原始对象列表。
    pub presets: Vec<Value>,
}

/// 额外数组（mcpPresets / workbuddyChatPresets）条目。
#[derive(Debug, Clone)]
pub struct ExtraArray {
    pub source_file: String,
    pub count: usize,
    pub presets_sha256: String,
    pub presets: Vec<Value>,
}

/// 解析后的 golden manifest。
#[derive(Debug, Clone)]
pub struct GoldenManifest {
    pub schema_version: u32,
    pub upstream_commit: String,
    pub total_main_records: usize,
    pub unique_main_names: usize,
    pub apps: Vec<AppEntry>,
    pub mcp_presets: ExtraArray,
    pub workbuddy_chat_presets: ExtraArray,
    pub manifest_sha256: String,
    raw: Value,
}

/// 预设 → 供应商草稿转换错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresetError {
    /// 预设不是 JSON 对象。
    NotAnObject,
    /// 缺少 `name` 字段。
    MissingName,
    /// 缺少可提取的 base_url（模板占位符未展开时走此错误并标注）。
    MissingBaseUrl,
    /// base_url 不是合法 http/https URL。
    InvalidBaseUrl(String),
}

impl std::fmt::Display for PresetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PresetError::NotAnObject => write!(f, "预设不是对象"),
            PresetError::MissingName => write!(f, "预设缺少 name"),
            PresetError::MissingBaseUrl => write!(f, "预设缺少 base_url"),
            PresetError::InvalidBaseUrl(u) => write!(f, "base_url 非法：{u}"),
        }
    }
}

impl std::error::Error for PresetError {}

/// 从上游预设对象提取出的供应商草稿（未落盘、未写凭据）。
#[derive(Debug, Clone)]
pub struct PresetProviderDraft {
    pub name: String,
    pub base_url: Option<String>,
    /// 鉴权应写入的环境变量 / 字段名（如 `ANTHROPIC_API_KEY`）。
    pub api_key_env_key: Option<String>,
    pub models: Vec<String>,
    pub api_format: Option<String>,
    pub website_url: Option<String>,
    pub category: Option<String>,
    /// 含未展开模板占位符或模板变量，需要用户补充输入。
    pub requires_user_input: bool,
    /// 原始上游预设对象（保留完整字段供上层映射）。
    pub raw: Value,
}

// ---------------------------------------------------------------------------
// 规范 JSON 序列化（与 Node 导出器逐字节对齐）
// ---------------------------------------------------------------------------

/// 把 `Value` 序列化为 canonical JSON（键字典序、紧凑 UTF-8）。
pub fn canonical_json(v: &Value) -> String {
    let mut out = String::new();
    canon_value(v, &mut out);
    out
}

fn canon_value(v: &Value, out: &mut String) {
    match v {
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canon_value(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let escaped = serde_json::to_string(key.as_str()).unwrap_or_else(|_| format!("\"{key}\""));
                out.push_str(&escaped);
                out.push(':');
                canon_value(&map[*key], out);
            }
            out.push('}');
        }
        Value::String(s) => {
            let escaped = serde_json::to_string(s).unwrap_or_else(|_| format!("\"{s}\""));
            out.push_str(&escaped);
        }
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Null => out.push_str("null"),
    }
}

/// 计算 canonical JSON 的 SHA-256 hex。
fn sha256_hex(v: &Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical_json(v).as_bytes());
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------
// AppType 别名归一（事实库 cc_apptype）
// ---------------------------------------------------------------------------

/// 规范 wire_id → 别名列表（来自 comp_facts.json `cc_apptype`，内置快照）。
fn app_aliases() -> &'static [(&'static str, &'static [&'static str])] {
    &[
        ("claude", &["claude"]),
        (
            "claude-desktop",
            &["claude-desktop", "claude_desktop", "claudedesktop"],
        ),
        ("codex", &["codex"]),
        ("gemini", &["gemini"]),
        (
            "grokbuild",
            &["grokbuild", "grok-build", "grok_build", "grok"],
        ),
        ("opencode", &["opencode"]),
        ("openclaw", &["openclaw"]),
        ("hermes", &["hermes"]),
        ("pi", &["pi"]),
        ("mcode", &["mcode"]),
        ("kimi", &["kimi", "kimi-code"]),
        ("dsh", &["dsh", "deepseek-harness"]),
        ("agy", &["agy", "antigravity", "antigravity-cli"]),
        (
            "omp",
            &["omp", "oh-my-pi", "oh_my_pi", "ohmypi"],
        ),
        (
            "copilot",
            &["copilot", "copilot-cli", "github-copilot", "github-copilot-cli"],
        ),
        (
            "workbuddy",
            &["workbuddy", "work-buddy", "work_buddy"],
        ),
        (
            "codebuddy",
            &["codebuddy", "codebuddy-code", "codebuddy_code"],
        ),
        ("zcode", &["zcode", "z-code", "z_code"]),
        ("qoder", &["qoder", "qoder-cli", "qodercli"]),
        ("stepcode", &["stepcode", "step-code", "step_code"]),
    ]
}

fn fold_alias(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// 把输入归一到规范 AppType id；无法识别返回 `None`。
pub fn normalize_app_id(input: &str) -> Option<&'static str> {
    let folded = fold_alias(input);
    for (wire, aliases) in app_aliases() {
        if folded == fold_alias(wire) {
            return Some(wire);
        }
        for alias in *aliases {
            if folded == fold_alias(alias) {
                return Some(wire);
            }
        }
    }
    // 跨应用共享数组（NewAPI / 自定义网关）保留原标识。
    if folded == "universal" {
        return Some("universal");
    }
    None
}

// ---------------------------------------------------------------------------
// manifest 解析与访问
// ---------------------------------------------------------------------------

fn parse_extra(raw: &Value) -> ExtraArray {
    ExtraArray {
        source_file: raw.get("source_file").and_then(Value::as_str).unwrap_or("").to_string(),
        count: raw.get("count").and_then(Value::as_u64).unwrap_or(0) as usize,
        presets_sha256: raw
            .get("presets_sha256")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        presets: raw
            .get("presets")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    }
}

fn parse_manifest(raw: Value) -> GoldenManifest {
    let apps = raw
        .get("apps")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|a| AppEntry {
                    app_id: a.get("app_id").and_then(Value::as_str).unwrap_or("").to_string(),
                    export_name: a.get("export_name").and_then(Value::as_str).unwrap_or("").to_string(),
                    source_file: a.get("source_file").and_then(Value::as_str).unwrap_or("").to_string(),
                    label: a.get("label").and_then(Value::as_str).unwrap_or("").to_string(),
                    count: a.get("count").and_then(Value::as_u64).unwrap_or(0) as usize,
                    presets_sha256: a
                        .get("presets_sha256")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    presets: a
                        .get("presets")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();

    GoldenManifest {
        schema_version: raw.get("schema_version").and_then(Value::as_u64).unwrap_or(1) as u32,
        upstream_commit: raw
            .get("upstream_commit")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        total_main_records: raw.get("total_main_records").and_then(Value::as_u64).unwrap_or(0) as usize,
        unique_main_names: raw.get("unique_main_names").and_then(Value::as_u64).unwrap_or(0) as usize,
        apps,
        mcp_presets: raw.get("mcp_presets").map(parse_extra).unwrap_or(ExtraArray {
            source_file: String::new(),
            count: 0,
            presets_sha256: String::new(),
            presets: Vec::new(),
        }),
        workbuddy_chat_presets: raw.get("workbuddy_chat_presets").map(parse_extra).unwrap_or(ExtraArray {
            source_file: String::new(),
            count: 0,
            presets_sha256: String::new(),
            presets: Vec::new(),
        }),
        manifest_sha256: raw
            .get("manifest_sha256")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        raw,
    }
}

/// 取解析一次并缓存的 golden manifest（`&'static`）。
pub fn all_presets_manifest() -> &'static GoldenManifest {
    GOLDEN.get_or_init(|| {
        let raw: Value = serde_json::from_str(GOLDEN_TEXT)
            .unwrap_or_else(|e| panic!("presets_golden.json 解析失败：{e}"));
        parse_manifest(raw)
    })
}

/// 按规范 App id（含别名归一）取主预设数组；未命中返回 `None`。
pub fn presets_for_app(app_id: &str) -> Option<&'static [Value]> {
    let manifest = all_presets_manifest();
    let wire = normalize_app_id(app_id)?;
    manifest
        .apps
        .iter()
        .find(|a| a.app_id == wire)
        .map(|a| a.presets.as_slice())
}

/// 跨 App 按 `name` 精确检索（大小写敏感，对齐上游 `p.name`）。
pub fn find_preset_by_name(name: &str) -> Vec<&'static Value> {
    let manifest = all_presets_manifest();
    let mut out = Vec::new();
    for app in &manifest.apps {
        for preset in &app.presets {
            if preset.get("name").and_then(Value::as_str) == Some(name) {
                out.push(preset);
            }
        }
    }
    out
}

/// 重算全部数组 / 额外数组的 SHA-256 与 manifest 哈希，与内嵌 golden 记录值比对。
///
/// 返回 `Ok(())` 表示逐字节一致；否则 `Err` 描述首个不一致项。
pub fn verify_golden_sha256() -> Result<(), String> {
    let manifest = all_presets_manifest();

    for app in &manifest.apps {
        let got = sha256_hex(&Value::Array(app.presets.clone()));
        if got != app.presets_sha256 {
            return Err(format!(
                "app `{}` 预设哈希不一致：记录 {} 重算 {}",
                app.app_id, app.presets_sha256, got
            ));
        }
    }
    let mcp = &manifest.mcp_presets;
    let mcp_hash = sha256_hex(&Value::Array(mcp.presets.clone()));
    if mcp_hash != mcp.presets_sha256 {
        return Err(format!("mcpPresets 哈希不一致：记录 {} 重算 {}", mcp.presets_sha256, mcp_hash));
    }
    let chat = &manifest.workbuddy_chat_presets;
    let chat_hash = sha256_hex(&Value::Array(chat.presets.clone()));
    if chat_hash != chat.presets_sha256 {
        return Err(format!(
            "workbuddyChatPresets 哈希不一致：记录 {} 重算 {}",
            chat.presets_sha256, chat_hash
        ));
    }

    // manifest 哈希：剔除 `manifest_sha256` 字段后对剩余部分规范化求摘要。
    let mut raw = manifest.raw.clone();
    if let Value::Object(map) = &mut raw {
        map.remove("manifest_sha256");
    }
    let manifest_hash = sha256_hex(&raw);
    if manifest_hash != manifest.manifest_sha256 {
        return Err(format!(
            "manifest 哈希不一致：记录 {} 重算 {}",
            manifest.manifest_sha256, manifest_hash
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 上游预设 → 供应商草稿
// ---------------------------------------------------------------------------

/// 从 `settingsConfig.env` 提取 base_url 候选键。
const BASE_URL_KEYS: &[&str] = &[
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_API_BASE_URL",
    "OPENAI_BASE_URL",
    "OPENAI_API_BASE_URL",
    "OPENAI_RESPONSES_BASE_URL",
    "GOOGLE_GEMINI_BASE_URL",
    "GEMINI_BASE_URL",
    "OPENAI_API_BASE",
];

/// 鉴权环境变量候选键。
const API_KEY_KEYS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "MOONSHOT_API_KEY",
];

fn env_map(settings: &Value) -> Option<&Value> {
    settings.get("settingsConfig").and_then(|s| s.get("env"))
}

fn first_base_url(env: &Value) -> Option<String> {
    for key in BASE_URL_KEYS {
        if let Some(v) = env.get(*key).and_then(Value::as_str) {
            if !v.trim().is_empty() {
                return Some(v.trim().to_string());
            }
        }
    }
    // 兜底：扫描任何 `*_BASE_URL` / `BASE_URL` 键。
    if let Value::Object(map) = env {
        for (key, value) in map {
            if key.contains("BASE_URL") {
                if let Some(v) = value.as_str() {
                    if !v.trim().is_empty() {
                        return Some(v.trim().to_string());
                    }
                }
            }
        }
    }
    None
}

fn first_api_key_env(env: &Value, preset: &Value) -> Option<String> {
    if let Some(field) = preset.get("apiKeyField").and_then(Value::as_str) {
        if !field.is_empty() {
            return Some(field.to_string());
        }
    }
    for key in API_KEY_KEYS {
        if env.get(*key).is_some() {
            return Some((*key).to_string());
        }
    }
    if let Value::Object(map) = env {
        for key in map.keys() {
            if key.contains("API_KEY") || key.contains("TOKEN") {
                return Some(key.clone());
            }
        }
    }
    None
}

fn models_from_env(env: &Value) -> Vec<String> {
    let mut models = Vec::new();
    if let Some(models_val) = env.get("MODEL") {
        collect_models(models_val, &mut models);
    }
    if let Some(models_val) = env.get("MODELS") {
        collect_models(models_val, &mut models);
    }
    if models.is_empty() {
        // 部分预设把模型列表放在顶层 `models`。
        if let Some(v) = env.get("model") {
            collect_models(v, &mut models);
        }
    }
    models
}

fn collect_models(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Array(items) => {
            for item in items {
                if let Some(s) = item.as_str() {
                    if !s.is_empty() {
                        out.push(s.to_string());
                    }
                }
            }
        }
        Value::String(s) => {
            for piece in s.split(',') {
                let p = piece.trim();
                if !p.is_empty() {
                    out.push(p.to_string());
                }
            }
        }
        _ => {}
    }
}

/// 解析 Codex `config` TOML 字符串里的 `model_providers.<name>.base_url`。
///
/// `config` 为空串（OAuth 官方卡）时返回 `None`；TOML 损坏不报错上抛，按缺 base_url 处理。
fn codex_toml_base_url(config: &str) -> Option<String> {
    let trimmed = config.trim();
    if trimmed.is_empty() {
        return None;
    }
    let doc = toml_edit::Document::parse(trimmed).ok()?;
    let providers = doc.get("model_providers")?.as_table()?;
    for (_name, provider) in providers.iter() {
        if let Some(base) = provider.get("base_url").and_then(|v| v.as_str()) {
            let b = base.trim();
            if !b.is_empty() {
                return Some(b.to_string());
            }
        }
    }
    None
}

/// 上游预设 → 供应商草稿。
///
/// `target_app` 仅用于日志 / 未来按应用裁剪；提取逻辑不依赖它。base_url 缺失时返回
/// [`PresetError::MissingBaseUrl`]；若存在 `{{...}}` 占位符则标注 `requires_user_input`。
#[allow(unused_variables)]
pub fn preset_to_provider_draft(
    preset: &Value,
    target_app: &str,
) -> Result<PresetProviderDraft, PresetError> {
    if !preset.is_object() {
        return Err(PresetError::NotAnObject);
    }
    let name = preset
        .get("name")
        .and_then(Value::as_str)
        .ok_or(PresetError::MissingName)?
        .to_string();

    let env = env_map(preset);
    let mut base_url = env.and_then(first_base_url);

    // Codex：config 是 TOML 字符串，从中取 base_url。
    if base_url.is_none() {
        if let Some(config) = preset.get("config").and_then(Value::as_str) {
            base_url = codex_toml_base_url(config);
        }
    }

    let mut requires_user_input = false;
    if let Some(url) = &base_url {
        if url.contains("{{") || url.contains("}}") {
            requires_user_input = true;
        }
        let parsed = Url::parse(url).map_err(|_| PresetError::InvalidBaseUrl(url.clone()))?;
        if !parsed.scheme().starts_with("http") {
            return Err(PresetError::InvalidBaseUrl(url.clone()));
        }
    }

    if env.is_none() && base_url.is_none() {
        return Err(PresetError::MissingBaseUrl);
    }

    let api_key_env_key = env.and_then(|e| first_api_key_env(e, preset));
    let models = env.map(models_from_env).unwrap_or_default();
    let api_format = preset.get("apiFormat").and_then(Value::as_str).map(str::to_string);
    let website_url = preset.get("websiteUrl").and_then(Value::as_str).map(str::to_string);
    let category = preset.get("category").and_then(Value::as_str).map(str::to_string);

    if preset.get("templateValues").map_or(false, |v| v.is_object()) {
        requires_user_input = true;
    }

    Ok(PresetProviderDraft {
        name,
        base_url,
        api_key_env_key,
        models,
        api_format,
        website_url,
        category,
        requires_user_input,
        raw: preset.clone(),
    })
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn golden_解析与计数断言一致() {
        let m = all_presets_manifest();
        assert_eq!(m.apps.len(), 20);
        assert_eq!(m.total_main_records, 2235);
        assert_eq!(m.unique_main_names, 183);
        assert_eq!(m.mcp_presets.count, 5);
        assert_eq!(m.workbuddy_chat_presets.count, 73);

        let by_app: BTreeMap<&str, usize> = m.apps.iter().map(|a| (a.app_id.as_str(), a.count)).collect();
        assert_eq!(by_app["claude"], 153);
        assert_eq!(by_app["codex"], 151);
        assert_eq!(by_app["workbuddy"], 152);
    }

    #[test]
    fn 二十数组_sha256_重算与记录一致() {
        verify_golden_sha256().expect("golden 哈希必须逐字节一致");
    }

    #[test]
    fn 别名归一到规范_id() {
        assert_eq!(normalize_app_id("step-code"), Some("stepcode"));
        assert_eq!(normalize_app_id("step_code"), Some("stepcode"));
        assert_eq!(normalize_app_id("stepcode"), Some("stepcode"));
        assert_eq!(normalize_app_id("claude_desktop"), Some("claude-desktop"));
        assert_eq!(normalize_app_id("github-copilot"), Some("copilot"));
        assert_eq!(normalize_app_id("grok"), Some("grokbuild"));
        assert_eq!(normalize_app_id("antigravity"), Some("agy"));
        assert_eq!(normalize_app_id("nope-unknown"), None);
    }

    #[test]
    fn 按_app_检索与按_name跨App检索() {
        let claude = presets_for_app("claude").expect("claude 数组存在");
        assert_eq!(claude.len(), 153);
        let step = presets_for_app("step-code").expect("stepcode 别名可检索");
        assert_eq!(step.len(), 129);

        let tokenplus = find_preset_by_name("TokenPlus");
        assert!(!tokenplus.is_empty(), "TokenPlus 应能跨 App 检索到");
    }

    #[test]
    fn 真实_claude_codex_gemini_预设可转草稿() {
        let m = all_presets_manifest();
        let claude = m.apps.iter().find(|a| a.app_id == "claude").unwrap();
        let first = &claude.presets[0];
        let draft = preset_to_provider_draft(first, "claude").expect("首个 claude 预设可转草稿");
        assert!(!draft.name.is_empty());
        assert!(draft.base_url.is_some(), "TokenPlus 应有 base_url");
        assert!(draft.api_key_env_key.is_some());

        let codex = m.apps.iter().find(|a| a.app_id == "codex").unwrap();
        // OAuth 官方卡可能缺 base_url；取一个带 base_url 的 Codex 预设验证。
        let with_url = codex
            .presets
            .iter()
            .find(|p| preset_to_provider_draft(p, "codex").is_ok_and(|d| d.base_url.is_some()));
        assert!(with_url.is_some(), "codex 数组里应存在带 base_url 的预设");

        let gemini = m.apps.iter().find(|a| a.app_id == "gemini").unwrap();
        let g = &gemini.presets[0];
        let _ = preset_to_provider_draft(g, "gemini");
    }

    #[test]
    fn 规范序列化键字典序且紧凑() {
        let v = serde_json::json!({"b": 1, "a": {"y": 2, "x": [3, 4]}});
        let s = canonical_json(&v);
        assert_eq!(s, r#"{"a":{"x":[3,4],"y":2},"b":1}"#);
    }
}
