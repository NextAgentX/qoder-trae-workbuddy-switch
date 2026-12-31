//! P6 · 供应商导入（cc-switch / Claude Code / Codex / Alma / 剪贴板 / 导入链接）。
//!
//! ## 合规口径（红线）
//! - **只读来源**：只读取其它应用的配置文件 / 只读 SQLite，绝不写回、不修改源文件；
//! - **不碰授权账号**：只调用既有 `providers::save` 写 Provider 台账，绝不写授权账号 /
//!   凭据存储；不读取 Codex `auth.json` 等登录态凭据；
//! - **预览脱敏**：预览 / 导入响应只回 `apiKeyMasked`，明文密钥不进响应 / 错误信息；
//! - **失败降级**：单源缺失 / 损坏 / 未知内容只回可读状态（`not_found` / `empty` /
//!   `parse_error`），不 panic、不拖累其它来源；
//! - **id 冲突跳过**：应用导入时若台账已存在同 id 供应商，跳过并报告，不覆盖已有记录。
//!
//! 参考实现：magpie `internal/provider/importapps.go`、`import_codex.go`、`importurl.go`。
//! 外链协议（系统级 `magpie://` 注册 / add-to-magpie 网页）明确不做：`link` 源只解析
//! 用户显式粘贴的导入链接文本。

use crate::modules::{config, jsonutil, providers};
// 预设表是独立模块 `modules::providers_presets`（只编译一份，避免 #[path] 重复测试）。
use crate::modules::providers_presets as presets;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const SOURCE_CC_SWITCH: &str = "cc-switch";
pub const SOURCE_CLAUDE_CODE: &str = "claude-code";
pub const SOURCE_CODEX: &str = "codex";
pub const SOURCE_ALMA: &str = "alma";
pub const SOURCE_CLIPBOARD: &str = "clipboard";
pub const SOURCE_LINK: &str = "link";

/// 支持的全部导入来源（顺序即前端选择器顺序）。
pub const SOURCES: [&str; 6] = [
    SOURCE_CC_SWITCH,
    SOURCE_CLAUDE_CODE,
    SOURCE_CODEX,
    SOURCE_ALMA,
    SOURCE_CLIPBOARD,
    SOURCE_LINK,
];

fn preset_by_id(id: &str) -> Option<&'static presets::ProviderPreset> {
    presets::all().iter().find(|preset| preset.id == id)
}

fn label_of(source: &str) -> &'static str {
    match source {
        SOURCE_CC_SWITCH => "CC Switch",
        SOURCE_CLAUDE_CODE => "Claude Code",
        SOURCE_CODEX => "Codex",
        SOURCE_ALMA => "Alma",
        SOURCE_CLIPBOARD => "剪贴板",
        SOURCE_LINK => "导入链接",
        _ => "未知来源",
    }
}

/// 校验来源枚举；未知来源返回稳定码错误。
pub fn normalize_source(source: &str) -> Result<&'static str, String> {
    let trimmed = source.trim().to_ascii_lowercase();
    SOURCES
        .iter()
        .copied()
        .find(|known| *known == trimmed)
        .ok_or_else(|| {
            providers::coded_error(
                "providers_import_unknown_source",
                format!("未知的导入来源：{source}"),
            )
        })
}

/// 可注入的文件系统 / 剪贴板环境。生产走 [`ProvidersImportEnv::from_env`]；
/// 测试用 [`ProvidersImportEnv::new`] 指向临时目录并注入剪贴板 / 链接文本，
/// 避免读真实用户目录、避免并发污染环境变量。
#[derive(Debug, Clone)]
pub struct ProvidersImportEnv {
    home: PathBuf,
    config_dir: Option<PathBuf>,
    cc_switch_dir: Option<PathBuf>,
    claude_dir: Option<PathBuf>,
    codex_dir: Option<PathBuf>,
    alma_dir: Option<PathBuf>,
    clipboard: Option<String>,
    link: Option<String>,
}

impl ProvidersImportEnv {
    /// 从真实进程环境解析（对齐 magpie：`CLAUDE_CONFIG_DIR` / `CODEX_HOME` /
    /// `os.UserConfigDir()/alma` / `~/.cc-switch`）。
    pub fn from_env() -> Self {
        Self {
            home: config::home_dir(),
            config_dir: dirs::config_dir(),
            cc_switch_dir: None,
            claude_dir: env_opt("CLAUDE_CONFIG_DIR").map(PathBuf::from),
            codex_dir: env_opt("CODEX_HOME").map(PathBuf::from),
            alma_dir: None,
            clipboard: None,
            link: None,
        }
    }

    /// 测试 / 注入专用：全部目录回落 `home` 下的默认位置。
    pub fn new(home: PathBuf) -> Self {
        Self {
            home,
            config_dir: None,
            cc_switch_dir: None,
            claude_dir: None,
            codex_dir: None,
            alma_dir: None,
            clipboard: None,
            link: None,
        }
    }

    pub fn with_config_dir(mut self, dir: PathBuf) -> Self {
        self.config_dir = Some(dir);
        self
    }

    pub fn with_cc_switch_dir(mut self, dir: PathBuf) -> Self {
        self.cc_switch_dir = Some(dir);
        self
    }

    pub fn with_claude_dir(mut self, dir: PathBuf) -> Self {
        self.claude_dir = Some(dir);
        self
    }

    pub fn with_codex_dir(mut self, dir: PathBuf) -> Self {
        self.codex_dir = Some(dir);
        self
    }

    pub fn with_alma_dir(mut self, dir: PathBuf) -> Self {
        self.alma_dir = Some(dir);
        self
    }

    pub fn with_clipboard(mut self, text: impl Into<String>) -> Self {
        self.clipboard = Some(text.into());
        self
    }

    pub fn with_link(mut self, link: impl Into<String>) -> Self {
        self.link = Some(link.into());
        self
    }

    /// 前端粘贴文本注入：`clipboard` 源写入剪贴板槽，`link` 源写入链接槽。
    pub fn with_input_text(mut self, source: &str, text: Option<&str>) -> Self {
        let Some(text) = text else { return self };
        match source {
            SOURCE_CLIPBOARD => self.clipboard = Some(text.to_string()),
            SOURCE_LINK => self.link = Some(text.to_string()),
            _ => {}
        }
        self
    }
}

fn env_opt(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn cc_switch_dir(e: &ProvidersImportEnv) -> PathBuf {
    e.cc_switch_dir
        .clone()
        .unwrap_or_else(|| e.home.join(".cc-switch"))
}

fn claude_dir(e: &ProvidersImportEnv) -> PathBuf {
    e.claude_dir
        .clone()
        .unwrap_or_else(|| e.home.join(".claude"))
}

fn codex_dir(e: &ProvidersImportEnv) -> PathBuf {
    e.codex_dir
        .clone()
        .unwrap_or_else(|| e.home.join(".codex"))
}

fn alma_dir(e: &ProvidersImportEnv) -> PathBuf {
    if let Some(dir) = &e.alma_dir {
        return dir.clone();
    }
    let config_dir = e
        .config_dir
        .clone()
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| e.home.join(".config"));
    config_dir.join("alma")
}

/// CC Switch 路径：优先只读数据库（新版），其次旧版 `config.json`（对齐 magpie）。
fn cc_switch_path(e: &ProvidersImportEnv) -> PathBuf {
    let dir = cc_switch_dir(e);
    let db = dir.join("cc-switch.db");
    if db.exists() {
        return db;
    }
    let json = dir.join("config.json");
    if json.exists() {
        return json;
    }
    db
}

fn claude_settings_path(e: &ProvidersImportEnv) -> PathBuf {
    claude_dir(e).join("settings.json")
}

fn codex_config_path(e: &ProvidersImportEnv) -> PathBuf {
    codex_dir(e).join("config.toml")
}

fn alma_db_path(e: &ProvidersImportEnv) -> PathBuf {
    alma_dir(e).join("chat_threads.db")
}

fn display_path(e: &ProvidersImportEnv, abs: &Path) -> String {
    abs.strip_prefix(&e.home)
        .map(|p| format!("~/{}", p.display()))
        .unwrap_or_else(|_| abs.display().to_string())
}

// ---------------------------------------------------------------------------
// 候选与解析结果
// ---------------------------------------------------------------------------

/// 内部候选；明文 key 只在内存中保留到落库，对外一律走 `preview_value`（掩码）。
#[derive(Debug, Clone)]
struct ParsedCandidate {
    source: String,
    /// 来源内稳定引用（文件条目 id / `app/id` / 链接 slug）。
    ref_id: String,
    /// 链接显式指定的 id（已 slug 化）；为空时用来源哈希稳定 id。
    explicit_id: Option<String>,
    name: String,
    base_url: String,
    api_format: String,
    key: String,
    models: Vec<String>,
    /// 来源展示标签（如 `CC Switch · Codex`）。
    from: String,
}

impl ParsedCandidate {
    fn provider_id(&self) -> String {
        if let Some(id) = self.explicit_id.as_deref().filter(|id| !id.is_empty()) {
            return id.to_string();
        }
        stable_id(&self.source, &self.ref_id, &self.base_url)
    }

    fn preview_value(&self) -> Value {
        json!({
            "id": self.provider_id(),
            "name": self.name,
            "baseUrl": self.base_url,
            "apiFormat": self.api_format,
            "apiKeyMasked": providers::mask_secret(&self.key),
            "models": self.models,
            "from": self.from,
            "ref": self.ref_id,
        })
    }
}

#[derive(Debug, Clone, Default)]
struct ParseOutcome {
    candidates: Vec<ParsedCandidate>,
    skipped: Vec<Value>,
}

impl ParseOutcome {
    fn push_skipped(&mut self, name: &str, reason: impl Into<String>) {
        self.skipped.push(json!({ "name": name, "reason": reason.into() }));
    }
}

/// FNV-1a 64 → 12 位十六进制：同来源 / 同原始 id / 同地址得到稳定 id；
/// `import-<source>-<hash>` 不与内置保留命名空间冲突。
fn stable_id(source: &str, raw_id: &str, base_url: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in format!("{source}\0{raw_id}\0{base_url}").bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("import-{source}-{hash:012x}")
}

// ---------------------------------------------------------------------------
// 通用小工具
// ---------------------------------------------------------------------------

/// 剥掉 manifest 里常见端点后缀（与 local_cli_import 的 normalize_base_url 同口径）。
fn strip_endpoint_suffix(input: &str) -> String {
    let trimmed = input.trim().trim_end_matches('/');
    let stripped = trimmed
        .strip_suffix("/chat/completions")
        .or_else(|| trimmed.strip_suffix("/responses"))
        .or_else(|| trimmed.strip_suffix("/messages"))
        .unwrap_or(trimmed);
    stripped.trim_end_matches('/').to_string()
}

/// Anthropic 端点常带 `/v1/messages`，本仓 anthropic 预设 base 不带 `/v1`。
fn anthropic_base(input: &str) -> String {
    let cleaned = strip_endpoint_suffix(input);
    cleaned
        .strip_suffix("/v1")
        .unwrap_or(&cleaned)
        .trim_end_matches('/')
        .to_string()
}

fn host_of(url: &str) -> String {
    let after_scheme = url
        .trim()
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(url.trim());
    after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_string()
}

fn valid_http_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://")) && !host_of(url).is_empty()
}

fn clean_models(raw: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw {
        let trimmed = item.trim();
        if trimmed.is_empty() || out.iter().any(|existing| existing == trimmed) {
            continue;
        }
        out.push(trimmed.to_string());
    }
    out
}

/// 去掉 JSONC 注释与尾逗号（CC Switch / Claude Code settings 允许注释）。
fn strip_jsonc(input: &str) -> String {
    let raw = input.trim_start_matches('\u{feff}');
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;
    while i < chars.len() {
        let ch = chars[i];
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        out.push(ch);
        i += 1;
    }
    // 去尾逗号：`,` 后面（忽略空白）紧跟 `}` 或 `]` 时丢掉逗号。
    let chars: Vec<char> = out.chars().collect();
    let mut cleaned = String::with_capacity(out.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;
    while i < chars.len() {
        let ch = chars[i];
        if in_string {
            cleaned.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            cleaned.push(ch);
            i += 1;
            continue;
        }
        if ch == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        cleaned.push(ch);
        i += 1;
    }
    cleaned
}

fn parse_jsonc_value(text: &str, label: &str) -> Result<Value, String> {
    serde_json::from_str(&strip_jsonc(text)).map_err(|error| format!("{label} JSON 解析失败：{error}"))
}

fn str_field(value: &Value, keys: &[&str]) -> String {
    for key in keys {
        if let Some(found) = jsonutil::opt_str(value, key) {
            if !found.trim().is_empty() {
                return found.trim().to_string();
            }
        }
    }
    String::new()
}

fn obj_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|inner| inner.is_object())
}

// ---------------------------------------------------------------------------
// CC Switch（`~/.cc-switch/cc-switch.db` 或旧版 `config.json`）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct CcEntry {
    id: String,
    app: String,
    name: String,
    website: Option<String>,
    settings: Value,
}

