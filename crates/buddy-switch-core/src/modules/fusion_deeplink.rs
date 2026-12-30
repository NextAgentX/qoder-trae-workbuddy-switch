//! COMP-28 · 双上游深链解析与导入预览（FP-24 离线解析层）。
//!
//! 本模块只做**离线解析 / 校验 / 预览**：不联网、不写盘、不下载图标、不执行任何导入动作。
//! 上游证据锚点（固定 SHA 只读提取）：
//!
//! - **Magpie 提供商深链**：`internal/provider/importurl.go`（`magpie://provider?...`）与
//!   `internal/gui/importlink.go`、`internal/plugin/link.go`（`magpie://plugin?<name>`）。
//!   网页入口 `https://usemagpie.ai/import#<query>` 的 fragment 是**同一份查询串**（无
//!   base64 / gzip 压缩，上游未压缩 fragment），fragment 内容按普通 query pairs 解析。
//! - **cc-switch 深链**：`src-tauri/src/deeplink/parser.rs`（`ccswitch://v1/import?resource=...`）、
//!   `utils.rs`（`validate_url` 仅放行 http/https；`decode_base64_param` 四引擎容错）。
//!
//! ## 16（17）个 Magpie 提供商参数
//!
//! 上游文档注释逐字列出 17 个查询键（`website` 与 `keys` 在文档表格里合并为一行，故口径
//! 称为「16 参数」）：`preset, region, name, id, key, chat, responses, anthropic, gemini,
//! models, catalog, website, keys, icon, balance, balance_path, balance_method`。
//!
//! ## 红线
//!
//! - 不引入 `regex` crate：所有形状校验（NPM 名、内置图标名、app 枚举、URL scheme）手写；
//! - 解析阶段拒绝 `configUrl`（上游 cc-switch 远程配置尚未实现）；
//! - 预览只给掩码后的密钥，绝不回显明文。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// 常量（上游逐字对齐）
// ---------------------------------------------------------------------------

/// Magpie 提供商深链全部查询键（上游 importurl.go doc 21–43）。
pub const MAGPIE_PROVIDER_PARAMS: [&str; 17] = [
    "preset",
    "region",
    "name",
    "id",
    "key",
    "chat",
    "responses",
    "anthropic",
    "gemini",
    "models",
    "catalog",
    "website",
    "keys",
    "icon",
    "balance",
    "balance_path",
    "balance_method",
];

/// cc-switch provider 资源允许的目标应用枚举（上游 parser.rs:94–111）。
pub const CC_PROVIDER_APPS: [&str; 18] = [
    "agy",
    "copilot",
    "claude",
    "claude-desktop",
    "codex",
    "gemini",
    "grokbuild",
    "opencode",
    "openclaw",
    "hermes",
    "pi",
    "mcode",
    "kimi",
    "dsh",
    "omp",
    "workbuddy",
    "zcode",
    "stepcode",
];

/// cc-switch prompt 资源允许的目标应用枚举（上游 parser.rs:269–283）。
pub const CC_PROMPT_APPS: [&str; 12] = [
    "claude",
    "codex",
    "gemini",
    "agy",
    "grokbuild",
    "opencode",
    "openclaw",
    "hermes",
    "pi",
    "mcode",
    "copilot",
    "stepcode",
];

/// cc-switch MCP 资源允许的应用枚举（上游 parser.rs:357–380）。
pub const CC_MCP_APPS: [&str; 21] = [
    "claude",
    "codex",
    "gemini",
    "agy",
    "grokbuild",
    "grok",
    "opencode",
    "openclaw",
    "hermes",
    "mcode",
    "pi",
    "kimi",
    "dsh",
    "omp",
    "copilot",
    "workbuddy",
    "work-buddy",
    "codebuddy",
    "zcode",
    "qoder",
    "stepcode",
];

/// 这些应用的链接必须带 `model`（上游 parser.rs:148–151）。
pub const CC_MODEL_REQUIRED_APPS: [&str; 8] =
    ["pi", "mcode", "kimi", "dsh", "omp", "workbuddy", "zcode", "stepcode"];

/// 已知的 cc-switch 资源类型（上游 parser.rs:60–63）。
pub const CC_RESOURCES: [&str; 4] = ["provider", "prompt", "mcp", "skill"];

/// 深链来源 scheme。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceScheme {
    /// `magpie://`
    Magpie,
    /// `ccswitch://`
    CcSwitch,
    /// 本仓自有 `buddy-switch://`（预留，解析走同一份参数契约）。
    BuddySwitch,
}

impl SourceScheme {
    /// scheme 字符串 → 枚举；未知 scheme 返回 `None`。
    pub fn from_str(scheme: &str) -> Option<Self> {
        match scheme {
            "magpie" => Some(Self::Magpie),
            "ccswitch" => Some(Self::CcSwitch),
            "buddy-switch" => Some(Self::BuddySwitch),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// 解析错误
// ---------------------------------------------------------------------------

/// 深链解析 / 校验失败的结构化错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeeplinkError {
    /// 不是合法 URL（缺少 scheme / 结构损坏）。
    MalformedUrl(String),
    /// scheme 不在已知集合内。
    UnknownScheme(String),
    /// 协议版本 / 路径 / 资源类型不支持。
    Unsupported(String),
    /// 缺少必填参数。
    MissingParam(String),
    /// 参数取值不合法（枚举、URL 形状、形状校验失败）。
    InvalidParam(String),
}

impl std::fmt::Display for DeeplinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeeplinkError::MalformedUrl(d) => write!(f, "深链 URL 损坏：{d}"),
            DeeplinkError::UnknownScheme(s) => write!(f, "未知 scheme：{s}"),
            DeeplinkError::Unsupported(d) => write!(f, "不支持的深链：{d}"),
            DeeplinkError::MissingParam(p) => write!(f, "缺少必填参数：{p}"),
            DeeplinkError::InvalidParam(d) => write!(f, "参数不合法：{d}"),
        }
    }
}

impl std::error::Error for DeeplinkError {}

// ---------------------------------------------------------------------------
// 纯函数：query pairs 解析（无 regex；`+` 还原空格；百分号解码）
// ---------------------------------------------------------------------------

/// 解析查询串 / fragment 为有序键值对。
///
/// 规则对齐 `url.Values`：按 `&` 切分；每段第一个 `=` 分隔键值；键值都做百分号解码，
/// 表单编码里的 `+` 还原为空格（上游 query 解析同样如此）。空段跳过；重复键后者覆盖。
pub fn parse_query_pairs(raw: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for segment in raw.split('&') {
        if segment.is_empty() {
            continue;
        }
        let (key, value) = match segment.split_once('=') {
            Some((k, v)) => (k, v),
            None => (segment, ""),
        };
        let key = form_decode(key);
        let value = form_decode(value);
        out.insert(key, value);
    }
    out
}

/// 表单解码：先把 `+` 换成空格，再做百分号解码；解码失败保留原字符段（宽松，不阻断解析）。
fn form_decode(raw: &str) -> String {
    let plus_space: String = raw.chars().map(|c| if c == '+' { ' ' } else { c }).collect();
    urlencoding::decode(&plus_space)
        .map(|cow| cow.into_owned())
        .unwrap_or(plus_space)
}

/// 拆分 URL 的 scheme / 主机 / 路径 / query / fragment。
///
/// 不依赖 `url` crate：`scheme:` 之后的 `//authority`；`?` 起为 query；`#` 起为 fragment。
/// 返回 `(scheme, authority, path, query, fragment)`。
fn split_url(url: &str) -> Result<(String, String, String, String, String), DeeplinkError> {
    let (scheme, rest) = url
        .split_once(':')
        .ok_or_else(|| DeeplinkError::MalformedUrl("缺少 scheme:".to_string()))?;
    let fragment = match rest.rsplit_once('#') {
        Some((head, frag)) => (head, frag.to_string()),
        None => (rest, String::new()),
    };
    let (before_frag, fragment) = fragment;
    let (authority_path, query) = match before_frag.split_once('?') {
        Some((ap, q)) => (ap, q.to_string()),
        None => (before_frag, String::new()),
    };
    let authority_path = authority_path.strip_prefix("//").unwrap_or(authority_path);
    let (authority, path) = match authority_path.split_once('/') {
        Some((host, p)) => (host.to_string(), format!("/{p}")),
        None => (authority_path.to_string(), String::from("/")),
    };
    Ok((scheme.to_string(), authority, path, query, fragment))
}