const CC_APPS: [(&str, &str); 8] = [
    ("claude", "Claude Code"),
    ("claude-desktop", "Claude Desktop"),
    ("codex", "Codex"),
    ("gemini", "Gemini CLI"),
    ("opencode", "OpenCode"),
    ("openclaw", "OpenClaw"),
    ("pi", "Pi"),
    ("hermes", "Hermes"),
];

fn cc_app_label(app: &str) -> String {
    CC_APPS
        .iter()
        .find(|(id, _)| *id == app)
        .map(|(_, label)| (*label).to_string())
        .unwrap_or_else(|| app.to_string())
}

fn parse_cc_switch_config_json(text: &str) -> Result<Vec<CcEntry>, String> {
    let value = parse_jsonc_value(text, "CC Switch config.json")?;
    let Some(root) = value.as_object() else {
        return Err("CC Switch config.json 顶层必须是对象".to_string());
    };
    let mut entries = Vec::new();
    for (app, section) in root {
        let Some(providers) = section.get("providers").and_then(Value::as_object) else {
            continue;
        };
        for (id, provider) in providers {
            let name = provider
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let settings = provider
                .get("settingsConfig")
                .cloned()
                .unwrap_or_else(|| Value::Object(Default::default()));
            let website = provider
                .get("websiteUrl")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .map(str::to_string);
            entries.push(CcEntry {
                id: id.clone(),
                app: app.clone(),
                name,
                website,
                settings,
            });
        }
    }
    entries.sort_by(|a, b| (a.app.as_str(), a.id.as_str()).cmp(&(b.app.as_str(), b.id.as_str())));
    Ok(entries)
}

fn parse_cc_switch_db(path: &Path) -> Result<Vec<CcEntry>, String> {
    let conn = open_sqlite_read_only(path)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, app_type, name, settings_config, COALESCE(website_url,''), COALESCE(category,'') \
             FROM providers ORDER BY app_type, COALESCE(sort_index, 0), created_at",
        )
        .map_err(|error| format!("CC Switch 数据库读取失败：{error}"))?;
    let rows = stmt
        .query_map([], |row| {
            let id: String = row.get(0)?;
            let app: String = row.get(1)?;
            let name: String = row.get(2)?;
            let raw: Option<String> = row.get(3)?;
            let website: String = row.get(4)?;
            Ok((id, app, name, raw, website))
        })
        .map_err(|error| format!("CC Switch 数据库查询失败：{error}"))?;
    let mut entries = Vec::new();
    for row in rows.flatten() {
        let (id, app, name, raw, website) = row;
        let settings = raw
            .as_deref()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .unwrap_or_else(|| Value::Object(Default::default()));
        entries.push(CcEntry {
            id,
            app,
            name: name.trim().to_string(),
            website: Some(website).filter(|url| !url.trim().is_empty()),
            settings,
        });
    }
    Ok(entries)
}

/// 把一条 CC Switch 条目转成候选：`Ok(Some)` 成功、`Ok(None)` 无效忽略、
/// `Err(reason)` 显式跳过（带可读原因）。
fn cc_switch_candidate(entry: &CcEntry) -> Result<Option<ParsedCandidate>, String> {
    let from = format!("CC Switch · {}", cc_app_label(&entry.app));
    let ref_id = format!("{}/{}", entry.app, entry.id);
    let settings = &entry.settings;
    let env = obj_field(settings, "env");
    let env_str = |keys: &[&str]| -> String {
        env.map(|env| str_field(env, keys)).unwrap_or_default()
    };
    match entry.app.as_str() {
        "claude" | "claude-desktop" => {
            let mut base = env_str(&["ANTHROPIC_BASE_URL"]);
            let key = env_str(&["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY"]);
            if base.is_empty() && key.is_empty() {
                return Err("仅为官方登录配置（无第三方地址/密钥），未导入授权账号".to_string());
            }
            if base.is_empty() {
                base = preset_by_id("anthropic")
                    .map(|preset| preset.base_url.to_string())
                    .unwrap_or_else(|| "https://api.anthropic.com".to_string());
            } else {
                base = anthropic_base(&base);
            }
            if key.is_empty() {
                return Err("缺少 API Key".to_string());
            }
            let models = clean_models(
                [
                    "ANTHROPIC_MODEL",
                    "ANTHROPIC_DEFAULT_OPUS_MODEL",
                    "ANTHROPIC_DEFAULT_SONNET_MODEL",
                    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
                    "ANTHROPIC_SMALL_FAST_MODEL",
                ]
                .iter()
                .map(|key| env_str(&[key]))
                .collect::<Vec<_>>(),
            );
            let name = if entry.name.is_empty() {
                host_of(&base)
            } else {
                entry.name.clone()
            };
            Ok(Some(ParsedCandidate {
                source: SOURCE_CC_SWITCH.to_string(),
                ref_id,
                explicit_id: None,
                name,
                base_url: base,
                api_format: "anthropic".to_string(),
                key,
                models,
                from,
            }))
        }
        "codex" => {
            let mut key = settings
                .get("auth")
                .map(|auth| str_field(auth, &["OPENAI_API_KEY"]))
                .unwrap_or_default();
            let config_text = settings
                .get("config")
                .and_then(Value::as_str)
                .unwrap_or("");
            let parsed = parse_codex_toml(config_text, None)?;
            let chosen = parsed
                .providers
                .iter()
                .find(|provider| Some(&provider.id) == parsed.model_provider.as_ref())
                .or_else(|| (parsed.providers.len() == 1).then(|| &parsed.providers[0]));
            let Some(provider) = chosen else {
                return if key.is_empty() {
                    Err("仅为官方登录配置（无第三方地址/密钥），未导入授权账号".to_string())
                } else {
                    Err("Codex 配置缺少 model_providers 条目".to_string())
                };
            };
            if key.is_empty() {
                key = provider.bearer_token.clone();
            }
            let mut base = provider.base_url.clone();
            if base.is_empty() && key.is_empty() {
                return Err("仅为官方登录配置（无第三方地址/密钥），未导入授权账号".to_string());
            }
            if base.is_empty() {
                base = "https://api.openai.com/v1".to_string();
            } else {
                base = strip_endpoint_suffix(&base);
            }
            if key.is_empty() {
                return Err("缺少 API Key".to_string());
            }
            let api_format = if provider.wire_api.eq_ignore_ascii_case("chat") {
                "openai-chat"
            } else {
                "openai-responses"
            };
            Ok(Some(ParsedCandidate {
                source: SOURCE_CC_SWITCH.to_string(),
                ref_id,
                explicit_id: None,
                name: if entry.name.is_empty() {
                    host_of(&base)
                } else {
                    entry.name.clone()
                },
                base_url: base,
                api_format: api_format.to_string(),
                key,
                models: clean_models(provider.models.clone()),
                from,
            }))
        }
        "gemini" => {
            let key = env_str(&["GEMINI_API_KEY", "GOOGLE_API_KEY"]);
            let base = env_str(&["GOOGLE_GEMINI_BASE_URL"]);
            if base.is_empty() && key.is_empty() {
                return Err("仅为官方登录配置（无第三方地址/密钥），未导入授权账号".to_string());
            }
            if key.is_empty() {
                return Err("缺少 API Key".to_string());
            }
            let (final_base, api_format) = if base.is_empty() {
                let preset = preset_by_id("google");
                (
                    preset
                        .map(|preset| preset.base_url.to_string())
                        .unwrap_or_else(|| "https://generativelanguage.googleapis.com/v1beta/openai".to_string()),
                    "openai-chat".to_string(),
                )
            } else {
                (gemini_cli_base(&base), "gemini".to_string())
            };
            let models = clean_models(vec![env_str(&["GEMINI_MODEL"])]);
            Ok(Some(ParsedCandidate {
                source: SOURCE_CC_SWITCH.to_string(),
                ref_id,
                explicit_id: None,
                name: if entry.name.is_empty() {
                    host_of(&final_base)
                } else {
                    entry.name.clone()
                },
                base_url: final_base,
                api_format,
                key,
                models,
                from,
            }))
        }
        _ => {
            let options = obj_field(settings, "options");
            let mut base = str_field(settings, &["baseUrl", "baseURL", "base_url"]);
            if base.is_empty() {
                if let Some(options) = options {
                    base = str_field(options, &["baseURL", "baseUrl", "base_url"]);
                }
            }
            let mut key = str_field(settings, &["apiKey", "api_key"]);
            if key.is_empty() {
                if let Some(options) = options {
                    key = str_field(options, &["apiKey", "api_key"]);
                }
            }
            if base.is_empty() {
                return Err("缺少 baseUrl".to_string());
            }
            if key.is_empty() {
                return Err("缺少 API Key".to_string());
            }
            let api = str_field(settings, &["api", "npm", "type"]).to_ascii_lowercase();
            let (final_base, api_format) = if api.contains("anthropic") {
                (anthropic_base(&base), "anthropic")
            } else if api.contains("google") || api.contains("gemini") {
                (base.trim_end_matches('/').to_string(), "gemini")
            } else if api.contains("responses") {
                (strip_endpoint_suffix(&base), "openai-responses")
            } else {
                (strip_endpoint_suffix(&base), "openai-chat")
            };
            let models = cc_generic_models(settings);
            let host = host_of(&final_base);
            Ok(Some(ParsedCandidate {
                source: SOURCE_CC_SWITCH.to_string(),
                ref_id,
                explicit_id: None,
                name: if entry.name.is_empty() {
                    host
                } else {
                    entry.name.clone()
                },
                base_url: final_base,
                api_format: api_format.to_string(),
                key,
                models,
                from,
            }))
        }
    }
}

fn cc_generic_models(settings: &Value) -> Vec<String> {
    let Some(models) = settings.get("models") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(list) = models.as_array() {
        for item in list {
            if let Some(id) = jsonutil::opt_str(item, "id") {
                out.push(id);
            } else if let Some(id) = jsonutil::opt_str(item, "name") {
                out.push(id);
            } else if let Some(id) = item.as_str() {
                out.push(id.to_string());
            }
        }
    } else if let Some(map) = models.as_object() {
        out.extend(map.keys().cloned());
        out.sort();
    }
    clean_models(out)
}

fn gemini_cli_base(base: &str) -> String {
    let trimmed = base.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.ends_with("/v1beta") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/v1beta")
    }
}

fn cc_entries_to_outcome(entries: &[CcEntry]) -> ParseOutcome {
    let mut outcome = ParseOutcome::default();
    for entry in entries {
        let fallback_name = if entry.name.is_empty() {
            entry.id.clone()
        } else {
            entry.name.clone()
        };
        match cc_switch_candidate(entry) {
            Ok(Some(candidate)) => {
                let mut candidate = candidate;
                // 网站仅作为来源附带信息不落 provider（保持最小字段集）。
                let _ = &entry.website;
                if !valid_http_url(&candidate.base_url) {
                    outcome.push_skipped(&fallback_name, "baseUrl 不是合法的 http(s) 地址");
                    continue;
                }
                if candidate.name.is_empty() {
                    candidate.name = fallback_name.clone();
                }
                outcome.candidates.push(candidate);
            }
            Ok(None) => {}
            Err(reason) => outcome.push_skipped(&fallback_name, reason),
        }
    }
    outcome
}

fn load_cc_switch(e: &ProvidersImportEnv) -> Result<ParseOutcome, String> {
    let dir = cc_switch_dir(e);
    let db = dir.join("cc-switch.db");
    let json = dir.join("config.json");
    let text_err = |error: std::io::Error| format!("读取 CC Switch 配置失败：{error}");
    // 新版 SQLite 优先；损坏 / 空库（无表）时回退旧版 config.json，两者都失败才报 parse_error。
    if db.exists() {
        match parse_cc_switch_db(&db) {
            Ok(entries) => return Ok(cc_entries_to_outcome(&entries)),
            Err(db_error) => {
                if json.exists() {
                    let text = std::fs::read_to_string(&json).map_err(text_err)?;
                    return parse_cc_switch_config_json(&text)
                        .map(|entries| cc_entries_to_outcome(&entries))
                        .map_err(|json_error| {
                            format!(
                                "CC Switch 数据库读取失败（{db_error}），回退 config.json 也解析失败：{json_error}"
                            )
                        });
                }
                return Err(db_error);
            }
        }
    }
    let path = cc_switch_path(e);
    if path.extension().and_then(|ext| ext.to_str()) == Some("db") {
        return parse_cc_switch_db(&path).map(|entries| cc_entries_to_outcome(&entries));
    }
    let text = std::fs::read_to_string(&path).map_err(text_err)?;
    parse_cc_switch_config_json(&text).map(|entries| cc_entries_to_outcome(&entries))
}

// ---------------------------------------------------------------------------
// Claude Code（`~/.claude/settings.json`）
// ---------------------------------------------------------------------------