/// 校验一个字符串是 http/https URL（对齐上游 `validate_url`；无 `url` crate，手写 scheme 判定）。
pub fn validate_http_url(value: &str, field: &str) -> Result<(), DeeplinkError> {
    let lower = value.trim().to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(DeeplinkError::InvalidParam(format!(
            "{field} 仅允许 http/https，实际：{value}"
        )));
    }
    Ok(())
}

/// 内置图标名形状：小写字母 / 数字 / `-` `_` `.`，≤64 字符（上游 parser.rs:73–79）。
fn is_builtin_icon_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

/// NPM 包名形状（上游 `internal/plugin/link.go` `pkgName` 正则的手写等价）：
/// 可选 `@scope/`，随后为小写字母 / 数字 / `.` `_` `~` `-`。
pub fn is_npm_package_name(name: &str) -> bool {
    let (scope, local) = match name.split_once('/') {
        Some((s, l)) => (Some(s), l),
        None => (None, name),
    };
    if let Some(scope) = scope {
        if !scope.starts_with('@') || scope.len() < 2 {
            return false;
        }
        if !is_npm_name_part(&scope[1..]) {
            return false;
        }
    }
    !name.is_empty() && is_npm_name_part(local)
}

fn is_npm_name_part(part: &str) -> bool {
    !part.is_empty()
        && part.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '~' | '-'))
}

/// 掩码密钥：保留 `sk-` 前缀与末 4 位，中段替换为 `****`。
pub fn mask_secret(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return String::from("(空)");
    }
    let (prefix, body) = match trimmed.strip_prefix("sk-") {
        Some(rest) => ("sk-", rest),
        None => ("", trimmed),
    };
    if body.len() <= 4 {
        return format!("{prefix}****");
    }
    let tail = &body[body.len() - 4..];
    format!("{prefix}****{tail}")
}

// ---------------------------------------------------------------------------
// Magpie 提供商深链
// ---------------------------------------------------------------------------

/// Magpie `magpie://provider?...` 解析结果。
///
/// 字段一一对应上游 17 个查询键；未出现的键为 `None`。`models` / `keys` 等多值字段
/// 上游以逗号 / 数组形式出现，这里保留原始字符串，归一化交导入层。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MagpieProviderLink {
    pub preset: Option<String>,
    pub region: Option<String>,
    pub name: Option<String>,
    pub id: Option<String>,
    pub key: Option<String>,
    pub chat: Option<String>,
    pub responses: Option<String>,
    pub anthropic: Option<String>,
    pub gemini: Option<String>,
    pub models: Option<String>,
    pub catalog: Option<String>,
    pub website: Option<String>,
    pub keys: Option<String>,
    pub icon: Option<String>,
    pub balance: Option<String>,
    pub balance_path: Option<String>,
    pub balance_method: Option<String>,
}

fn take(map: &BTreeMap<String, String>, key: &str) -> Option<String> {
    let v = map.get(key).cloned();
    v.filter(|s| !s.is_empty())
}

impl MagpieProviderLink {
    /// 从 query pairs 构造（纯函数，便于单测 fragment 与 query 共用）。
    fn from_pairs(map: &BTreeMap<String, String>) -> Self {
        Self {
            preset: take(map, "preset"),
            region: take(map, "region"),
            name: take(map, "name"),
            id: take(map, "id"),
            key: take(map, "key"),
            chat: take(map, "chat"),
            responses: take(map, "responses"),
            anthropic: take(map, "anthropic"),
            gemini: take(map, "gemini"),
            models: take(map, "models"),
            catalog: take(map, "catalog"),
            website: take(map, "website"),
            keys: take(map, "keys"),
            icon: take(map, "icon"),
            balance: take(map, "balance"),
            balance_path: take(map, "balance_path"),
            balance_method: take(map, "balance_method"),
        }
    }