fn parse_claude_settings(text: &str) -> Result<ParseOutcome, String> {
    let value = parse_jsonc_value(text, "Claude Code settings.json")?;
    let env = obj_field(&value, "env");
    let env_str = |keys: &[&str]| -> String {
        env.map(|env| str_field(env, keys)).unwrap_or_default()
    };
    let raw_base = env_str(&["ANTHROPIC_BASE_URL"]);
    let key = env_str(&["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY"]);
    let mut outcome = ParseOutcome::default();
    if raw_base.is_empty() && key.is_empty() {
        // Anthropic 官方端点 + 官方登录：不是第三方 key，跳过并说明。
        outcome.push_skipped(
            "settings.json",
            "仅为官方登录配置（无第三方 ANTHROPIC_BASE_URL / 密钥），未导入授权账号",
        );
        return Ok(outcome);
    }
    if key.is_empty() {
        outcome.push_skipped("settings.json", "缺少 ANTHROPIC_AUTH_TOKEN / ANTHROPIC_API_KEY");
        return Ok(outcome);
    }
    let base = if raw_base.is_empty() {
        preset_by_id("anthropic")
            .map(|preset| preset.base_url.to_string())
            .unwrap_or_else(|| "https://api.anthropic.com".to_string())
    } else {
        anthropic_base(&raw_base)
    };
    if !valid_http_url(&base) {
        outcome.push_skipped("settings.json", "ANTHROPIC_BASE_URL 不是合法的 http(s) 地址");
        return Ok(outcome);
    }
    let models = clean_models(
        [
            "ANTHROPIC_MODEL",
            "ANTHROPIC_DEFAULT_OPUS_MODEL",
            "ANTHROPIC_DEFAULT_SONNET_MODEL",
            "ANTHROPIC_DEFAULT_HAIKU_MODEL",
            "ANTHROPIC_SMALL_FAST_MODEL",
        ]
        .iter()
        .map(|key| env_str(&[key]))
        .collect::<Vec<_>>(),
    );
    outcome.candidates.push(ParsedCandidate {
        source: SOURCE_CLAUDE_CODE.to_string(),
        ref_id: "settings".to_string(),
        explicit_id: None,
        name: format!("Claude Code · {}", host_of(&base)),
        base_url: base,
        api_format: "anthropic".to_string(),
        key,
        models,
        from: "Claude Code · settings.json".to_string(),
    });
    Ok(outcome)
}

// ---------------------------------------------------------------------------
// Codex（`~/.codex/config.toml`；不读取 auth.json 登录态）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct CodexProviderParsed {
    id: String,
    name: String,
    base_url: String,
    wire_api: String,
    bearer_token: String,
    models: Vec<String>,
}

#[derive(Debug, Clone)]
struct CodexDocParsed {
    providers: Vec<CodexProviderParsed>,
    model_provider: Option<String>,
}

fn trim_toml_key(raw: &str) -> String {
    raw.trim().trim_matches('"').trim_matches('\'').to_string()
}

fn toml_str(item: Option<&toml_edit::Item>) -> String {
    item.and_then(|item| item.as_str()).unwrap_or("").trim().to_string()
}

fn codex_catalog_models(config_dir: Option<&Path>, raw_path: &str) -> Vec<String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let path = if let Some(rest) = trimmed.strip_prefix("~/") {
        match config_dir {
            Some(dir) => dir.join(rest),
            None => return Vec::new(),
        }
    } else if Path::new(trimmed).is_absolute() {
        PathBuf::from(trimmed)
    } else if let Some(dir) = config_dir {
        dir.join(trimmed)
    } else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let mut models = Vec::new();
    if let Some(list) = value.get("models").and_then(Value::as_array) {
        for item in list {
            let visibility = item.get("visibility").and_then(Value::as_str).unwrap_or("");
            if visibility == "hide" {
                continue;
            }
            if let Some(slug) = item.get("slug").and_then(Value::as_str) {
                models.push(slug.to_string());
            }
        }
    }
    models
}

fn parse_codex_toml(text: &str, config_dir: Option<&Path>) -> Result<CodexDocParsed, String> {
    let doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|error| format!("Codex config.toml TOML 解析失败：{error}"))?;
    let model_provider = Some(toml_str(doc.get("model_provider"))).filter(|value| !value.is_empty());
    let top_model = toml_str(doc.get("model"));
    let top_catalog = toml_str(doc.get("model_catalog_json"));
    let profiles = doc.get("profiles").and_then(|item| item.as_table());
    let mut providers = Vec::new();
    let Some(model_providers) = doc.get("model_providers").and_then(|item| item.as_table()) else {
        return Ok(CodexDocParsed {
            providers,
            model_provider,
        });
    };
    for (raw_id, item) in model_providers.iter() {
        let id = trim_toml_key(raw_id);
        let Some(table) = item.as_table() else {
            continue;
        };
        let name = toml_str(table.get("name"));
        let base_url = toml_str(table.get("base_url"));
        let wire_api = toml_str(table.get("wire_api"));
        let bearer_raw = toml_str(table.get("experimental_bearer_token"));
        let bearer_token = if bearer_raw.is_empty() {
            String::new()
        } else {
            bearer_raw
        };
        let mut models = Vec::new();
        if model_provider.as_deref() == Some(id.as_str()) {
            models.push(top_model.clone());
            models.extend(codex_catalog_models(config_dir, &top_catalog));
        }
        if let Some(profiles) = profiles {
            for (_profile_key, profile_item) in profiles.iter() {
                let Some(profile) = profile_item.as_table() else {
                    continue;
                };
                let profile_provider = toml_str(profile.get("model_provider"));
                let effective_provider = if profile_provider.is_empty() {
                    model_provider.clone().unwrap_or_default()
                } else {
                    profile_provider
                };
                if effective_provider != id {
                    continue;
                }
                models.push(toml_str(profile.get("model")));
                let mut catalog_path = toml_str(profile.get("model_catalog_json"));
                if catalog_path.is_empty() && model_provider.as_deref() == Some(id.as_str()) {
                    catalog_path = top_catalog.clone();
                }
                models.extend(codex_catalog_models(config_dir, &catalog_path));
            }
        }
        providers.push(CodexProviderParsed {
            id,
            name: if name.is_empty() { String::new() } else { name },
            base_url,
            wire_api,
            bearer_token,
            models: clean_models(models),
        });
    }
    providers.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(CodexDocParsed {
        providers,
        model_provider,
    })
}

fn parse_codex_config(text: &str, config_dir: Option<&Path>) -> Result<ParseOutcome, String> {
    let parsed = parse_codex_toml(text, config_dir)?;
    let mut outcome = ParseOutcome::default();
    for provider in parsed.providers {
        let fallback_name = if provider.name.is_empty() {
            provider.id.clone()
        } else {
            provider.name.clone()
        };
        if provider.id == "magpie" || provider.id == "buddy-switch" {
            outcome.push_skipped(&fallback_name, "指向本机网关自身，跳过");
            continue;
        }
        if provider.base_url.is_empty() {
            outcome.push_skipped(&fallback_name, "缺少 base_url");
            continue;
        }
        if provider.bearer_token.is_empty() {
            // 红线：不读取 `auth.json` 里的官方登录态凭据。
            outcome.push_skipped(
                &fallback_name,
                "缺少 experimental_bearer_token（不读取 auth.json 登录态）",
            );
            continue;
        }
        let base = strip_endpoint_suffix(&provider.base_url);
        if !valid_http_url(&base) {
            outcome.push_skipped(&fallback_name, "base_url 不是合法的 http(s) 地址");
            continue;
        }
        let api_format = if provider.wire_api.eq_ignore_ascii_case("chat") {
            "openai-chat"
        } else {
            "openai-responses"
        };
        outcome.candidates.push(ParsedCandidate {
            source: SOURCE_CODEX.to_string(),
            ref_id: provider.id.clone(),
            explicit_id: None,
            name: format!("Codex · {fallback_name}"),
            base_url: base,
            api_format: api_format.to_string(),
            key: provider.bearer_token,
            models: provider.models,
            from: "Codex · config.toml".to_string(),
        });
    }
    Ok(outcome)
}

fn load_codex(e: &ProvidersImportEnv) -> Result<ParseOutcome, String> {
    let path = codex_config_path(e);
    let text = std::fs::read_to_string(&path).map_err(|error| format!("读取 Codex 配置失败：{error}"))?;
    parse_codex_config(&text, Some(&codex_dir(e)))
}

// ---------------------------------------------------------------------------
// Alma（`<config_dir>/alma/chat_threads.db`，只读 SQLite）
// ---------------------------------------------------------------------------

fn open_sqlite_read_only(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| format!("打开只读数据库失败：{error}"))?;
    let _ = conn.busy_timeout(Duration::from_secs(3));
    Ok(conn)
}

const ALMA_SIGN_IN_TYPES: [&str; 7] = [
    "acp",
    "copilot",
    "claude-subscription",
    "codex-subscription",
    "gemini-cli",
    "antigravity",
    "cursor",
];

/// Alma 内置 provider type → 本仓预设 id。
fn alma_preset_id(kind: &str) -> Option<&'static str> {
    match kind {
        "openai" => Some("openai"),
        "anthropic" => Some("anthropic"),
        "google" => Some("google"),
        "deepseek" => Some("deepseek"),
        "openrouter" => Some("openrouter"),
        "moonshot" => Some("moonshot"),
        "xai" => Some("xai"),
        "mistral" => Some("mistral"),
        "groq" => Some("groq"),
        "aihubmix" => Some("aihubmix"),
        "together" => Some("together"),
        "fireworks" => Some("fireworks"),
        "siliconflow" => Some("siliconflow"),
        "ollama" => Some("ollama"),
        "lmstudio" => Some("lmstudio"),
        "opencode-go" => Some("opencode-go"),
        _ => None,
    }
}

fn alma_models(raw: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let Some(list) = value.as_array() else {
        return Vec::new();
    };
    clean_models(
        list.iter()
            .filter_map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .or_else(|| jsonutil::opt_str(item, "id"))
                    .or_else(|| jsonutil::opt_str(item, "name"))
            })
            .collect(),
    )
}

fn parse_alma_db(path: &Path) -> Result<ParseOutcome, String> {
    let conn = open_sqlite_read_only(path)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, name, type, COALESCE(api_key,''), COALESCE(models,'[]'), COALESCE(base_url,''), \
             COALESCE(enabled,1), COALESCE(api_format,''), COALESCE(is_response_api,0), \
             COALESCE(custom_headers,'') FROM providers ORDER BY created_at",
        )
        .map_err(|error| format!("Alma 数据库读取失败：{error}"))?;
    let rows = stmt
        .query_map([], |row| {
            let id: String = row.get(0)?;
            let name: String = row.get(1)?;
            let kind: String = row.get(2)?;
            let key: String = row.get(3)?;
            let models: String = row.get(4)?;
            let base: String = row.get(5)?;
            let enabled: i64 = row.get(6)?;
            let format: String = row.get(7)?;
            let responses: i64 = row.get(8)?;
            let _headers: String = row.get(9)?;
            Ok((id, name, kind, key, models, base, enabled, format, responses))
        })
        .map_err(|error| format!("Alma 数据库查询失败：{error}"))?;
    let mut outcome = ParseOutcome::default();
    for row in rows.flatten() {
        let (id, name, kind, key, models_raw, base_raw, enabled, format, responses) = row;
        let fallback_name = if name.trim().is_empty() {
            id.clone()
        } else {
            name.clone()
        };
        if ALMA_SIGN_IN_TYPES.contains(&kind.as_str()) {
            outcome.push_skipped(
                &fallback_name,
                "是登录态类型（不是 API Key），未导入授权账号",
            );
            continue;
        }
        if enabled == 0 {
            outcome.push_skipped(&fallback_name, "在 Alma 中已停用（启用后可再导入）");
            continue;
        }
        let base = base_raw.trim().trim_end_matches('/').to_string();
        let format_lower = format.trim().to_ascii_lowercase();
        let (final_base, api_format) = if kind == "azure" {
            if base.is_empty() {
                outcome.push_skipped(&fallback_name, "Alma Azure 条目缺少 endpoint");
                continue;
            }
            (base, "openai-chat".to_string())
        } else if base.is_empty() {
            let preset = alma_preset_id(&kind).and_then(preset_by_id);
            let Some(preset) = preset else {
                outcome.push_skipped(&fallback_name, "缺少 base_url");
                continue;
            };
            (preset.base_url.to_string(), preset.api_format.to_string())
        } else if format_lower == "anthropic" || kind == "anthropic" {
            (anthropic_base(&base), "anthropic".to_string())
        } else if format_lower == "gemini" || (kind == "google" && !base.is_empty()) {
            (base, "gemini".to_string())
        } else if responses != 0 || format_lower == "openai-responses" {
            (strip_endpoint_suffix(&base), "openai-responses".to_string())
        } else {
            (strip_endpoint_suffix(&base), "openai-chat".to_string())
        };
        if !valid_http_url(&final_base) {
            outcome.push_skipped(&fallback_name, "base_url 不是合法的 http(s) 地址");
            continue;
        }
        if key.trim().is_empty() {
            outcome.push_skipped(&fallback_name, "缺少 API Key");
            continue;
        }
        outcome.candidates.push(ParsedCandidate {
            source: SOURCE_ALMA.to_string(),
            ref_id: id,
            explicit_id: None,
            name: fallback_name,
            base_url: final_base,
            api_format,
            key: key.trim().to_string(),
            models: alma_models(&models_raw),
            from: "Alma · chat_threads.db".to_string(),
        });
    }
    Ok(outcome)
}