    /// 非空字段个数（供预览与测试断言）。
    pub fn field_count(&self) -> usize {
        let opts = [
            &self.preset,
            &self.region,
            &self.name,
            &self.id,
            &self.key,
            &self.chat,
            &self.responses,
            &self.anthropic,
            &self.gemini,
            &self.models,
            &self.catalog,
            &self.website,
            &self.keys,
            &self.icon,
            &self.balance,
            &self.balance_path,
            &self.balance_method,
        ];
        opts.iter().filter(|o| o.is_some()).count()
    }
}

/// 解析上游规范 `magpie://import?...` 深链（同时向后兼容本仓历史 `magpie://provider?...`）。
pub fn parse_magpie_provider(url: &str) -> Result<MagpieProviderLink, DeeplinkError> {
    let (scheme, authority, path, query, fragment) = split_url(url)?;
    if scheme != "magpie" {
        return Err(DeeplinkError::UnknownScheme(scheme));
    }
    // 上游 `internal/provider/importurl.go` ParseImport 规范 action 为 `import`（`magpie://import?`）；
    // 同时接受 `magpie:///import?` 与本仓历史 `magpie://provider?`，既有调用方零回退。
    let _kind = match (authority.as_str(), path.as_str()) {
        ("import", "/") | ("", "/import") => "import",
        ("provider", "/") => "provider",
        _ => {
            return Err(DeeplinkError::Unsupported(format!(
                "magpie://{authority}{path}（上游规范链接以 magpie://import? 开头）"
            )))
        }
    };
    // 网页入口 fragment 与原生 query 同契约：fragment 非空时优先 fragment，否则 query。
    let raw = if !fragment.is_empty() { &fragment } else { &query };
    let map = parse_query_pairs(raw);
    let link = MagpieProviderLink::from_pairs(&map);
    if link.name.is_none() && link.preset.is_none() {
        return Err(DeeplinkError::MissingParam("name（或 preset）".to_string()));
    }
    if let Some(website) = &link.website {
        validate_http_url(website, "website")?;
    }
    Ok(link)
}

/// 解析网页入口 `https://usemagpie.ai/import#<query>` 的 fragment（与原生 query 同契约，
/// 上游 fragment 不做 base64/gzip 压缩）。
pub fn parse_magpie_fragment(fragment: &str) -> Result<MagpieProviderLink, DeeplinkError> {
    let map = parse_query_pairs(fragment);
    let link = MagpieProviderLink::from_pairs(&map);
    if link.name.is_none() && link.preset.is_none() {
        return Err(DeeplinkError::MissingParam("name（或 preset）".to_string()));
    }
    if let Some(website) = &link.website {
        validate_http_url(website, "website")?;
    }
    Ok(link)
}

/// 解析 `magpie://plugin?<name>` 插件深链（上游 `internal/plugin/link.go`）。
pub fn parse_magpie_plugin(url: &str) -> Result<String, DeeplinkError> {
    let (scheme, authority, _path, query, fragment) = split_url(url)?;
    if scheme != "magpie" {
        return Err(DeeplinkError::UnknownScheme(scheme));
    }
    if authority != "plugin" {
        return Err(DeeplinkError::Unsupported(format!("magpie://{authority}")));
    }
    let raw = if !fragment.is_empty() { &fragment } else { &query };
    let map = parse_query_pairs(raw);
    let name = map
        .get("name")
        .cloned()
        .ok_or_else(|| DeeplinkError::MissingParam("name".to_string()))?;
    if !is_npm_package_name(&name) {
        return Err(DeeplinkError::InvalidParam(format!("非法插件包名：{name}")));
    }
    Ok(name)
}

// ---------------------------------------------------------------------------
// cc-switch 深链
// ---------------------------------------------------------------------------

/// cc-switch 资源类型（上游 parser.rs:60–63）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CcResource {
    #[default]
    Provider,
    Prompt,
    Mcp,
    Skill,
}

impl CcResource {
    fn as_str(self) -> &'static str {
        match self {
            CcResource::Provider => "provider",
            CcResource::Prompt => "prompt",
            CcResource::Mcp => "mcp",
            CcResource::Skill => "skill",
        }
    }
    fn from_str(raw: &str) -> Option<Self> {
        match raw {
            "provider" => Some(Self::Provider),
            "prompt" => Some(Self::Prompt),
            "mcp" => Some(Self::Mcp),
            "skill" => Some(Self::Skill),
            _ => None,
        }
    }
}

/// cc-switch `ccswitch://v1/import` 解析结果（字段对齐上游 `DeepLinkImportRequest`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CcSwitchRequest {
    pub version: String,
    pub resource: CcResource,
    pub app: Option<String>,
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub homepage: Option<String>,
    pub endpoint: Option<String>,
    pub api_key: Option<String>,
    pub icon: Option<String>,
    pub model: Option<String>,
    pub notes: Option<String>,
    pub haiku_model: Option<String>,
    pub sonnet_model: Option<String>,
    pub opus_model: Option<String>,
    pub fable_model: Option<String>,
    pub api_format: Option<String>,
    pub content: Option<String>,
    pub description: Option<String>,
    pub apps: Option<String>,
    pub repo: Option<String>,
    pub directory: Option<String>,
    pub branch: Option<String>,
    pub config: Option<String>,
    pub config_format: Option<String>,
    pub icon_url: Option<String>,
    pub usage_enabled: Option<bool>,
    pub usage_script: Option<String>,
    pub usage_api_key: Option<String>,
    pub usage_base_url: Option<String>,
    pub usage_access_token: Option<String>,
    pub usage_user_id: Option<String>,
    pub usage_auto_interval: Option<u64>,
}

fn parse_bool(v: &str) -> Option<bool> {
    match v {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

fn ensure_enum(value: &str, allowed: &[&str], field: &str) -> Result<(), DeeplinkError> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        Err(DeeplinkError::InvalidParam(format!("{field} 取值非法：{value}")))
    }
}

/// 解析 `ccswitch://v1/import?resource=...`（上游 parser.rs 全部分支）。
pub fn parse_ccswitch(url: &str) -> Result<CcSwitchRequest, DeeplinkError> {
    let (scheme, host, path, query, _fragment) = split_url(url)?;
    if scheme != "ccswitch" {
        return Err(DeeplinkError::UnknownScheme(scheme));
    }
    if host != "v1" {
        return Err(DeeplinkError::Unsupported(format!("协议版本：{host}")));
    }
    if path != "/import" {
        return Err(DeeplinkError::Unsupported(format!("路径：{path}")));
    }
    let map = parse_query_pairs(&query);
    let resource_raw = map
        .get("resource")
        .cloned()
        .ok_or_else(|| DeeplinkError::MissingParam("resource".to_string()))?;
    let resource = CcResource::from_str(&resource_raw)
        .ok_or_else(|| DeeplinkError::InvalidParam(format!("未知资源类型：{resource_raw}")))?;

    match resource {
        CcResource::Provider => parse_provider(&map),
        CcResource::Prompt => parse_prompt(&map),
        CcResource::Mcp => parse_mcp(&map),
        CcResource::Skill => parse_skill(&map),
    }
}