fn load_alma(e: &ProvidersImportEnv) -> Result<ParseOutcome, String> {
    parse_alma_db(&alma_db_path(e))
}

// ---------------------------------------------------------------------------
// 导入链接（文本粘贴；不做系统协议注册 / add-to-magpie 网页外链）
// ---------------------------------------------------------------------------

fn percent_decode(raw: &str) -> String {
    let plus_fixed = raw.replace('+', " ");
    urlencoding::decode(&plus_fixed)
        .map(|decoded| decoded.into_owned())
        .unwrap_or(plus_fixed)
}

fn is_link_text(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    lower.starts_with("buddy-switch://")
        || lower.starts_with("magpie://")
        || lower.starts_with("ccswitch://")
        || lower.starts_with("https://usemagpie.ai/import?")
        || lower.starts_with("http://usemagpie.ai/import?")
}

fn slugify(raw: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in raw.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').chars().take(48).collect()
}

/// 解析导入链接文本：
/// `buddy-switch://import?name=…&chat=https://relay.example/v1&key=sk-…&models=a,b`
/// （兼容 `magpie://import?…` 的同一套查询参数：preset / name / id / key /
/// chat / responses / anthropic / gemini / models）。
fn parse_link(text: &str) -> Result<ParseOutcome, String> {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("ccswitch://") {
        return parse_ccswitch_link(trimmed);
    }
    let rest = if lower.starts_with("buddy-switch://") {
        &trimmed["buddy-switch://".len()..]
    } else if lower.starts_with("magpie://") {
        &trimmed["magpie://".len()..]
    } else if lower.starts_with("https://usemagpie.ai/import?") {
        &trimmed["https://usemagpie.ai/".len()..]
    } else if lower.starts_with("http://usemagpie.ai/import?") {
        &trimmed["http://usemagpie.ai/".len()..]
    } else {
        return Err(
            "不是导入链接：需要 buddy-switch://import?… 或 magpie://import?…".to_string(),
        );
    };
    let rest = rest.trim_start_matches('/');
    let Some((action, query_part)) = rest.split_once('?') else {
        return Err("导入链接缺少查询参数（需要 ?name=… 或 ?preset=…）".to_string());
    };
    if !action.eq_ignore_ascii_case("import") {
        return Err(format!("未知的导入链接动作：{action}（应为 import）"));
    }
    let query = query_part.split('#').next().unwrap_or(query_part);
    let mut params: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        params.insert(percent_decode(key).to_ascii_lowercase(), percent_decode(value));
    }
    let get = |key: &str| -> String {
        params
            .get(key)
            .map(|value| value.trim().to_string())
            .unwrap_or_default()
    };

    let mut outcome = ParseOutcome::default();
    let mut name = get("name");
    let (base, api_format) = if !get("preset").is_empty() {
        let preset_id = get("preset").to_ascii_lowercase();
        let Some(preset) = preset_by_id(&preset_id) else {
            return Err(format!("导入链接引用了未知预设：{preset_id}"));
        };
        if name.is_empty() {
            name = preset.name.to_string();
        }
        (preset.base_url.to_string(), preset.api_format.to_string())
    } else {
        if name.is_empty() {
            return Err("导入链接缺少名称：需要 preset= 或 name=".to_string());
        }
        let chat = get("chat");
        let responses = get("responses");
        let anthropic = get("anthropic");
        let gemini = get("gemini");
        if !chat.is_empty() {
            (strip_endpoint_suffix(&chat), "openai-chat".to_string())
        } else if !responses.is_empty() {
            (strip_endpoint_suffix(&responses), "openai-responses".to_string())
        } else if !anthropic.is_empty() {
            (anthropic_base(&anthropic), "anthropic".to_string())
        } else if !gemini.is_empty() {
            (gemini.trim_end_matches('/').to_string(), "gemini".to_string())
        } else {
            return Err("导入链接缺少地址：需要 chat= / responses= / anthropic= / gemini=".to_string());
        }
    };
    if !valid_http_url(&base) {
        return Err("导入链接的地址不是合法的 http(s) URL".to_string());
    }
    let display_name = name.clone();
    let raw_id = get("id");
    let explicit_id = if raw_id.is_empty() {
        Some(slugify(&name)).filter(|slug| !slug.is_empty())
    } else {
        let slug = slugify(&raw_id);
        if slug.is_empty() {
            return Err("导入链接的 id 没有可用字符".to_string());
        }
        Some(slug)
    };
    let key = get("key");
    if key.is_empty() {
        outcome.push_skipped(&display_name, "导入链接未带 API Key（缺少 key= 参数）");
        return Ok(outcome);
    }
    if key.len() > 4096 || key.chars().any(|ch| ch.is_control()) {
        outcome.push_skipped(&display_name, "导入链接的 key 非法");
        return Ok(outcome);
    }
    let models = clean_models(
        get("models")
            .split(',')
            .map(str::to_string)
            .collect::<Vec<_>>(),
    );
    outcome.candidates.push(ParsedCandidate {
        source: SOURCE_LINK.to_string(),
        ref_id: explicit_id.clone().unwrap_or_else(|| stable_id("link", &name, &base)),
        explicit_id,
        name: display_name,
        base_url: base,
        api_format,
        key,
        models,
        from: "导入链接".to_string(),
    });
    Ok(outcome)
}

/// 解析 cc-switch 的深链文本（移植 cc-switch `deeplink/parser.rs` 的 provider 子集）：
/// `ccswitch://v1/import?resource=provider&app=claude&name=…&endpoint=…&apiKey=…`
///
/// 不做的部分（明确拒绝 / 跳过，不静默丢字段）：
/// - 系统级 `ccswitch://` 协议注册 / 监听（只在用户显式粘贴链接文本时解析）；
/// - `resource=prompt|mcp|skill`（本仓导入台只导入供应商）；
/// - `config` / `configUrl` 内联或远程配置、`usageScript` 等用量脚本字段（JS 用量脚本未移植）。
fn parse_ccswitch_link(text: &str) -> Result<ParseOutcome, String> {
    let rest = &text["ccswitch://".len()..];
    let (path, query_part) = rest
        .split_once('?')
        .ok_or_else(|| "ccswitch 链接缺少查询参数（ccswitch://v1/import?resource=provider&…）".to_string())?;
    let path = path.trim_matches('/');
    if !path.eq_ignore_ascii_case("v1/import") {
        return Err(format!(
            "不支持的 ccswitch 链接路径：{path}（目前只支持 v1/import）"
        ));
    }
    let query = query_part.split('#').next().unwrap_or(query_part);
    let mut params: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        params.insert(percent_decode(key).to_ascii_lowercase(), percent_decode(value));
    }
    let get = |key: &str| -> String {
        params
            .get(key)
            .map(|value| value.trim().to_string())
            .unwrap_or_default()
    };
    let resource = get("resource");
    if resource != "provider" {
        return Err(format!(
            "ccswitch 链接只支持 resource=provider（收到：{resource}）"
        ));
    }
    if params.contains_key("configurl") {
        return Err("ccswitch 链接的 configUrl（远程配置）不拉取；请改用含 endpoint 的链接".to_string());
    }
    let app = get("app");
    if !matches!(
        app.as_str(),
        "agy"
            | "copilot"
            | "claude"
            | "claude-desktop"
            | "codex"
            | "gemini"
            | "grokbuild"
            | "opencode"
            | "openclaw"
            | "hermes"
            | "pi"
            | "mcode"
            | "kimi"
            | "dsh"
            | "omp"
            | "workbuddy"
            | "zcode"
    ) {
        return Err(format!("ccswitch 链接的 app 不受支持：{app}"));
    }
    let name = get("name");
    if name.is_empty() {
        return Err("ccswitch 链接缺少 name 参数".to_string());
    }
    let mut outcome = ParseOutcome::default();
    if !get("config").is_empty() {
        outcome.push_skipped(&name, "ccswitch 链接的内联 config 暂不支持，请改用 endpoint 参数");
        return Ok(outcome);
    }
    if !get("usagescript").is_empty()
        || !get("usagebaseurl").is_empty()
        || !get("usageapikey").is_empty()
    {
        outcome.push_skipped(&name, "ccswitch 链接携带用量查询脚本字段，本仓暂未移植 JS 用量脚本");
        return Ok(outcome);
    }
    let endpoint = get("endpoint")
        .split(',')
        .map(str::trim)
        .find(|value| !value.is_empty())
        .unwrap_or_default()
        .to_string();
    if endpoint.is_empty() {
        return Err("ccswitch 链接缺少 endpoint 参数".to_string());
    }
    let api_format = match get("apiformat").as_str() {
        "" => match app.as_str() {
            "claude" | "claude-desktop" => "anthropic",
            "gemini" => "gemini",
            "codex" => "openai-responses",
            _ => "openai-chat",
        }
        .to_string(),
        raw => match raw.to_ascii_lowercase().as_str() {
            "anthropic" => "anthropic".to_string(),
            "openai_chat" => "openai-chat".to_string(),
            "openai_responses" => "openai-responses".to_string(),
            "gemini_native" => "gemini".to_string(),
            other => {
                return Err(format!(
                    "ccswitch 链接的 apiFormat 不受支持：{other}（可选 anthropic / openai_chat / openai_responses / gemini_native）"
                ))
            }
        },
    };
    let base = match api_format.as_str() {
        "anthropic" => anthropic_base(&endpoint),
        "gemini" => endpoint.trim_end_matches('/').to_string(),
        _ => strip_endpoint_suffix(&endpoint),
    };
    if !valid_http_url(&base) {
        return Err("ccswitch 链接的 endpoint 不是合法的 http(s) URL".to_string());
    }
    let raw_models = [
        get("model"),
        get("haikumodel"),
        get("sonnetmodel"),
        get("opusmodel"),
        get("fablemodel"),
    ];
    let models = clean_models(raw_models.into_iter().filter(|m| !m.is_empty()).collect());
    // 这几家 cc-switch 要求链接至少带一个模型（同 parser.rs）。
    if matches!(
        app.as_str(),
        "pi" | "mcode" | "kimi" | "dsh" | "omp" | "workbuddy" | "zcode"
    ) && models.is_empty()
    {
        return Err(format!("{app} 供应商需要 model 参数，请在链接里补上 model"));
    }
    let key = get("apikey");
    if key.is_empty() {
        outcome.push_skipped(&name, "ccswitch 链接未带 apiKey 参数");
        return Ok(outcome);
    }
    if key.len() > 4096 || key.chars().any(|ch| ch.is_control()) {
        outcome.push_skipped(&name, "ccswitch 链接的 apiKey 非法");
        return Ok(outcome);
    }
    let explicit_id = Some(slugify(&name)).filter(|slug| !slug.is_empty());
    outcome.candidates.push(ParsedCandidate {
        source: SOURCE_LINK.to_string(),
        ref_id: explicit_id.clone().unwrap_or_else(|| stable_id("link", &name, &base)),
        explicit_id,
        name,
        base_url: base,
        api_format,
        key,
        models,
        from: format!("CC Switch 深链 · {app}"),
    });
    Ok(outcome)
}

// ---------------------------------------------------------------------------
// 剪贴板内容（链接 / curl / 环境变量行 / 供应商 JSON）
// ---------------------------------------------------------------------------

/// 粗粒度 shell 词法：支持单/双引号、反斜杠续行与 `^`/反引号 PowerShell 续行。
fn split_shell_words(input: &str) -> Vec<String> {
    let normalized = input
        .replace("\\\r\n", " ")
        .replace("\\\n", " ")
        .replace("^\r\n", " ")
        .replace("^\n", " ")
        .replace("`\r\n", " ")
        .replace("`\n", " ");
    let chars: Vec<char> = normalized.chars().collect();
    let mut words = Vec::new();
    let mut current = String::new();
    let mut has_word = false;
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            if has_word {
                words.push(std::mem::take(&mut current));
                has_word = false;
            }
            i += 1;
            continue;
        }
        has_word = true;
        if ch == '\'' || ch == '"' {
            let quote = ch;
            i += 1;
            while i < chars.len() && chars[i] != quote {
                if quote == '"' && chars[i] == '\\' && i + 1 < chars.len() {
                    i += 1;
                }
                current.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        current.push(ch);
        i += 1;
    }
    if has_word {
        words.push(current);
    }
    words
}

fn key_from_headers(headers: &[(String, String)]) -> String {
    let mut fallback = String::new();
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        let trimmed = value.trim();
        if lower == "authorization" {
            let mut parts = trimmed.splitn(2, char::is_whitespace);
            let scheme = parts.next().unwrap_or("").to_ascii_lowercase();
            let token = parts.next().unwrap_or("").trim();
            if scheme == "bearer" && !token.is_empty() {
                return token.to_string();
            }
        } else if lower == "x-api-key" || lower == "api-key" || lower == "x-goog-api-key" {
            if !trimmed.is_empty() && fallback.is_empty() {
                fallback = trimmed.to_string();
            }
        }
    }
    fallback
}

fn split_header(raw: &str) -> Option<(String, String)> {
    let (name, value) = raw.split_once(':')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    Some((name.to_string(), value.trim().to_string()))
}

fn parse_curl_text(text: &str) -> Result<ParseOutcome, String> {
    let words = split_shell_words(text);
    if words.is_empty() {
        return Err("curl 命令为空".to_string());
    }
    let mut url = String::new();
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut body_text = String::new();
    let mut model = String::new();
    let mut i = 1;
    while i < words.len() {
        let word = &words[i];
        let (option, inline_value): (String, Option<String>) = if word.starts_with("--") {
            match word.split_once('=') {
                Some((name, value)) => (name.to_string(), Some(value.to_string())),
                None => (word.clone(), None),
            }
        } else if word.starts_with('-') && word.len() > 2 {
            (word[..2].to_string(), Some(word[2..].to_string()))
        } else {
            (word.clone(), None)
        };
        let mut take_value = |inline: Option<String>| -> Option<String> {
            if let Some(value) = inline {
                return Some(value);
            }
            i += 1;
            words.get(i).cloned()
        };
        match option.as_str() {
            "-H" | "--header" => {
                if let Some(value) = take_value(inline_value) {
                    if let Some(pair) = split_header(&value) {
                        headers.push(pair);
                    }
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-ascii" | "--json" => {
                if let Some(value) = take_value(inline_value) {
                    body_text = value;
                }
            }
            "--url" => {
                if let Some(value) = take_value(inline_value) {
                    url = value;
                }
            }
            "-X" | "--request" | "-u" | "--user" | "-A" | "--user-agent" | "-o" | "--output"
            | "--max-time" | "--connect-timeout" | "--retry" => {
                let _ = take_value(inline_value);
            }
            _ if word.starts_with('-') => {}
            _ => {
                if url.is_empty() {
                    url = word.clone();
                }
            }
        }
        i += 1;
    }
    if url.is_empty() || !valid_http_url(&url) {
        return Err("curl 命令中没有合法的 URL".to_string());
    }
    if !body_text.is_empty() {
        if let Ok(body) = serde_json::from_str::<Value>(&body_text) {
            if let Some(found) = jsonutil::opt_str(&body, "model") {
                model = found;
            }
        }
    }
    let path_only = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(&url)
        .split(['?', '#'])
        .next()
        .unwrap_or("");
    let lower_path = path_only.to_ascii_lowercase();
    let (mut base, api_format) = if lower_path.ends_with("/chat/completions") {
        (strip_endpoint_suffix(&url), "openai-chat")
    } else if lower_path.ends_with("/messages") {
        (anthropic_base(&url), "anthropic")
    } else if lower_path.ends_with("/responses") {
        (strip_endpoint_suffix(&url), "openai-responses")
    } else {
        (strip_endpoint_suffix(&url), "openai-chat")
    };
    if base.is_empty() {
        base = url.clone();
    }
    let key = key_from_headers(&headers);
    let name = host_of(&base);
    let mut outcome = ParseOutcome::default();
    if key.is_empty() {
        outcome.push_skipped(&name, "curl 命令中没有 Authorization: Bearer / x-api-key 密钥");
        return Ok(outcome);
    }
    outcome.candidates.push(ParsedCandidate {
        source: SOURCE_CLIPBOARD.to_string(),
        ref_id: "curl".to_string(),
        explicit_id: None,
        name: format!("curl · {name}"),
        base_url: base,
        api_format: api_format.to_string(),
        key,
        models: clean_models(vec![model]),
        from: "剪贴板 · curl".to_string(),
    });
    Ok(outcome)
}

/// 解析 `KEY=VALUE` / `export KEY=VALUE` 行（Claude Code / OpenAI / Gemini 环境变量组）。
fn parse_env_lines(text: &str) -> Result<ParseOutcome, String> {
    let mut vars: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for line in text.lines() {
        let mut line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("export ") {
            line = rest.trim();
        }
        let Some((key, raw_value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_uppercase();
        if key.is_empty() || !key.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
            continue;
        }
        let mut value = raw_value.trim().to_string();
        if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            value = value[1..value.len() - 1].to_string();
        }
        if value.ends_with(';') && !value.contains(' ') {
            value.pop();
        }
        if !value.is_empty() {
            vars.insert(key, value);
        }
    }
    let get = |key: &str| -> String { vars.get(key).cloned().unwrap_or_default() };
    let mut outcome = ParseOutcome::default();

    // Anthropic
    let anthropic_base_url = get("ANTHROPIC_BASE_URL");
    let anthropic_key = {
        let token = get("ANTHROPIC_AUTH_TOKEN");
        if token.is_empty() {
            get("ANTHROPIC_API_KEY")
        } else {
            token
        }
    };
    if !anthropic_base_url.is_empty() || !anthropic_key.is_empty() {
        let base = if anthropic_base_url.is_empty() {
            preset_by_id("anthropic")
                .map(|preset| preset.base_url.to_string())
                .unwrap_or_else(|| "https://api.anthropic.com".to_string())
        } else {
            anthropic_base(&anthropic_base_url)
        };
        if valid_http_url(&base) && !anthropic_key.is_empty() {
            outcome.candidates.push(ParsedCandidate {
                source: SOURCE_CLIPBOARD.to_string(),
                ref_id: "env-anthropic".to_string(),
                explicit_id: None,
                name: format!("Claude Code · {}", host_of(&base)),
                base_url: base,
                api_format: "anthropic".to_string(),
                key: anthropic_key,
                models: clean_models(vec![get("ANTHROPIC_MODEL")]),
                from: "剪贴板 · 环境变量".to_string(),
            });
        } else if anthropic_key.is_empty() {
            outcome.push_skipped("env-anthropic", "缺少 ANTHROPIC_AUTH_TOKEN / ANTHROPIC_API_KEY");
        } else {
            outcome.push_skipped("env-anthropic", "ANTHROPIC_BASE_URL 不是合法的 http(s) 地址");
        }
    }

    // OpenAI
    let openai_base_url = {
        let primary = get("OPENAI_BASE_URL");
        if primary.is_empty() {
            get("OPENAI_API_BASE")
        } else {
            primary
        }
    };
    let openai_key = get("OPENAI_API_KEY");
    if !openai_base_url.is_empty() || !openai_key.is_empty() {
        let base = if openai_base_url.is_empty() {
            preset_by_id("openai")
                .map(|preset| preset.base_url.to_string())
                .unwrap_or_else(|| "https://api.openai.com/v1".to_string())
        } else {
            strip_endpoint_suffix(&openai_base_url)
        };
        if valid_http_url(&base) && !openai_key.is_empty() {
            outcome.candidates.push(ParsedCandidate {
                source: SOURCE_CLIPBOARD.to_string(),
                ref_id: "env-openai".to_string(),
                explicit_id: None,
                name: format!("OpenAI · {}", host_of(&base)),
                base_url: base,
                api_format: "openai-chat".to_string(),
                key: openai_key,
                models: clean_models(vec![get("OPENAI_MODEL")]),
                from: "剪贴板 · 环境变量".to_string(),
            });
        } else if openai_key.is_empty() {
            outcome.push_skipped("env-openai", "缺少 OPENAI_API_KEY");
        } else {
            outcome.push_skipped("env-openai", "OPENAI_BASE_URL 不是合法的 http(s) 地址");
        }
    }

    // Gemini
    let gemini_base_url = get("GOOGLE_GEMINI_BASE_URL");
    let gemini_key = {
        let key = get("GEMINI_API_KEY");
        if key.is_empty() {
            get("GOOGLE_API_KEY")
        } else {
            key
        }
    };
    if !gemini_base_url.is_empty() || !gemini_key.is_empty() {
        let (base, api_format) = if gemini_base_url.is_empty() {
            let preset = preset_by_id("google");
            (
                preset
                    .map(|preset| preset.base_url.to_string())
                    .unwrap_or_else(|| "https://generativelanguage.googleapis.com/v1beta/openai".to_string()),
                "openai-chat",
            )
        } else {
            (gemini_cli_base(&gemini_base_url), "gemini")
        };
        if valid_http_url(&base) && !gemini_key.is_empty() {
            outcome.candidates.push(ParsedCandidate {
                source: SOURCE_CLIPBOARD.to_string(),
                ref_id: "env-gemini".to_string(),
                explicit_id: None,
                name: format!("Gemini · {}", host_of(&base)),
                base_url: base,
                api_format: api_format.to_string(),
                key: gemini_key,
                models: clean_models(vec![get("GEMINI_MODEL")]),
                from: "剪贴板 · 环境变量".to_string(),
            });
        } else if gemini_key.is_empty() {
            outcome.push_skipped("env-gemini", "缺少 GEMINI_API_KEY / GOOGLE_API_KEY");
        } else {
            outcome.push_skipped("env-gemini", "GOOGLE_GEMINI_BASE_URL 不是合法的 http(s) 地址");
        }
    }

    if outcome.candidates.is_empty() && outcome.skipped.is_empty() {
        return Err("未识别的环境变量行：支持 ANTHROPIC_* / OPENAI_* / GEMINI_* 组合".to_string());
    }
    Ok(outcome)
}

fn parse_provider_json(text: &str) -> Result<ParseOutcome, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|error| format!("剪贴板 JSON 解析失败：{error}"))?;
    let provider = value.get("provider").unwrap_or(&value);
    if let Some(env) = obj_field(provider, "env") {
        let mut env_text = String::new();
        for (key, val) in env.as_object().into_iter().flatten() {
            if let Some(val) = val.as_str() {
                env_text.push_str(&format!("{key}={val}\n"));
            }
        }
        if !env_text.is_empty() {
            return parse_env_lines(&env_text);
        }
    }
    let mut base = str_field(provider, &["baseUrl", "base_url", "baseURL"]);
    let mut key = str_field(provider, &["apiKey", "api_key"]);
    let name = str_field(provider, &["name", "id"]);
    if base.is_empty() || key.is_empty() {
        return Err("剪贴板 JSON 未识别到 baseUrl + apiKey".to_string());
    }
    let raw_format = str_field(provider, &["apiFormat", "api_format", "api"]).to_ascii_lowercase();
    let (final_base, api_format) = match raw_format.as_str() {
        "anthropic" | "claude" => (anthropic_base(&base), "anthropic"),
        "openai-responses" | "responses" => (strip_endpoint_suffix(&base), "openai-responses"),
        "gemini" | "google" => (base.trim_end_matches('/').to_string(), "gemini"),
        _ => (strip_endpoint_suffix(&base), "openai-chat"),
    };
    let _ = &mut base;
    if !valid_http_url(&final_base) {
        return Err("剪贴板 JSON 的 baseUrl 不是合法的 http(s) 地址".to_string());
    }
    let models = provider
        .get("models")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|item| {
                    item.as_str()
                        .map(str::to_string)
                        .or_else(|| jsonutil::opt_str(item, "id"))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let display = if name.is_empty() {
        host_of(&final_base)
    } else {
        name
    };
    let mut outcome = ParseOutcome::default();
    outcome.candidates.push(ParsedCandidate {
        source: SOURCE_CLIPBOARD.to_string(),
        ref_id: "json".to_string(),
        explicit_id: None,
        name: display,
        base_url: final_base,
        api_format: api_format.to_string(),
        key: std::mem::take(&mut key),
        models: clean_models(models),
        from: "剪贴板 · JSON".to_string(),
    });
    Ok(outcome)
}

fn parse_clipboard(text: &str) -> Result<ParseOutcome, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("剪贴板内容为空".to_string());
    }
    if is_link_text(trimmed) {
        // 链接经 parse_link 解析（source 仍归 clipboard，避免把剪贴板里的链接误报为 link 源）。
        let mut outcome = parse_link(trimmed)?;
        for candidate in &mut outcome.candidates {
            candidate.source = SOURCE_CLIPBOARD.to_string();
            candidate.from = "剪贴板 · 导入链接".to_string();
        }
        return Ok(outcome);
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("curl ") || lower.starts_with("curl.exe ") || lower.starts_with("curl\n") {
        return parse_curl_text(trimmed);
    }
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(outcome) = parse_provider_json(trimmed) {
            return Ok(outcome);
        }
    }
    if trimmed.contains('=') {
        return parse_env_lines(trimmed);
    }
    Err("无法识别剪贴板内容：支持导入链接、curl 命令、KEY=VALUE 环境变量行或供应商 JSON".to_string())
}

// ---------------------------------------------------------------------------
// 对外入口：预览 / 导入
// ---------------------------------------------------------------------------

fn source_path_for_display(e: &ProvidersImportEnv, source: &str) -> Option<(PathBuf, String)> {
    match source {
        SOURCE_CC_SWITCH => {
            let path = cc_switch_path(e);
            let display = display_path(e, &path);
            Some((path, display))
        }
        SOURCE_CLAUDE_CODE => {
            let path = claude_settings_path(e);
            let display = display_path(e, &path);
            Some((path, display))
        }
        SOURCE_CODEX => {
            let path = codex_config_path(e);
            let display = display_path(e, &path);
            Some((path, display))
        }
        SOURCE_ALMA => {
            let path = alma_db_path(e);
            let display = display_path(e, &path);
            Some((path, display))
        }
        _ => None,
    }
}