fn parse_provider(map: &BTreeMap<String, String>) -> Result<CcSwitchRequest, DeeplinkError> {
    let app = map
        .get("app")
        .cloned()
        .ok_or_else(|| DeeplinkError::MissingParam("app".to_string()))?;
    ensure_enum(&app, &CC_PROVIDER_APPS, "app")?;
    let name = map
        .get("name")
        .cloned()
        .ok_or_else(|| DeeplinkError::MissingParam("name".to_string()))?;

    let homepage = take(map, "homepage");
    let endpoint = take(map, "endpoint");
    let api_key = take(map, "apiKey");

    if let Some(homepage) = &homepage {
        validate_http_url(homepage, "homepage")?;
    }
    if let Some(endpoint) = &endpoint {
        for (i, ep) in endpoint.split(',').enumerate() {
            let trimmed = ep.trim();
            if !trimmed.is_empty() {
                validate_http_url(trimmed, &format!("endpoint[{i}]"))?;
            }
        }
    }

    let model = take(map, "model");
    if CC_MODEL_REQUIRED_APPS.contains(&app.as_str()) && model.as_deref().map(str::trim).is_none() {
        return Err(DeeplinkError::InvalidParam(format!(
            "{app} 提供商必须带 model"
        )));
    }

    // 上游明确拒绝 configUrl（远程配置尚未实现）。
    if map.contains_key("configUrl") {
        return Err(DeeplinkError::InvalidParam(
            "configUrl 尚未支持；请用内联 config（Base64）".to_string(),
        ));
    }

    let icon = map
        .get("icon")
        .map(|v| v.trim().to_lowercase())
        .filter(|v| is_builtin_icon_name(v));
    let icon_url = take(map, "iconUrl").and_then(|v| {
        validate_http_url(&v, "iconUrl").ok().map(|_| v)
    });

    if let Some(ubu) = take(map, "usageBaseUrl") {
        validate_http_url(ubu.trim(), "usageBaseUrl")?;
    }

    Ok(CcSwitchRequest {
        version: String::from("v1"),
        resource: CcResource::Provider,
        app: Some(app),
        name: Some(name),
        enabled: map.get("enabled").map(|v| parse_bool(v)).flatten(),
        homepage,
        endpoint,
        api_key,
        icon,
        model,
        notes: take(map, "notes"),
        haiku_model: take(map, "haikuModel"),
        sonnet_model: take(map, "sonnetModel"),
        opus_model: take(map, "opusModel"),
        fable_model: take(map, "fableModel"),
        api_format: take(map, "apiFormat"),
        config: take(map, "config"),
        config_format: take(map, "configFormat"),
        icon_url,
        usage_enabled: map.get("usageEnabled").map(|v| parse_bool(v)).flatten(),
        usage_script: take(map, "usageScript"),
        usage_api_key: take(map, "usageApiKey"),
        usage_base_url: take(map, "usageBaseUrl"),
        usage_access_token: take(map, "usageAccessToken"),
        usage_user_id: take(map, "usageUserId"),
        usage_auto_interval: map
            .get("usageAutoInterval")
            .and_then(|v| v.parse::<u64>().ok()),
        ..Default::default()
    })
}

fn parse_prompt(map: &BTreeMap<String, String>) -> Result<CcSwitchRequest, DeeplinkError> {
    let app = map
        .get("app")
        .cloned()
        .ok_or_else(|| DeeplinkError::MissingParam("app".to_string()))?;
    ensure_enum(&app, &CC_PROMPT_APPS, "app")?;
    let name = map
        .get("name")
        .cloned()
        .ok_or_else(|| DeeplinkError::MissingParam("name".to_string()))?;
    let content = map
        .get("content")
        .cloned()
        .ok_or_else(|| DeeplinkError::MissingParam("content".to_string()))?;
    Ok(CcSwitchRequest {
        version: String::from("v1"),
        resource: CcResource::Prompt,
        app: Some(app),
        name: Some(name),
        enabled: map.get("enabled").map(|v| parse_bool(v)).flatten(),
        content: Some(content),
        description: take(map, "description"),
        ..Default::default()
    })
}

fn parse_mcp(map: &BTreeMap<String, String>) -> Result<CcSwitchRequest, DeeplinkError> {
    let apps = map
        .get("apps")
        .cloned()
        .ok_or_else(|| DeeplinkError::MissingParam("apps".to_string()))?;
    for app in apps.split(',') {
        ensure_enum(app.trim(), &CC_MCP_APPS, "apps")?;
    }
    let config = map
        .get("config")
        .cloned()
        .ok_or_else(|| DeeplinkError::MissingParam("config".to_string()))?;
    Ok(CcSwitchRequest {
        version: String::from("v1"),
        resource: CcResource::Mcp,
        apps: Some(apps),
        enabled: map.get("enabled").map(|v| parse_bool(v)).flatten(),
        config: Some(config),
        config_format: Some(String::from("json")),
        ..Default::default()
    })
}

fn parse_skill(map: &BTreeMap<String, String>) -> Result<CcSwitchRequest, DeeplinkError> {
    let repo = map
        .get("repo")
        .cloned()
        .ok_or_else(|| DeeplinkError::MissingParam("repo".to_string()))?;
    let parts: Vec<&str> = repo.split('/').collect();
    if parts.len() != 2 || parts.iter().any(|p| p.is_empty()) {
        return Err(DeeplinkError::InvalidParam(format!(
            "repo 期望 owner/name，实际：{repo}"
        )));
    }
    Ok(CcSwitchRequest {
        version: String::from("v1"),
        resource: CcResource::Skill,
        repo: Some(repo),
        directory: take(map, "directory"),
        branch: take(map, "branch"),
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------
// 统一解析入口与预览
// ---------------------------------------------------------------------------

/// 解析后的统一深链。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ParsedLink {
    MagpieProvider(MagpieProviderLink),
    MagpiePlugin(String),
    CcSwitch(CcSwitchRequest),
}

/// 统一解析入口：按 scheme 分派到对应上游解析器。
pub fn parse(url: &str) -> Result<ParsedLink, DeeplinkError> {
    let (scheme, _, _, _, _) = split_url(url)?;
    match scheme.as_str() {
        "magpie" => {
            // 先试 plugin，再试 provider；两者 authority 不同。
            if url.strip_prefix("magpie://plugin").is_some() {
                parse_magpie_plugin(url).map(ParsedLink::MagpiePlugin)
            } else {
                parse_magpie_provider(url).map(ParsedLink::MagpieProvider)
            }
        }
        "ccswitch" => parse_ccswitch(url).map(ParsedLink::CcSwitch),
        other => Err(DeeplinkError::UnknownScheme(other.to_string())),
    }
}

/// 导入预览（敏感字段掩码；不回显明文密钥）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImportPreview {
    pub scheme: &'static str,
    pub resource: String,
    pub app: Option<String>,
    pub name: Option<String>,
    pub masked_secret: Option<String>,
    pub field_count: usize,
    pub summary: String,
}

/// 对一条已解析深链生成预览。
pub fn preview(link: &ParsedLink) -> ImportPreview {
    match link {
        ParsedLink::MagpieProvider(p) => ImportPreview {
            scheme: "magpie",
            resource: "provider".to_string(),
            app: p.region.clone(),
            name: p.name.clone(),
            masked_secret: p.key.as_deref().map(mask_secret),
            field_count: p.field_count(),
            summary: format!(
                "Magpie 提供商「{}」（预设 {}）",
                p.name.as_deref().unwrap_or("未命名"),
                p.preset.as_deref().unwrap_or("-")
            ),
        },
        ParsedLink::MagpiePlugin(name) => ImportPreview {
            scheme: "magpie",
            resource: "plugin".to_string(),
            app: None,
            name: Some(name.clone()),
            masked_secret: None,
            field_count: 1,
            summary: format!("Magpie 插件「{name}」"),
        },
        ParsedLink::CcSwitch(req) => ImportPreview {
            scheme: "ccswitch",
            resource: req.resource.as_str().to_string(),
            app: req.app.clone(),
            name: req.name.clone(),
            masked_secret: req.api_key.as_deref().map(mask_secret),
            field_count: cc_field_count(req),
            summary: format!(
                "cc-switch {}「{}」",
                req.resource.as_str(),
                req.name.as_deref().or(req.repo.as_deref()).unwrap_or("未命名")
            ),
        },
    }
}

fn cc_field_count(req: &CcSwitchRequest) -> usize {
    let opts: [Option<&String>; 22] = [
        req.app.as_ref(),
        req.name.as_ref(),
        req.homepage.as_ref(),
        req.endpoint.as_ref(),
        req.api_key.as_ref(),
        req.icon.as_ref(),
        req.model.as_ref(),
        req.notes.as_ref(),
        req.haiku_model.as_ref(),
        req.sonnet_model.as_ref(),
        req.opus_model.as_ref(),
        req.fable_model.as_ref(),
        req.api_format.as_ref(),
        req.content.as_ref(),
        req.description.as_ref(),
        req.apps.as_ref(),
        req.repo.as_ref(),
        req.directory.as_ref(),
        req.branch.as_ref(),
        req.config.as_ref(),
        req.config_format.as_ref(),
        req.usage_script.as_ref(),
    ];
    opts.iter().filter(|o| o.is_some()).count()
}

// ---------------------------------------------------------------------------
// 测试（拆文件：fusion_deeplink_data/tests_deeplink.rs）
// ---------------------------------------------------------------------------

#[cfg(test)]
#[path = "fusion_deeplink_data/tests_deeplink.rs"]
mod deeplink_tests;