fn load_outcome(e: &ProvidersImportEnv, source: &str) -> Result<ParseOutcome, String> {
    match source {
        SOURCE_CC_SWITCH => load_cc_switch(e),
        SOURCE_CLAUDE_CODE => {
            let text = std::fs::read_to_string(claude_settings_path(e))
                .map_err(|error| format!("读取 Claude Code settings.json 失败：{error}"))?;
            parse_claude_settings(&text)
        }
        SOURCE_CODEX => load_codex(e),
        SOURCE_ALMA => load_alma(e),
        SOURCE_CLIPBOARD => {
            let text = e.clipboard.clone().unwrap_or_default();
            if text.trim().is_empty() {
                return Err("未提供剪贴板文本".to_string());
            }
            parse_clipboard(&text)
        }
        SOURCE_LINK => {
            let text = e.link.clone().unwrap_or_default();
            if text.trim().is_empty() {
                return Err("未提供导入链接文本".to_string());
            }
            parse_link(&text)
        }
        other => Err(providers::coded_error(
            "providers_import_unknown_source",
            format!("未知的导入来源：{other}"),
        )),
    }
}

fn entry_value(
    source: &str,
    path: Option<String>,
    status: &str,
    outcome: Option<&ParseOutcome>,
    error: Option<String>,
) -> Value {
    let candidates: Vec<Value> = outcome
        .map(|outcome| outcome.candidates.iter().map(ParsedCandidate::preview_value).collect())
        .unwrap_or_default();
    let skipped: Vec<Value> = outcome
        .map(|outcome| outcome.skipped.clone())
        .unwrap_or_default();
    json!({
        "source": source,
        "label": label_of(source),
        "status": status,
        "path": path,
        "candidates": candidates,
        "skipped": skipped,
        "error": error,
    })
}

/// 预览指定来源（不自动读取；单源失败降级为可读状态，不 panic、不整体报错）。
pub fn preview_with_env(e: &ProvidersImportEnv, source: &str) -> Value {
    let source = match normalize_source(source) {
        Ok(source) => source,
        Err(_) => return entry_value(source, None, "parse_error", None, Some(format!("未知的导入来源：{source}"))),
    };
    if matches!(source, SOURCE_CLIPBOARD | SOURCE_LINK) {
        let label = label_of(source);
        let text = if source == SOURCE_CLIPBOARD {
            e.clipboard.as_deref().unwrap_or("")
        } else {
            e.link.as_deref().unwrap_or("")
        };
        if text.trim().is_empty() {
            return entry_value(
                source,
                None,
                "empty",
                None,
                Some(format!("请粘贴{label}内容后再预览")),
            );
        }
        return match load_outcome(e, source) {
            Ok(outcome) if outcome.candidates.is_empty() => {
                entry_value(source, None, "empty", Some(&outcome), None)
            }
            Ok(outcome) => entry_value(source, None, "ok", Some(&outcome), None),
            Err(error) => entry_value(source, None, "parse_error", None, Some(error)),
        };
    }

    let Some((path, display)) = source_path_for_display(e, source) else {
        return entry_value(source, None, "not_found", None, None);
    };
    if !path.exists() {
        return entry_value(source, Some(display), "not_found", None, None);
    }
    match load_outcome(e, source) {
        Ok(outcome) if outcome.candidates.is_empty() => {
            entry_value(source, Some(display), "empty", Some(&outcome), None)
        }
        Ok(outcome) => entry_value(source, Some(display), "ok", Some(&outcome), None),
        Err(error) => entry_value(source, Some(display), "parse_error", None, Some(error)),
    }
}

/// 生产预览：从真实环境解析来源；`text` 仅对 clipboard / link 生效。
pub fn preview(source: &str, text: Option<&str>) -> Result<Value, String> {
    let source = normalize_source(source)?;
    let env = ProvidersImportEnv::from_env().with_input_text(source, text);
    Ok(preview_with_env(&env, source))
}

/// 错误信息兜底脱敏：即便上游错误意外夹带明文 key，也替换掉。
fn redact(message: &str, secret: &str) -> String {
    if secret.is_empty() {
        return message.to_string();
    }
    message.replace(secret, "<redacted>")
}

/// 把选中候选导入既有 Provider 台账（只调用 `providers::save`；id 冲突跳过并报告）。
pub fn apply_with_env(
    e: &ProvidersImportEnv,
    source: &str,
    candidate_ids: Option<&[String]>,
) -> Result<Value, String> {
    let source = normalize_source(source)?;
    if candidate_ids.map(|ids| ids.is_empty()).unwrap_or(false) {
        return Ok(json!({
            "ok": true,
            "source": source,
            "imported": Vec::<Value>::new(),
            "skipped": [{ "reason": "未选中任何候选" }],
        }));
    }
    let outcome = load_outcome(e, source).map_err(|error| {
        if providers::split_coded_error(&error).is_some() {
            error
        } else {
            providers::coded_error("providers_import_parse_error", error)
        }
    })?;

    let mut imported = Vec::new();
    let mut skipped = Vec::new();
    let selected: Vec<&ParsedCandidate> = match candidate_ids {
        Some(ids) => {
            let mut chosen = Vec::new();
            for id in ids {
                match outcome
                    .candidates
                    .iter()
                    .find(|candidate| candidate.provider_id() == *id)
                {
                    Some(candidate) => chosen.push(candidate),
                    None => skipped.push(json!({
                        "id": id,
                        "reason": "未在当前预览候选中找到该 id（请重新预览后重试）",
                    })),
                }
            }
            chosen
        }
        None => outcome.candidates.iter().collect(),
    };

    // 既有台账 id 集合：冲突跳过、不覆盖已有供应商。
    let existing = providers::list(json!({})).map_err(|error| {
        providers::coded_error("providers_import_ledger_unavailable", error)
    })?;
    let mut existing_ids: std::collections::HashSet<String> = existing
        .get("providers")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|provider| provider.get("id").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    for cand in selected {
        let id = cand.provider_id();
        if existing_ids.contains(&id) {
            skipped.push(json!({
                "id": id,
                "reason": "id 冲突：台账已存在同 id 供应商，已跳过（不覆盖）",
            }));
            continue;
        }
        let payload = json!({
            "id": id,
            "name": cand.name,
            "baseUrl": cand.base_url,
            "apiKey": cand.key,
            "apiFormat": cand.api_format,
            "models": cand.models,
            "enabled": true,
            "notes": format!(
                "由 {} 导入的供应商；来源只读未修改，不涉及授权账号 / 凭据存储。",
                cand.from
            ),
        });
        match providers::save(payload) {
            Ok(saved) => {
                existing_ids.insert(id.clone());
                imported.push(json!({
                    "id": saved.get("id").and_then(Value::as_str).unwrap_or(&id),
                    "name": saved.get("name").and_then(Value::as_str).unwrap_or(&cand.name),
                    "baseUrl": saved.get("baseUrl").and_then(Value::as_str).unwrap_or(&cand.base_url),
                    "apiKeyMasked": providers::mask_secret(&cand.key),
                }));
            }
            Err(error) => skipped.push(json!({
                "id": id,
                "reason": redact(&error, &cand.key),
            })),
        }
    }
    Ok(json!({
        "ok": true,
        "source": source,
        "imported": imported,
        "skipped": skipped,
    }))
}

/// 生产导入：从真实环境解析来源；`text` 仅对 clipboard / link 生效。
pub fn apply(
    source: &str,
    text: Option<&str>,
    candidate_ids: Option<&[String]>,
) -> Result<Value, String> {
    let source = normalize_source(source)?;
    let env = ProvidersImportEnv::from_env().with_input_text(source, text);
    apply_with_env(&env, source, candidate_ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::config::HomeOverrideGuard;
    use std::fs;

    fn fixture_home() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, content).expect("write fixture");
    }

    fn candidate_ids(preview: &Value) -> Vec<String> {
        preview["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap().to_string())
            .collect()
    }

    /// 创建一个只读用的 SQLite fixture 库。
    fn create_sqlite(path: &Path, schema_and_rows: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        let conn = Connection::open(path).expect("open sqlite fixture");
        conn.execute_batch(schema_and_rows).expect("sqlite fixture");
    }

    // ---- CC Switch ----

    #[test]
    fn cc_switch_legacy_config_json_parses_claude_and_codex_and_masks() {
        let home = fixture_home();
        let env = ProvidersEnvFixture::new(home.path());
        write(
            &cc_switch_dir(&env.0).join("config.json"),
            r#"{
              // CC Switch 旧版：按 app 分区
              "claude": {
                "providers": {
                  "relay-a": {
                    "name": "Relay A",
                    "settingsConfig": {
                      "env": {
                        "ANTHROPIC_BASE_URL": "https://relay-a.example.com/v1/messages",
                        "ANTHROPIC_AUTH_TOKEN": "cc-anthropic-secret-123456",
                        "ANTHROPIC_MODEL": "claude-sonnet-4-5"
                      }
                    },
                    "websiteUrl": "https://relay-a.example.com"
                  },
                  "official": {
                    "name": "Official",
                    "settingsConfig": { "env": {} }
                  }
                }
              },
              "codex": {
                "providers": {
                  "relay-c": {
                    "name": "Relay C",
                    "settingsConfig": {
                      "auth": { "OPENAI_API_KEY": "cc-openai-secret-abcdef" },
                      "config": "model_provider = \"relay\"\nmodel = \"gpt-5-codex\"\n[model_providers.relay]\nname = \"Relay\"\nbase_url = \"https://relay-c.example.com/v1\"\nwire_api = \"responses\"\n"
                    }
                  }
                }
              }
            }"#,
        );
        let preview = preview_with_env(&env.0, SOURCE_CC_SWITCH);
        assert_eq!(preview["status"], "ok");
        let candidates = preview["candidates"].as_array().unwrap();
        assert_eq!(candidates.len(), 2, "claude relay + codex relay: {preview}");
        let text = preview.to_string();
        assert!(!text.contains("cc-anthropic-secret-123456"));
        assert!(!text.contains("cc-openai-secret-abcdef"));
        let anthropic = candidates
            .iter()
            .find(|c| c["apiFormat"] == "anthropic")
            .expect("anthropic candidate");
        assert_eq!(anthropic["baseUrl"], "https://relay-a.example.com");
        assert_eq!(anthropic["models"], json!(["claude-sonnet-4-5"]));
        let codex = candidates
            .iter()
            .find(|c| c["apiFormat"] == "openai-responses")
            .expect("codex candidate");
        assert_eq!(codex["name"], "Relay C");
        assert_eq!(codex["baseUrl"], "https://relay-c.example.com/v1");
        assert_eq!(codex["models"], json!(["gpt-5-codex"]));
        let skipped = preview["skipped"].as_array().unwrap();
        assert!(skipped.iter().any(|s| s["name"] == "Official"));
    }

    #[test]
    fn cc_switch_sqlite_db_is_read_only_and_parsed() {
        let home = fixture_home();
        let env = ProvidersEnvFixture::new(home.path());
        let db = cc_switch_dir(&env.0).join("cc-switch.db");
        create_sqlite(
            &db,
            r#"
            CREATE TABLE providers (
              id TEXT, app_type TEXT, name TEXT, settings_config TEXT,
              website_url TEXT, category TEXT, sort_index INTEGER, created_at TEXT
            );
            INSERT INTO providers (id, app_type, name, settings_config, sort_index, created_at)
            VALUES ('p1', 'gemini', 'Gemini Relay',
              '{"env":{"GEMINI_API_KEY":"cc-gemini-secret-987654","GOOGLE_GEMINI_BASE_URL":"https://gem.example.com"}}',
              0, '2026-01-01');
            INSERT INTO providers (id, app_type, name, settings_config, sort_index, created_at)
            VALUES ('p2', 'pi', 'Pi Relay',
              '{"baseUrl":"https://pi.example.com/v1","apiKey":"cc-pi-secret-555555","api":"responses","models":[{"id":"m-1"}]}',
              1, '2026-01-02');
            "#,
        );
        let preview = preview_with_env(&env.0, SOURCE_CC_SWITCH);
        assert_eq!(preview["status"], "ok", "{preview}");
        assert!(preview["path"].as_str().unwrap().ends_with("cc-switch.db"));
        let candidates = preview["candidates"].as_array().unwrap();
        assert_eq!(candidates.len(), 2);
        let gemini = candidates
            .iter()
            .find(|c| c["name"] == "Gemini Relay")
            .expect("gemini");
        assert_eq!(gemini["apiFormat"], "gemini");
        assert_eq!(gemini["baseUrl"], "https://gem.example.com/v1beta");
        let pi = candidates.iter().find(|c| c["name"] == "Pi Relay").expect("pi");
        assert_eq!(pi["apiFormat"], "openai-responses");
        assert_eq!(pi["models"], json!(["m-1"]));
        assert!(!preview.to_string().contains("cc-gemini-secret-987654"));
        assert!(!preview.to_string().contains("cc-pi-secret-555555"));
    }

    #[test]
    fn cc_switch_corrupt_or_empty_sqlite_falls_back_to_config_json() {
        let home = fixture_home();
        let env = ProvidersEnvFixture::new(home.path());
        let dir = cc_switch_dir(&env.0);
        let db = dir.join("cc-switch.db");
        let json_path = dir.join("config.json");
        let valid_json = r#"{
          "claude": {
            "providers": {
              "relay-fallback": {
                "name": "Fallback Relay",
                "settingsConfig": {
                  "env": {
                    "ANTHROPIC_BASE_URL": "https://fallback.example.com/v1/messages",
                    "ANTHROPIC_AUTH_TOKEN": "fallback-secret-token-123456",
                    "ANTHROPIC_MODEL": "claude-sonnet-4-5"
                  }
                }
              }
            }
          }
        }"#;
        write(&json_path, valid_json);

        // 1) 损坏 SQLite（非数据库字节）→ 回退 config.json，预览 ok 且脱敏。
        write(&db, "not a sqlite database");
        let preview = preview_with_env(&env.0, SOURCE_CC_SWITCH);
        assert_eq!(preview["status"], "ok", "{preview}");
        assert!(preview["path"].as_str().unwrap().ends_with("cc-switch.db"));
        let candidates = preview["candidates"].as_array().unwrap();
        assert_eq!(candidates.len(), 1, "{preview}");
        assert_eq!(candidates[0]["name"], "Fallback Relay");
        assert_eq!(candidates[0]["apiFormat"], "anthropic");
        assert!(!preview.to_string().contains("fallback-secret-token-123456"));

        // 2) 空库（合法 SQLite 但无 providers 表）→ 同样回退 config.json。
        fs::remove_file(&db).expect("remove corrupt db");
        create_sqlite(&db, "");
        let preview = preview_with_env(&env.0, SOURCE_CC_SWITCH);
        assert_eq!(preview["status"], "ok", "{preview}");
        assert_eq!(preview["candidates"].as_array().unwrap().len(), 1, "{preview}");

        // 3) 0 字节空文件也按空库处理 → 回退 config.json。
        fs::remove_file(&db).expect("remove empty db");
        write(&db, "");
        let preview = preview_with_env(&env.0, SOURCE_CC_SWITCH);
        assert_eq!(preview["status"], "ok", "{preview}");

        // 4) 数据库与 config.json 都失败 → 才 parse_error，错误同时说明两者。
        write(&db, "not a sqlite database");
        write(&json_path, "{ broken");
        let preview = preview_with_env(&env.0, SOURCE_CC_SWITCH);
        assert_eq!(preview["status"], "parse_error", "{preview}");
        let error = preview["error"].as_str().unwrap();
        assert!(error.contains("数据库读取失败") && error.contains("config.json"), "{error}");
    }

    // ---- Claude Code ----

    #[test]
    fn claude_code_settings_parses_env_and_degrades() {
        let home = fixture_home();
        let env = ProvidersEnvFixture::new(home.path());
        write(
            &claude_settings_path(&env.0),
            r#"{
              // Claude Code 自己的配置（带注释）
              "env": {
                "ANTHROPIC_BASE_URL": "https://claude-relay.example.com/v1/messages",
                "ANTHROPIC_AUTH_TOKEN": "claude-secret-token-111111",
                "ANTHROPIC_MODEL": "claude-opus-4-5",
              }
            }"#,
        );
        let preview = preview_with_env(&env.0, SOURCE_CLAUDE_CODE);
        assert_eq!(preview["status"], "ok", "{preview}");
        let candidates = preview["candidates"].as_array().unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0]["baseUrl"], "https://claude-relay.example.com");
        assert_eq!(candidates[0]["apiFormat"], "anthropic");
        assert_eq!(candidates[0]["models"], json!(["claude-opus-4-5"]));
        assert!(!preview.to_string().contains("claude-secret-token-111111"));

        // 仅官方登录（无 env）→ 空态 + 跳过原因，不读取任何登录态。
        let home2 = fixture_home();
        let env2 = ProvidersEnvFixture::new(home2.path());
        write(&claude_settings_path(&env2.0), r#"{"env":{}}"#);
        let preview = preview_with_env(&env2.0, SOURCE_CLAUDE_CODE);
        assert_eq!(preview["status"], "empty");
        assert!(preview["skipped"][0]["reason"].as_str().unwrap().contains("官方登录"));
    }

    // ---- Codex ----

    #[test]
    fn codex_config_toml_parses_providers_profiles_catalog_and_never_reads_auth_json() {
        let home = fixture_home();
        let env = ProvidersEnvFixture::new(home.path());
        let codex_dir = codex_dir(&env.0);
        // auth.json 里的官方登录态凭据绝不能被导入 / 出现在预览中。
        write(
            &codex_dir.join("auth.json"),
            r#"{"OPENAI_API_KEY":"codex-authjson-secret-999999"}"#,
        );
        write(
            &codex_dir.join("catalog.json"),
            r#"{"models":[{"slug":"gpt-5-codex"},{"slug":"hidden-model","visibility":"hide"}]}"#,
        );
        write(
            &codex_dir.join("config.toml"),
            r#"
model_provider = "relay"
model = "gpt-5-codex"
model_catalog_json = "catalog.json"

[model_providers.relay]
name = "My Relay"
base_url = "https://codex-relay.example.com/v1"
wire_api = "responses"
experimental_bearer_token = "codex-bearer-secret-222222"

[model_providers."chat-relay"]
name = "Chat Relay"
base_url = "https://chat-relay.example.com/v1"
wire_api = "chat"
experimental_bearer_token = "codex-bearer-secret-333333"

[model_providers.keyless]
name = "Keyless"
base_url = "https://keyless.example.com/v1"

[profiles.fast]
model_provider = "relay"
model = "gpt-5-codex-fast"
"#,
        );
        let preview = preview_with_env(&env.0, SOURCE_CODEX);
        assert_eq!(preview["status"], "ok", "{preview}");
        let candidates = preview["candidates"].as_array().unwrap();
        assert_eq!(candidates.len(), 2);
        let relay = candidates.iter().find(|c| c["name"] == "Codex · My Relay").unwrap();
        assert_eq!(relay["apiFormat"], "openai-responses");
        assert_eq!(relay["baseUrl"], "https://codex-relay.example.com/v1");
        assert_eq!(relay["models"], json!(["gpt-5-codex", "gpt-5-codex-fast"]));
        let chat = candidates.iter().find(|c| c["name"] == "Codex · Chat Relay").unwrap();
        assert_eq!(chat["apiFormat"], "openai-chat");
        let text = preview.to_string();
        assert!(!text.contains("codex-bearer-secret-222222"));
        assert!(!text.contains("codex-authjson-secret-999999"));
        let skipped = preview["skipped"].as_array().unwrap();
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0]["name"], "Keyless");
        assert!(skipped[0]["reason"].as_str().unwrap().contains("experimental_bearer_token"));
    }

    // ---- Alma ----

    #[test]
    fn alma_sqlite_parses_keyed_providers_and_skips_signins_and_disabled() {
        let home = fixture_home();
        let env = ProvidersEnvFixture::new(home.path());
        let db = alma_db_path(&env.0);
        create_sqlite(
            &db,
            r#"
            CREATE TABLE providers (
              id TEXT, name TEXT, type TEXT, api_key TEXT, models TEXT,
              base_url TEXT, enabled INTEGER, api_format TEXT, is_response_api INTEGER,
              custom_headers TEXT, created_at TEXT
            );
            INSERT INTO providers VALUES
              ('a1','DeepSeek Relay','deepseek','alma-secret-key-111111','["deepseek-chat"]','',1,'',0,'','2026-01-01');
            INSERT INTO providers VALUES
              ('a2','Claude Box','anthropic','alma-secret-key-222222','["claude-sonnet-4-5"]','https://alma-anthropic.example.com',1,'anthropic',0,'','2026-01-02');
            INSERT INTO providers VALUES
              ('a3','My Codex Sign-in','codex-subscription','','[]','',1,'',0,'','2026-01-03');
            INSERT INTO providers VALUES
              ('a4','Off Provider','openai','alma-secret-key-444444','[]','https://off.example.com/v1',0,'',0,'','2026-01-04');
            "#,
        );
        let preview = preview_with_env(&env.0, SOURCE_ALMA);
        assert_eq!(preview["status"], "ok", "{preview}");
        let candidates = preview["candidates"].as_array().unwrap();
        assert_eq!(candidates.len(), 2);
        // deepseek 无 base 时回落内置 deepseek 预设。
        let preset = candidates.iter().find(|c| c["name"] == "DeepSeek Relay").unwrap();
        assert_eq!(preset["baseUrl"], "https://api.deepseek.com/v1");
        assert_eq!(preset["apiFormat"], "openai-chat");
        let anthropic = candidates.iter().find(|c| c["name"] == "Claude Box").unwrap();
        assert_eq!(anthropic["apiFormat"], "anthropic");
        assert_eq!(anthropic["baseUrl"], "https://alma-anthropic.example.com");
        let skipped = preview["skipped"].as_array().unwrap();
        assert!(skipped.iter().any(|s| s["name"] == "My Codex Sign-in"));
        assert!(skipped.iter().any(|s| s["name"] == "Off Provider"));
        let text = preview.to_string();
        assert!(!text.contains("alma-secret-key-111111"));
        assert!(!text.contains("alma-secret-key-222222"));
    }

    // ---- 缺失 / 损坏降级 ----

    #[test]
    fn missing_and_corrupt_sources_degrade_without_panic() {
        let home = fixture_home();
        let env = ProvidersEnvFixture::new(home.path());
        for source in [SOURCE_CC_SWITCH, SOURCE_CLAUDE_CODE, SOURCE_CODEX, SOURCE_ALMA] {
            let preview = preview_with_env(&env.0, source);
            assert_eq!(preview["status"], "not_found", "{source}: {preview}");
            assert!(preview["error"].is_null());
        }
        // 损坏：各自 parse_error，并带可读错误。
        write(&claude_settings_path(&env.0), "{ not json");
        let preview = preview_with_env(&env.0, SOURCE_CLAUDE_CODE);
        assert_eq!(preview["status"], "parse_error");
        assert!(preview["error"].as_str().unwrap().contains("JSON"));

        write(&codex_config_path(&env.0), "[model_providers.broken\nbase_url =");
        let preview = preview_with_env(&env.0, SOURCE_CODEX);
        assert_eq!(preview["status"], "parse_error");
        assert!(preview["error"].as_str().unwrap().contains("TOML"));

        write(&cc_switch_dir(&env.0).join("config.json"), "{ broken");
        let preview = preview_with_env(&env.0, SOURCE_CC_SWITCH);
        assert_eq!(preview["status"], "parse_error");

        // Alma：文件存在但不是 SQLite → parse_error。
        write(&alma_db_path(&env.0), "not a sqlite database");
        let preview = preview_with_env(&env.0, SOURCE_ALMA);
        assert_eq!(preview["status"], "parse_error");

        // 未知来源不 panic。
        let preview = preview_with_env(&env.0, "nope");
        assert_eq!(preview["status"], "parse_error");
        assert!(preview["error"].as_str().unwrap().contains("未知的导入来源"));
    }

    // ---- 链接 / 剪贴板 ----

    #[test]
    fn link_source_parses_preset_and_custom_endpoint() {
        let home = fixture_home();
        let env = ProvidersEnvFixture::new(home.path())
            .0
            .with_link(
                "buddy-switch://import?preset=deepseek&key=link-secret-key-123456&models=deepseek-chat,deepseek-reasoner&id=My%20Relay",
            );
        let preview = preview_with_env(&env, SOURCE_LINK);
        assert_eq!(preview["status"], "ok", "{preview}");
        let candidates = preview["candidates"].as_array().unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0]["id"], "my-relay");
        assert_eq!(candidates[0]["baseUrl"], "https://api.deepseek.com/v1");
        assert_eq!(candidates[0]["apiFormat"], "openai-chat");
        assert_eq!(candidates[0]["models"], json!(["deepseek-chat", "deepseek-reasoner"]));
        assert!(!preview.to_string().contains("link-secret-key-123456"));

        let custom = ProvidersEnvFixture::new(fixture_home().path())
            .0
            .with_link("magpie://import?name=Gemini%20Relay&gemini=https://relay.example/v1beta&key=sk-gemini-key-999999");
        let preview = preview_with_env(&custom, SOURCE_LINK);
        assert_eq!(preview["status"], "ok", "{preview}");
        let candidates = preview["candidates"].as_array().unwrap();
        assert_eq!(candidates[0]["name"], "Gemini Relay");
        assert_eq!(candidates[0]["apiFormat"], "gemini");
        assert_eq!(candidates[0]["baseUrl"], "https://relay.example/v1beta");

        // 缺 key → 跳过并说明；未知预设 / 非链接 → parse_error。
        let no_key = ProvidersEnvFixture::new(fixture_home().path())
            .0
            .with_link("buddy-switch://import?name=Relay&chat=https://relay.example/v1");
        let preview = preview_with_env(&no_key, SOURCE_LINK);
        assert_eq!(preview["status"], "empty");
        assert!(preview["skipped"][0]["reason"].as_str().unwrap().contains("key="));

        let bad = ProvidersEnvFixture::new(fixture_home().path())
            .0
            .with_link("buddy-switch://import?preset=nope&key=sk-x");
        let preview = preview_with_env(&bad, SOURCE_LINK);
        assert_eq!(preview["status"], "parse_error");
        assert!(preview["error"].as_str().unwrap().contains("未知预设"));
    }

    #[test]
    fn link_source_parses_ccswitch_provider_deeplink() {
        let preview = {
            let env = ProvidersEnvFixture::new(fixture_home().path()).0.with_link(
                "ccswitch://v1/import?resource=provider&app=claude&name=CC%20Relay&endpoint=https%3A%2F%2Frelay.example.com%2Fv1&apiKey=ccswitch-secret-key-123456&model=claude-sonnet-4-5&haikuModel=claude-haiku-4-5",
            );
            preview_with_env(&env, SOURCE_LINK)
        };
        assert_eq!(preview["status"], "ok", "{preview}");
        let candidate = &preview["candidates"][0];
        assert_eq!(candidate["name"], "CC Relay");
        // anthropic 格式的台账地址不带结尾 `/v1`（relay 自己拼 `/v1/messages`）。
        assert_eq!(candidate["baseUrl"], "https://relay.example.com");
        assert_eq!(candidate["apiFormat"], "anthropic");
        assert_eq!(
            candidate["models"],
            json!(["claude-sonnet-4-5", "claude-haiku-4-5"])
        );
        assert!(!preview.to_string().contains("ccswitch-secret-key-123456"));

        // 显式 apiFormat 折算；codex 默认 responses。
        let codex = ProvidersEnvFixture::new(fixture_home().path())
            .0
            .with_link("ccswitch://v1/import?resource=provider&app=codex&name=CodexLink&endpoint=https://codex.example/v1&apiKey=sk-codex-123456&apiFormat=gemini_native");
        let preview = preview_with_env(&codex, SOURCE_LINK);
        assert_eq!(preview["status"], "ok", "{preview}");
        assert_eq!(preview["candidates"][0]["apiFormat"], "gemini");
        assert_eq!(preview["candidates"][0]["baseUrl"], "https://codex.example/v1");

        // configUrl（远程配置）明确拒绝；非 provider 资源拒绝。
        let remote = ProvidersEnvFixture::new(fixture_home().path())
            .0
            .with_link("ccswitch://v1/import?resource=provider&app=codex&name=Remote&configUrl=https://x.example/cfg&apiKey=sk-123");
        let preview = preview_with_env(&remote, SOURCE_LINK);
        assert_eq!(preview["status"], "parse_error");
        assert!(preview["error"].as_str().unwrap().contains("configUrl"));
        let prompt = ProvidersEnvFixture::new(fixture_home().path())
            .0
            .with_link("ccswitch://v1/import?resource=prompt&app=claude&name=P&content=aGk=");
        assert_eq!(preview_with_env(&prompt, SOURCE_LINK)["status"], "parse_error");

        // 内联 config / 用量脚本字段：跳过并写明原因（不静默丢字段）。
        let inline = ProvidersEnvFixture::new(fixture_home().path())
            .0
            .with_link("ccswitch://v1/import?resource=provider&app=codex&name=Inline&config=e30%3D&apiKey=sk-123");
        let preview = preview_with_env(&inline, SOURCE_LINK);
        assert_eq!(preview["status"], "empty");
        assert!(preview["skipped"][0]["reason"].as_str().unwrap().contains("config"));
        let usage = ProvidersEnvFixture::new(fixture_home().path())
            .0
            .with_link("ccswitch://v1/import?resource=provider&app=codex&name=Usage&endpoint=https://u.example/v1&apiKey=sk-123&usageScript=ZmV0Y2goJ3gnKQ%3D%3D");
        let preview = preview_with_env(&usage, SOURCE_LINK);
        assert_eq!(preview["status"], "empty");
        assert!(preview["skipped"][0]["reason"].as_str().unwrap().contains("用量"));
    }

    #[test]
    fn clipboard_parses_link_curl_env_and_json() {
        let home = fixture_home();

        // 1) 链接
        let env = ProvidersEnvFixture::new(home.path()).0.with_clipboard(
            "buddy-switch://import?name=Clipboard%20Relay&chat=https://clip.example/v1&key=clip-link-key-123456",
        );
        let preview = preview_with_env(&env, SOURCE_CLIPBOARD);
        assert_eq!(preview["status"], "ok", "{preview}");
        assert_eq!(preview["candidates"][0]["name"], "Clipboard Relay");
        assert_eq!(preview["candidates"][0]["apiFormat"], "openai-chat");

        // 2) curl 命令
        let env = ProvidersEnvFixture::new(home.path()).0.with_clipboard(
            "curl https://curl-relay.example.com/v1/chat/completions \\\n  -H 'Authorization: Bearer curl-secret-key-777777' \\\n  -H 'Content-Type: application/json' \\\n  -d '{\"model\":\"gpt-4o-mini\",\"messages\":[{\"role\":\"user\",\"content\":\"hi\"}]}'",
        );
        let preview = preview_with_env(&env, SOURCE_CLIPBOARD);
        assert_eq!(preview["status"], "ok", "{preview}");
        let candidate = &preview["candidates"][0];
        assert_eq!(candidate["baseUrl"], "https://curl-relay.example.com/v1");
        assert_eq!(candidate["models"], json!(["gpt-4o-mini"]));
        assert!(!preview.to_string().contains("curl-secret-key-777777"));

        // 3) 环境变量行（Claude Code 粘贴）
        let env = ProvidersEnvFixture::new(home.path()).0.with_clipboard(
            "export ANTHROPIC_BASE_URL=\"https://env-relay.example.com/api\"; export ANTHROPIC_AUTH_TOKEN='env-secret-key-888888'",
        );
        let preview = preview_with_env(&env, SOURCE_CLIPBOARD);
        // 单行分号分隔不是标准 env 行 → 逐行只解析第一行；这里用多行夹具。
        let _ = preview;
        let env = ProvidersEnvFixture::new(home.path()).0.with_clipboard(
            "ANTHROPIC_BASE_URL=https://env-relay.example.com/v1/messages\nANTHROPIC_AUTH_TOKEN=env-secret-key-888888\nANTHROPIC_MODEL=claude-sonnet-4-5",
        );
        let preview = preview_with_env(&env, SOURCE_CLIPBOARD);
        assert_eq!(preview["status"], "ok", "{preview}");
        assert_eq!(preview["candidates"][0]["apiFormat"], "anthropic");
        assert_eq!(preview["candidates"][0]["baseUrl"], "https://env-relay.example.com");
        assert!(!preview.to_string().contains("env-secret-key-888888"));

        // 4) 供应商 JSON
        let env = ProvidersEnvFixture::new(home.path()).0.with_clipboard(
            r#"{"name":"JSON Relay","baseUrl":"https://json-relay.example.com/v1","apiKey":"json-secret-key-333333","apiFormat":"openai-responses","models":["m-json"]}"#,
        );
        let preview = preview_with_env(&env, SOURCE_CLIPBOARD);
        assert_eq!(preview["status"], "ok", "{preview}");
        assert_eq!(preview["candidates"][0]["name"], "JSON Relay");
        assert_eq!(preview["candidates"][0]["apiFormat"], "openai-responses");
        assert!(!preview.to_string().contains("json-secret-key-333333"));

        // 5) 空剪贴板 / 不可识别内容
        let env = ProvidersEnvFixture::new(home.path()).0;
        let preview = preview_with_env(&env, SOURCE_CLIPBOARD);
        assert_eq!(preview["status"], "empty");
        let env = ProvidersEnvFixture::new(home.path())
            .0
            .with_clipboard("just some random text");
        let preview = preview_with_env(&env, SOURCE_CLIPBOARD);
        assert_eq!(preview["status"], "parse_error");
        assert!(preview["error"].as_str().unwrap().contains("无法识别"));
    }

    // ---- 导入应用 ----

    #[test]
    fn apply_writes_selected_to_ledger_skips_id_conflict_and_does_not_touch_source_or_auth() {
        let home = fixture_home();
        fs::create_dir_all(home.path().join(".buddy-switch")).expect("store dir");
        let _guard = HomeOverrideGuard::set(home.path());
        let env = ProvidersEnvFixture::new(home.path()).0;
        let source_file = codex_config_path(&env);
        let source_text = r#"
[model_providers.relay-a]
name = "Relay A"
base_url = "https://relay-a.example.com/v1"
wire_api = "responses"
experimental_bearer_token = "apply-secret-a-111111"

[model_providers.relay-b]
name = "Relay B"
base_url = "https://relay-b.example.com/v1"
wire_api = "chat"
experimental_bearer_token = "apply-secret-b-222222"
"#;
        write(&source_file, source_text);
        let file_before = fs::read_to_string(&source_file).unwrap();

        let preview = preview_with_env(&env, SOURCE_CODEX);
        assert_eq!(preview["status"], "ok", "{preview}");
        let ids = candidate_ids(&preview);
        assert_eq!(ids.len(), 2);

        // 预置 id 冲突：台账里先有 relay-a 对应 id（用 list 确认实际 id 后写入）。
        let conflict_id = ids[0].clone();
        let seeded = providers::save(json!({
            "id": conflict_id,
            "name": "Existing Provider",
            "baseUrl": "https://existing.example.com/v1",
            "apiKey": "existing-key-000000",
            "apiFormat": "openai-chat",
            "models": ["existing-model"],
            "enabled": true,
        }))
        .expect("seed provider");
        assert_eq!(seeded["id"], conflict_id);

        // 只导入两个选中 id：relay-a 冲突跳过、relay-b 成功。
        let result = apply_with_env(&env, SOURCE_CODEX, Some(&ids)).expect("apply");
        assert_eq!(result["ok"], true);
        let imported = result["imported"].as_array().unwrap();
        let skipped = result["skipped"].as_array().unwrap();
        assert_eq!(imported.len(), 1, "{result}");
        assert_eq!(imported[0]["id"], ids[1]);
        assert_eq!(imported[0]["name"], "Codex · Relay B");
        assert_eq!(skipped.len(), 1, "{result}");
        assert_eq!(skipped[0]["id"], conflict_id);
        assert!(skipped[0]["reason"].as_str().unwrap().contains("id 冲突"));

        // 响应不回明文 key；台账新增一条，冲突项保持原样（未被覆盖）。
        let result_text = result.to_string();
        assert!(!result_text.contains("apply-secret-a-111111"));
        assert!(!result_text.contains("apply-secret-b-222222"));
        let list = providers::list(json!({})).expect("list");
        let providers_list = list["providers"].as_array().unwrap();
        assert_eq!(providers_list.len(), 2);
        let existing = providers_list
            .iter()
            .find(|p| p["id"] == conflict_id.as_str())
            .expect("existing kept");
        assert_eq!(existing["name"], "Existing Provider");
        let saved_b = providers_list
            .iter()
            .find(|p| p["id"] == ids[1].as_str())
            .expect("relay b saved");
        assert_eq!(saved_b["baseUrl"], "https://relay-b.example.com/v1");
        assert_eq!(saved_b["apiFormat"], "openai-chat");
        assert!(saved_b["apiKey"].as_str().unwrap().contains("•"), "列表响应必须脱敏");

        // 源文件未被修改。
        assert_eq!(fs::read_to_string(&source_file).unwrap(), file_before);
        // 未写入任何授权账号存储（不产生 upstream_accounts 台账文件）。
        let auth_ledger = home.path().join(".buddy-switch").join("upstream_accounts.json");
        assert!(!auth_ledger.exists(), "导入绝不写入授权账号");
        // 再次导入（相同 id 已存在）→ 全部跳过、不新增。
        let again = apply_with_env(&env, SOURCE_CODEX, Some(&ids)).expect("apply again");
        assert_eq!(again["imported"].as_array().unwrap().len(), 0);
        assert_eq!(again["skipped"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn apply_unknown_candidate_id_is_reported_and_unknown_source_is_coded_error() {
        let home = fixture_home();
        let env = ProvidersEnvFixture::new(home.path()).0.with_link(
            "buddy-switch://import?preset=deepseek&key=link-apply-key-123456",
        );
        let result = apply_with_env(&env, SOURCE_LINK, Some(&["not-exist".to_string()])).expect("apply");
        assert_eq!(result["imported"].as_array().unwrap().len(), 0);
        assert!(result["skipped"][0]["reason"].as_str().unwrap().contains("未在当前预览候选中找到"));

        let err = apply_with_env(&env, "unknown-source", None).expect_err("unknown source");
        assert!(err.contains("providers_import_unknown_source"));
    }

    /// 小包装：把 fixture home + 独立 config_dir 组成环境，避免测试读真实 `%APPDATA%`。
    struct ProvidersEnvFixture(ProvidersImportEnv);

    impl ProvidersEnvFixture {
        fn new(home: &Path) -> Self {
            let config_dir = home.join(".config");
            let env = ProvidersImportEnv::new(home.to_path_buf()).with_config_dir(config_dir);
            Self(env)
        }
    }
}