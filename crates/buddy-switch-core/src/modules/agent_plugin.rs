//! 插件中心（移植 cc-switch Plugins 页：已安装 / 发现 / 市场）。
//!
//! 管理各客户端 CLI 自己的插件体系（不是 Buddy Switch 自身的插件平台）：
//!
//! | 客户端 | CLI | 已安装 / 目录 | 安装 | 卸载 | 启用 / 停用 | 更新 | 市场 |
//! |:--|:--|:--|:--|:--|:--|:--|:--|
//! | Claude Code | `claude` | `plugin list [--available] --json` | `plugin install <id> --scope user --json` | `plugin uninstall <id> --scope user --keep-data --json` | `plugin enable/disable` | `plugin update` | `plugin marketplace add/remove/update` |
//! | Codex | `codex` | 同上 | `plugin add <id> --json` | `plugin remove <id> --json` | 改 `config.toml` `[plugins."<id>"] enabled` | 先 `plugin marketplace upgrade <市场>` 再 `plugin add` | `plugin marketplace add/remove/upgrade` |
//! | Grok Build | `grok` | 同上 | `plugin install <id> --confirm` | `plugin uninstall <id> --confirm` | `plugin enable/disable <id>` | `plugin update <id>` | `plugin marketplace add/remove/update` |
//! | MiniMax Code | `mcode` | 同上 | `plugin add <id> --json` | `plugin remove <id> --json` | `plugin enable/disable <id> --json` | 不支持 | 不支持 |
//!
//! 命令以 `--json` 输出时容忍前后夹杂日志；失败信息取 stdout + stderr 截断。

use std::env;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::config::{atomic_write, home_dir};

// ---------------------------------------------------------------------------
// 错误码（对应 cc-switch `services/plugin_manager/mod.rs` 的常量）
// ---------------------------------------------------------------------------

/// 工具没装（或不在 PATH 里）时返回的错误码，前端据此显示安装提示。
pub const PLUGIN_CLI_NOT_INSTALLED: &str = "PLUGIN_CLI_NOT_INSTALLED";
/// CLI 要用户亲自在终端确认市场声明的命令时返回的错误码。
pub const PLUGIN_NEEDS_TERMINAL_CONFIRM: &str = "PLUGIN_NEEDS_TERMINAL_CONFIRM";
/// 插件目录正被同应用的其它进程占用（例如 Windows 下运行中的 Antigravity / agy 会话）。
pub const PLUGIN_IN_USE: &str = "PLUGIN_IN_USE";
/// 插件装在无法原地更新的位置（Antigravity 旧版的数字目录）时返回的错误码。
pub const PLUGIN_UPDATE_NEEDS_REINSTALL: &str = "PLUGIN_UPDATE_NEEDS_REINSTALL";
/// 插件不是从市场装的、查不了上游版本时返回的错误码。
pub const PLUGIN_UPDATE_UNSUPPORTED_SOURCE: &str = "PLUGIN_UPDATE_UNSUPPORTED_SOURCE";
/// CLI 要求先登录账号（原样来自 CLI 的 stderr），前端提示登录命令。
pub const PLUGIN_AUTH_REQUIRED: &str = "PLUGIN_AUTH_REQUIRED";

// ---------------------------------------------------------------------------
// 客户端与数据模型
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PluginApp {
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "grokbuild")]
    GrokBuild,
    #[serde(rename = "mcode")]
    Mcode,
    #[serde(rename = "openclaw")]
    Openclaw,
    #[serde(rename = "pi")]
    Pi,
    #[serde(rename = "agy")]
    Agy,
}

impl PluginApp {
    pub const ALL: [PluginApp; 7] = [
        PluginApp::Claude,
        PluginApp::Codex,
        PluginApp::GrokBuild,
        PluginApp::Mcode,
        PluginApp::Openclaw,
        PluginApp::Pi,
        PluginApp::Agy,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PluginApp::Claude => "claude",
            PluginApp::Codex => "codex",
            PluginApp::GrokBuild => "grokbuild",
            PluginApp::Mcode => "mcode",
            PluginApp::Openclaw => "openclaw",
            PluginApp::Pi => "pi",
            PluginApp::Agy => "agy",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PluginApp::Claude => "Claude Code",
            PluginApp::Codex => "Codex",
            PluginApp::GrokBuild => "Grok Build",
            PluginApp::Mcode => "MiniMax Code",
            PluginApp::Openclaw => "OpenClaw",
            PluginApp::Pi => "Pi",
            PluginApp::Agy => "Antigravity",
        }
    }

    pub fn parse(value: &str) -> Option<PluginApp> {
        PluginApp::ALL.iter().copied().find(|app| app.as_str() == value)
    }

    fn cli_name(self) -> &'static str {
        match self {
            PluginApp::Claude => "claude",
            PluginApp::Codex => "codex",
            PluginApp::GrokBuild => "grok",
            PluginApp::Mcode => "mcode",
            PluginApp::Openclaw => "openclaw",
            PluginApp::Pi => "pi",
            PluginApp::Agy => "agy",
        }
    }

    /// 可增删刷新市场的客户端（Claude Code / Codex / Grok Build）；其余没有市场管理命令。
    pub fn supports_marketplace(self) -> bool {
        matches!(self, PluginApp::Claude | PluginApp::Codex | PluginApp::GrokBuild)
    }

    pub fn supports_update(self) -> bool {
        !matches!(self, PluginApp::Mcode)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub marketplace: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub installable: bool,
    #[serde(default)]
    pub removable: bool,
    #[serde(default)]
    pub update_available: bool,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    /// 目录条目对应已安装条目的 id（cc-switch `PluginEntry.installedId`）。
    #[serde(default)]
    pub installed_id: Option<String>,
    /// 已安装条目所来自的目录条目 id（cc-switch `PluginEntry.catalogId`）。
    #[serde(default)]
    pub catalog_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginMarketplace {
    pub name: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub removable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginListing {
    pub app: String,
    pub label: String,
    pub cli_available: bool,
    pub supports_marketplace: bool,
    pub supports_update: bool,
    pub installed: Vec<PluginEntry>,
    pub marketplaces: Vec<PluginMarketplace>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCatalog {
    pub entries: Vec<PluginEntry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginActionOutcome {
    pub changed: bool,
    #[serde(default)]
    pub message: Option<String>,
    /// 安装/更新已生效，但插件仍需用户完成配置或启用（cc-switch `needsConfiguration`）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_configuration: bool,
}

// ---------------------------------------------------------------------------
// CLI 执行
// ---------------------------------------------------------------------------

enum CliError {
    Missing(String),
    Timeout,
    Failed(String),
}

struct CliOutput {
    success: bool,
    stdout: String,
    stderr: String,
}

fn find_command(command: &str) -> Option<PathBuf> {
    let direct = PathBuf::from(command);
    if direct.components().count() > 1 {
        return direct.is_file().then_some(direct);
    }
    let paths = env::var_os("PATH")?;
    let candidates: Vec<String> = if cfg!(windows) {
        let pathext = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        let mut names = Vec::new();
        for ext in pathext.split(';').filter(|e| !e.trim().is_empty()) {
            names.push(format!("{command}{}", ext.to_ascii_lowercase()));
        }
        names.push(command.to_string());
        names
    } else {
        vec![command.to_string()]
    };
    for dir in env::split_paths(&paths) {
        for name in &candidates {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn truncate_detail(text: &str) -> String {
    let trimmed = text.trim();
    let cleaned: String = trimmed.chars().take(600).collect();
    cleaned
}

fn failure_detail(out: &CliOutput) -> String {
    let combined = match (out.stderr.trim(), out.stdout.trim()) {
        ("", b) => b.to_string(),
        (a, "") => a.to_string(),
        (a, b) => format!("{a}\n{b}"),
    };
    if combined.trim().is_empty() {
        "CLI 命令执行失败".to_string()
    } else {
        truncate_detail(&combined)
    }
}

/// 把 CLI 失败输出归成错误码（与 cc-switch 一致：能识别的返回纯码，其余原样返回输出摘要）。
fn friendly_failure(detail: &str) -> String {
    let lower = detail.to_ascii_lowercase();
    if detail.contains(PLUGIN_AUTH_REQUIRED) || lower.contains("plugin_auth_required") {
        return PLUGIN_AUTH_REQUIRED.into();
    }
    if detail.contains("NEEDS_TERMINAL_CONFIRM") || lower.contains("terminal") {
        return PLUGIN_NEEDS_TERMINAL_CONFIRM.into();
    }
    // agy 在 Windows 上替换/移除被占用的插件目录时输出
    // `plugin is in use by another process`；其它客户端可能用中文或 EBUSY。
    if detail.contains(PLUGIN_IN_USE)
        || detail.contains("占用")
        || lower.contains("in use")
        || lower.contains("being used")
        || lower.contains("ebusy")
    {
        return PLUGIN_IN_USE.into();
    }
    detail.to_string()
}

/// Antigravity 旧版从市场装进数字目录的插件（id 形如 `-1234567890`）。
fn is_legacy_numeric_dir(id: &str) -> bool {
    id.strip_prefix('-')
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
}

async fn run_cli_raw(app: PluginApp, args: &[&str], timeout: Duration) -> Result<CliOutput, CliError> {
    let exe = find_command(app.cli_name()).ok_or_else(|| {
        CliError::Missing(PLUGIN_CLI_NOT_INSTALLED.to_string())
    })?;
    let mut command = tokio::process::Command::new(&exe);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let child = command
        .spawn()
        .map_err(|e| CliError::Failed(format!("启动 {} 失败：{e}", exe.display())))?;
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(output)) => Ok(CliOutput {
            success: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }),
        Ok(Err(err)) => Err(CliError::Failed(format!("等待 CLI 退出失败：{err}"))),
        Err(_) => Err(CliError::Timeout),
    }
}

async fn run_cli(app: PluginApp, args: &[&str], timeout: Duration) -> Result<CliOutput, String> {
    match run_cli_raw(app, args, timeout).await {
        Ok(out) => Ok(out),
        Err(CliError::Missing(message)) => Err(message),
        Err(CliError::Timeout) => Err(format!("{} 插件命令超时（{} 秒）", app.label(), timeout.as_secs())),
        Err(CliError::Failed(message)) => Err(message),
    }
}

async fn run_json(app: PluginApp, args: &[&str], timeout: Duration) -> Result<Value, String> {
    let out = run_cli(app, args, timeout).await?;
    if !out.success {
        return Err(friendly_failure(&failure_detail(&out)));
    }
    parse_json_payload(&out.stdout).ok_or_else(|| {
        let detail = truncate_detail(&out.stdout);
        format!("无法解析 CLI 的 JSON 输出：{detail}")
    })
}

/// 容忍日志 / 警告夹杂在 JSON 前后的输出：取第一个 `{` 或 `[` 到最后一个 `}` / `]`。
fn parse_json_payload(stdout: &str) -> Option<Value> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        return Some(value);
    }
    let start_obj = trimmed.find('{');
    let start_arr = trimmed.find('[');
    let start = match (start_obj, start_arr) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return None,
    };
    let end = trimmed.rfind(['}', ']'])?;
    if end <= start {
        return None;
    }
    serde_json::from_str::<Value>(&trimmed[start..=end]).ok()
}

fn cli_available(app: PluginApp) -> bool {
    find_command(app.cli_name()).is_some()
}

// ---------------------------------------------------------------------------
// 列表解析
// ---------------------------------------------------------------------------

fn str_field(item: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(s) = item.get(*key).and_then(Value::as_str) {
            if !s.trim().is_empty() {
                return Some(s.trim().to_string());
            }
        }
    }
    None
}

fn bool_field(item: &Value, keys: &[&str]) -> Option<bool> {
    for key in keys {
        if let Some(b) = item.get(*key).and_then(Value::as_bool) {
            return Some(b);
        }
    }
    None
}

fn split_plugin_id(id: &str) -> (String, Option<String>) {
    match id.split_once('@') {
        Some((name, market)) if !name.is_empty() && !market.is_empty() => {
            (name.to_string(), Some(market.to_string()))
        }
        _ => (id.to_string(), None),
    }
}

fn array_field<'a>(value: &'a Value, keys: &[&str]) -> Vec<&'a Value> {
    if let Some(items) = value.as_array() {
        return items.iter().collect();
    }
    if let Some(obj) = value.as_object() {
        for key in keys {
            if let Some(items) = obj.get(*key).and_then(Value::as_array) {
                return items.iter().collect();
            }
        }
        // 兜底：对象里第一个数组值
        for v in obj.values() {
            if let Some(items) = v.as_array() {
                return items.iter().collect();
            }
        }
    }
    Vec::new()
}

fn parse_entry(item: &Value, installed: bool) -> Option<PluginEntry> {
    if !item.is_object() {
        return None;
    }
    let id = str_field(item, &["id", "pluginId", "plugin_id", "name"])?;
    let (name_from_id, market_from_id) = split_plugin_id(&id);
    let name = str_field(item, &["name"]).unwrap_or(name_from_id);
    let marketplace = str_field(item, &["marketplaceName", "marketplace", "marketplace_name"])
        .or(market_from_id);
    let enabled = if installed {
        let explicit = bool_field(item, &["enabled"]);
        let disabled = bool_field(item, &["disabled"]).unwrap_or(false);
        explicit.unwrap_or(true) && !disabled
    } else {
        bool_field(item, &["enabled"]).unwrap_or(true)
    };
    Some(PluginEntry {
        installed_id: None,
        catalog_id: None,
        id,
        name,
        marketplace,
        version: str_field(item, &["version"]),
        description: str_field(item, &["description"]),
        author: str_field(item, &["author", "authorName"]),
        enabled,
        installed,
        installable: bool_field(item, &["installable"]).unwrap_or(!installed),
        removable: installed,
        update_available: bool_field(item, &["updateAvailable", "hasUpdate", "update_available"])
            .unwrap_or(false),
        location: str_field(item, &["installPath", "install_path", "location", "path"]),
        source: str_field(item, &["source"]),
    })
}

fn parse_listing(app: PluginApp, value: &Value) -> Vec<PluginEntry> {
    let items = array_field(value, &["installed", "plugins", "items", "data"]);
    let codex_config = if app == PluginApp::Codex {
        read_codex_config_text().ok()
    } else {
        None
    };
    items
        .into_iter()
        .filter_map(|item| {
            let mut entry = parse_entry(item, true)?;
            if let Some(config) = &codex_config {
                if let Some(enabled) = codex_plugin_enabled_in_text(config, &entry.id) {
                    entry.enabled = enabled;
                }
            }
            Some(entry)
        })
        .collect()
}

fn parse_catalog(app: PluginApp, value: &Value) -> Vec<PluginEntry> {
    let items = if value.is_array() {
        value.as_array().map(|a| a.iter().collect()).unwrap_or_default()
    } else {
        let available = value
            .get("available")
            .and_then(Value::as_array)
            .map(|a| a.iter().collect());
        match available {
            Some(items) => items,
            None => array_field(value, &["plugins", "items", "data", "catalog"]),
        }
    };
    let _ = app;
    items
        .into_iter()
        .filter_map(|item| {
            let mut entry = parse_entry(item, false)?;
            entry.installable = true;
            Some(entry)
        })
        .collect()
}

fn parse_marketplaces(value: &Value) -> Vec<PluginMarketplace> {
    let items = array_field(value, &["marketplaces", "items", "data"]);
    items
        .into_iter()
        .filter_map(|item| {
            if let Some(name) = item.as_str() {
                return Some(PluginMarketplace {
                    name: name.to_string(),
                    source: None,
                    location: None,
                    removable: true,
                });
            }
            let name = str_field(item, &["name", "id", "marketplaceName"])?;
            Some(PluginMarketplace {
                name,
                source: str_field(item, &["source", "url", "repo", "sourceUrl", "source_type"]),
                location: str_field(item, &["path", "location", "root"]),
                removable: true,
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Codex config.toml：插件开关
// ---------------------------------------------------------------------------

fn codex_config_path() -> PathBuf {
    env::var_os("CODEX_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".codex"))
        .join("config.toml")
}

fn read_codex_config_text() -> Result<String, String> {
    match std::fs::read_to_string(codex_config_path()) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("读取 Codex config.toml 失败：{e}")),
    }
}

/// `config.toml` 里 `[plugins."<id>"] enabled` 的值；没写或解析不了时为 `None`。
fn codex_plugin_enabled_in_text(text: &str, id: &str) -> Option<bool> {
    let doc = text.parse::<toml_edit::DocumentMut>().ok()?;
    doc.get("plugins")?
        .get(id)?
        .get("enabled")?
        .as_bool()
}

fn write_codex_plugin_enabled(id: &str, enabled: bool) -> Result<bool, String> {
    let path = codex_config_path();
    let text = read_codex_config_text()?;
    let mut doc = if text.trim().is_empty() {
        toml_edit::DocumentMut::new()
    } else {
        text.parse::<toml_edit::DocumentMut>()
            .map_err(|e| format!("解析 Codex config.toml 失败：{e}"))?
    };
    let before = codex_plugin_enabled_in_text(&doc.to_string(), id);
    if doc.get("plugins").map(|item| item.is_table_like()).unwrap_or(false) == false {
        if doc.get("plugins").is_some() {
            return Err("Codex config.toml 的 plugins 不是表，无法修改".into());
        }
        doc["plugins"] = toml_edit::table();
    }
    let plugins = doc
        .get_mut("plugins")
        .and_then(|item| item.as_table_like_mut())
        .ok_or_else(|| "Codex config.toml 的 plugins 不是表".to_string())?;
    if plugins.get(id).map(|item| item.is_table_like()).unwrap_or(false) == false {
        if plugins.get(id).is_some() {
            return Err(format!("Codex config.toml 的 plugins.{id} 不是表，无法修改"));
        }
        plugins.insert(id, toml_edit::Item::Table(toml_edit::Table::new()));
    }
    let entry = plugins
        .get_mut(id)
        .and_then(|item| item.as_table_like_mut())
        .ok_or_else(|| format!("Codex config.toml 的 plugins.{id} 不是表"))?;
    entry.insert("enabled", toml_edit::value(enabled));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let text = doc.to_string();
    atomic_write(&path, &text).map_err(|e| format!("写入 Codex config.toml 失败：{e}"))?;
    Ok(before != Some(enabled))
}

// ---------------------------------------------------------------------------
// OpenClaw / Pi / Antigravity（cc-switch 另外三个 CLI 插件客户端）
// ---------------------------------------------------------------------------

fn strip_ansi_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn is_safe_cli_arg(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '_' | '-' | '/' | ':' | '+' | '^')
        })
}

fn pi_source_kind(source: &str) -> &'static str {
    let lower = source.trim().to_ascii_lowercase();
    if lower.starts_with("npm:") {
        "npm"
    } else if lower.starts_with("git:")
        || lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("ssh://")
        || lower.starts_with("git://")
    {
        "git"
    } else {
        "local"
    }
}

fn pi_terminal_hint(command: &str, source: &str) -> String {
    format!("这个 Pi 包来源无法安全地从应用内传给 CLI（含空格、~、反斜杠等）；请在终端执行 `pi {command} {source}`")
}

fn pi_settings_path() -> PathBuf {
    let dir = env::var_os("PI_CODING_AGENT_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".pi").join("agent"));
    dir.join("settings.json")
}

fn read_pi_settings() -> Result<Value, String> {
    let path = pi_settings_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let text = text.trim_start_matches('\u{feff}');
            if text.trim().is_empty() {
                Ok(serde_json::json!({}))
            } else {
                serde_json::from_str(text).map_err(|e| format!("解析 {} 失败：{e}", path.display()))
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::json!({})),
        Err(e) => Err(format!("读取 {} 失败：{e}", path.display())),
    }
}

fn write_pi_settings(doc: &Value) -> Result<(), String> {
    let path = pi_settings_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
    atomic_write(&path, &text).map_err(|e| format!("写入 {} 失败：{e}", path.display()))
}

fn pi_package_source(pkg: &Value) -> Option<&str> {
    match pkg {
        Value::String(s) => Some(s),
        Value::Object(m) => m.get("source").and_then(Value::as_str),
        _ => None,
    }
}

const PI_RESOURCE_KEYS: [&str; 4] = ["extensions", "skills", "prompts", "themes"];
const PI_STASH_KEY: &str = "ccSwitchFilters";

fn pi_is_disabled(pkg: &Value) -> bool {
    pkg.as_object().is_some_and(|map| {
        PI_RESOURCE_KEYS.iter().all(|key| {
            map.get(*key)
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
        })
    })
}

fn pi_disabled_entry(pkg: &Value) -> Option<Value> {
    if pi_is_disabled(pkg) {
        return None;
    }
    let mut map = match pkg {
        Value::String(source) => {
            let mut m = serde_json::Map::new();
            m.insert("source".into(), Value::String(source.clone()));
            m
        }
        Value::Object(m) => m.clone(),
        _ => return None,
    };
    let stash: serde_json::Map<String, Value> = PI_RESOURCE_KEYS
        .iter()
        .filter_map(|key| map.get(*key).map(|v| (key.to_string(), v.clone())))
        .collect();
    if stash.is_empty() {
        map.remove(PI_STASH_KEY);
    } else {
        map.insert(PI_STASH_KEY.into(), Value::Object(stash));
    }
    for key in PI_RESOURCE_KEYS {
        map.insert(key.into(), Value::Array(Vec::new()));
    }
    Some(Value::Object(map))
}

fn pi_enabled_entry(pkg: &Value) -> Option<Value> {
    if !pi_is_disabled(pkg) {
        return None;
    }
    let mut map = pkg.as_object()?.clone();
    for key in PI_RESOURCE_KEYS {
        map.remove(key);
    }
    if let Some(Value::Object(stash)) = map.remove(PI_STASH_KEY) {
        for key in PI_RESOURCE_KEYS {
            if let Some(value) = stash.get(key) {
                map.insert(key.into(), value.clone());
            }
        }
    }
    if map.len() == 1 {
        if let Some(Value::String(source)) = map.get("source") {
            return Some(Value::String(source.clone()));
        }
    }
    Some(Value::Object(map))
}

fn write_pi_package(source: &str, edit: &str) -> Result<bool, String> {
    let mut doc = read_pi_settings()?;
    let root = doc.as_object_mut().ok_or("Pi settings.json 顶层必须是对象")?;
    let packages = root
        .entry("packages")
        .or_insert_with(|| Value::Array(Vec::new()));
    let arr = packages
        .as_array_mut()
        .ok_or("Pi settings.json 的 packages 必须是数组")?;
    let Some(index) = arr
        .iter()
        .position(|pkg| pi_package_source(pkg) == Some(source))
    else {
        return Err(format!("Pi settings.json 里找不到包：{source}"));
    };
    match edit {
        "remove" => {
            arr.remove(index);
            write_pi_settings(&doc)?;
            Ok(true)
        }
        "enable" | "disable" => {
            let next = if edit == "enable" {
                pi_enabled_entry(&arr[index])
            } else {
                pi_disabled_entry(&arr[index])
            };
            match next {
                Some(next) => {
                    arr[index] = next;
                    write_pi_settings(&doc)?;
                    Ok(true)
                }
                None => Ok(false),
            }
        }
        _ => Err("未知 Pi 包编辑动作".into()),
    }
}

fn pi_name_from_source(source: &str) -> String {
    let trimmed = source.trim();
    if let Some(spec) = trimmed.strip_prefix("npm:") {
        let spec = spec.trim();
        if let Some(rest) = spec.strip_prefix('@') {
            if let Some(i) = rest.find('@') {
                return format!("@{}", &rest[..i]);
            }
            return format!("@{rest}");
        }
        if let Some(i) = spec.find('@') {
            return spec[..i].to_string();
        }
        return spec.to_string();
    }
    let t = trimmed.trim_start_matches("git:").trim_end_matches(['/', '\\']);
    let last = t.rsplit(['/', '\\']).next().unwrap_or(t);
    let last = last.split('@').next().unwrap_or(last);
    let last = last.trim_end_matches(".git");
    if last.is_empty() {
        source.to_string()
    } else {
        last.to_string()
    }
}

fn pi_package_manifest(dir: &str) -> (Option<String>, Option<String>, Option<String>) {
    let path = PathBuf::from(dir).join("package.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return (None, None, None);
    };
    let Ok(value) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else {
        return (None, None, None);
    };
    (
        str_field(&value, &["name"]),
        str_field(&value, &["version"]),
        str_field(&value, &["description"]),
    )
}

/// 解析 `pi list` 文本输出：`User packages:` 段里两格缩进是来源，四格缩进是安装目录。
fn parse_pi_list_output(stdout: &str) -> Result<Vec<(String, Option<String>)>, String> {
    let text = strip_ansi_text(stdout);
    let mut recognized = false;
    let mut in_user = false;
    let mut packages: Vec<(String, Option<String>)> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            continue;
        }
        let indent = trimmed.len() - trimmed.trim_start().len();
        let content = trimmed.trim_start();
        if indent == 0 {
            if content == "User packages:" {
                recognized = true;
                in_user = true;
            } else if content == "Project packages:" || content == "No packages installed." {
                recognized = true;
                in_user = false;
            } else {
                in_user = false;
            }
            continue;
        }
        if !in_user {
            continue;
        }
        if indent >= 4 {
            if let Some(last) = packages.last_mut() {
                if last.1.is_none() {
                    last.1 = Some(content.to_string());
                }
            }
        } else {
            let source = content.strip_suffix(" (filtered)").unwrap_or(content);
            packages.push((source.to_string(), None));
        }
    }
    if !recognized {
        let preview = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("<空>");
        return Err(format!(
            "无法识别 `pi list` 输出（解析到的 pi 可能不是 Pi coding agent）：{preview}"
        ));
    }
    Ok(packages)
}

fn parse_agy_installed(value: &Value) -> Vec<PluginEntry> {
    let items = value.as_array().cloned().unwrap_or_default();
    items
        .iter()
        .filter_map(|item| {
            let id = str_field(item, &["name"])?;
            let source = str_field(item, &["source"]);
            let marketplace = source
                .as_deref()
                .filter(|s| !matches!(*s, "antigravity" | "claude" | "gemini"))
                .map(str::to_string)
                .unwrap_or_default();
            let marketplace = (!marketplace.is_empty()).then_some(marketplace);
            let install_path = str_field(item, &["path"]);
            // 目录下的 plugin.json 可补全展示名与描述（容错读取，失败忽略）
            let manifest = install_path
                .as_deref()
                .and_then(|p| std::fs::read_to_string(PathBuf::from(p).join("plugin.json")).ok())
                .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok());
            let display = manifest
                .as_ref()
                .and_then(|m| str_field(m, &["displayName", "name"]))
                .or_else(|| str_field(item, &["displayName"]))
                .filter(|n| n != &id);
            let builtin = install_path
                .as_deref()
                .is_some_and(|p| p.replace('\\', "/").to_ascii_lowercase().contains("/builtin/plugins/"));
            Some(PluginEntry {
                installed_id: None,
                catalog_id: None,
                id: id.clone(),
                name: display.unwrap_or_else(|| id.clone()),
                marketplace,
                version: str_field(item, &["version"])
                    .or_else(|| manifest.as_ref().and_then(|m| str_field(m, &["version"]))),
                description: str_field(item, &["description"]).or_else(|| {
                    manifest.as_ref().and_then(|m| str_field(m, &["description"]))
                }),
                author: None,
                enabled: item.get("enabled").and_then(Value::as_bool).unwrap_or(false),
                installed: true,
                installable: true,
                removable: !builtin,
                update_available: false,
                location: install_path,
                source,
            })
        })
        .collect()
}

fn parse_agy_catalog_document(value: &Value, default_marketplace: &str) -> Vec<PluginEntry> {
    let marketplace = str_field(value, &["name"]).unwrap_or_else(|| default_marketplace.to_string());
    value
        .get("plugins")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let name = str_field(item, &["name"])?;
                    let id = format!("{name}@{marketplace}");
                    Some(PluginEntry {
                        installed_id: None,
                        catalog_id: None,
                        id,
                        name: str_field(item, &["displayName"]).unwrap_or_else(|| name.clone()),
                        marketplace: Some(marketplace.clone()),
                        version: str_field(item, &["version"]),
                        description: str_field(item, &["description"]),
                        author: None,
                        enabled: false,
                        installed: false,
                        installable: true,
                        removable: false,
                        update_available: false,
                        location: None,
                        source: Some(name),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

const OPENCLAW_CATALOG_MARKETPLACE: &str = "clawhub";
const AGY_OFFICIAL_MARKETPLACE: &str = "antigravity-plugins-official";
const AGY_PARTNERS_MARKETPLACE: &str = "antigravity-plugins-partners";
const AGY_OFFICIAL_CATALOG_URL: &str = "https://www.gstatic.com/antigravity/plugins/marketplace.json";
const AGY_PARTNERS_CATALOG_URL: &str =
    "https://www.gstatic.com/antigravity/plugins-partners/marketplace.json";
const PI_REGISTRY_SEARCH_URL: &str = "https://registry.npmjs.org/-/v1/search";
const PI_CATALOG_KEYWORD: &str = "keywords:pi-package";

fn parse_openclaw_installed(value: &Value) -> Vec<PluginEntry> {
    value
        .get("plugins")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let id = str_field(item, &["id"])?;
                    let display = str_field(item, &["name"]).filter(|n| n != &id);
                    let origin = str_field(item, &["origin"]);
                    Some(PluginEntry {
                        installed_id: None,
                        catalog_id: None,
                        id: id.clone(),
                        name: display.unwrap_or_else(|| id.clone()),
                        marketplace: None,
                        version: str_field(item, &["version"]),
                        description: str_field(item, &["description"]),
                        author: None,
                        enabled: item.get("enabled").and_then(Value::as_bool).unwrap_or(false),
                        installed: true,
                        installable: true,
                        removable: origin.as_deref() == Some("global"),
                        update_available: false,
                        location: str_field(item, &["rootDir"]),
                        source: origin,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_openclaw_catalog(value: &Value) -> Vec<PluginEntry> {
    value
        .get("entries")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let id = str_field(item, &["id"])?;
                    Some(PluginEntry {
                        installed_id: None,
                        catalog_id: None,
                        id: id.clone(),
                        name: str_field(item, &["label"]).unwrap_or_else(|| id.clone()),
                        marketplace: Some(OPENCLAW_CATALOG_MARKETPLACE.into()),
                        version: str_field(item, &["version"]),
                        description: str_field(item, &["description"]),
                        author: None,
                        enabled: false,
                        installed: false,
                        installable: true,
                        removable: false,
                        update_available: false,
                        location: None,
                        source: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

async fn plugin_http_get_json(url: &str) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .user_agent("buddy-switch")
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败：{e}"))?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("请求 {url} 失败：{e}"))?;
    if !response.status().is_success() {
        return Err(format!("请求 {url} 失败：HTTP {}", response.status()));
    }
    response
        .json::<Value>()
        .await
        .map_err(|e| format!("解析 {url} 响应失败：{e}"))
}

async fn fetch_agy_catalog() -> Result<Vec<PluginEntry>, String> {
    let (official, partners) = tokio::join!(
        plugin_http_get_json(AGY_OFFICIAL_CATALOG_URL),
        plugin_http_get_json(AGY_PARTNERS_CATALOG_URL)
    );
    let mut out: Vec<PluginEntry> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    match official {
        Ok(v) => out.extend(parse_agy_catalog_document(&v, AGY_OFFICIAL_MARKETPLACE)),
        Err(e) => errors.push(e),
    }
    match partners {
        Ok(v) => out.extend(parse_agy_catalog_document(&v, AGY_PARTNERS_MARKETPLACE)),
        Err(e) => errors.push(e),
    }
    if out.is_empty() {
        if errors.is_empty() {
            return Err("Antigravity 插件目录为空".into());
        }
        return Err(errors.join("\n"));
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|e| seen.insert(e.id.clone()));
    Ok(out)
}

async fn fetch_pi_catalog() -> Result<Vec<PluginEntry>, String> {
    let client = reqwest::Client::builder()
        .user_agent("buddy-switch")
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败：{e}"))?;
    let response = client
        .get(PI_REGISTRY_SEARCH_URL)
        .query(&[("text", PI_CATALOG_KEYWORD), ("size", "250")])
        .send()
        .await
        .map_err(|e| format!("查询 npm pi-package 目录失败：{e}"))?;
    if !response.status().is_success() {
        return Err(format!("查询 npm pi-package 目录失败：HTTP {}", response.status()));
    }
    let value: Value = response
        .json()
        .await
        .map_err(|e| format!("解析 npm 目录响应失败：{e}"))?;
    let entries = value
        .get("objects")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let pkg = item.get("package")?;
                    let name = str_field(pkg, &["name"])?;
                    Some(PluginEntry {
                        installed_id: None,
                        catalog_id: None,
                        id: format!("npm:{name}"),
                        name: name.clone(),
                        marketplace: None,
                        version: str_field(pkg, &["version"]),
                        description: str_field(pkg, &["description"]),
                        author: None,
                        enabled: false,
                        installed: false,
                        installable: true,
                        removable: false,
                        update_available: false,
                        location: None,
                        source: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(entries)
}

/// OpenClaw / Pi / Antigravity 的已安装列表（各自的命令形态与其它 4 个客户端不同）。
async fn list_installed_extended(app: PluginApp) -> Result<PluginListing, String> {
    let value = match app {
        PluginApp::Openclaw => parse_openclaw_installed(
            &run_json(app, &["plugins", "list", "--json"], LIST_TIMEOUT).await?,
        ),
        PluginApp::Agy => parse_agy_installed(
            &run_json(app, &["plugin", "list", "--json"], LIST_TIMEOUT).await?,
        ),
        PluginApp::Pi => {
            let out = run_cli(app, &["list"], LIST_TIMEOUT).await?;
            if !out.success {
                return Err(friendly_failure(&failure_detail(&out)));
            }
            let listed = parse_pi_list_output(&out.stdout)?;
            let packages = read_pi_settings()
                .ok()
                .and_then(|doc| doc.get("packages").and_then(Value::as_array).cloned())
                .unwrap_or_default();
            listed
                .into_iter()
                .map(|(source, install_path)| {
                    let (pkg_name, version, description) = install_path
                        .as_deref()
                        .map(pi_package_manifest)
                        .unwrap_or((None, None, None));
                    let enabled = packages
                        .iter()
                        .find(|pkg| pi_package_source(pkg) == Some(source.as_str()))
                        .map(|pkg| !pi_is_disabled(pkg))
                        .unwrap_or(true);
                    PluginEntry {
                        installed_id: None,
                        catalog_id: None,
                        id: source.clone(),
                        name: pkg_name.unwrap_or_else(|| pi_name_from_source(&source)),
                        marketplace: None,
                        version,
                        description,
                        author: None,
                        enabled,
                        installed: true,
                        installable: true,
                        removable: true,
                        update_available: false,
                        location: install_path,
                        source: Some(source),
                    }
                })
                .collect()
        }
        _ => Vec::new(),
    };
    Ok(PluginListing {
        app: app.as_str().into(),
        label: app.label().into(),
        cli_available: true,
        supports_marketplace: app.supports_marketplace(),
        supports_update: app.supports_update(),
        installed: value,
        marketplaces: Vec::new(),
        error: None,
    })
}

async fn list_catalog_extended(app: PluginApp) -> Result<PluginCatalog, String> {
    let entries = match app {
        PluginApp::Openclaw => parse_openclaw_catalog(
            &run_json(
                app,
                &["plugins", "marketplace", "entries", "--json"],
                NETWORK_TIMEOUT,
            )
            .await?,
        ),
        PluginApp::Agy => fetch_agy_catalog().await?,
        PluginApp::Pi => fetch_pi_catalog().await?,
        _ => Vec::new(),
    };
    Ok(PluginCatalog { entries })
}

// ---------------------------------------------------------------------------
// 对外操作
// ---------------------------------------------------------------------------

const LIST_TIMEOUT: Duration = Duration::from_secs(20);
const ACTION_TIMEOUT: Duration = Duration::from_secs(30);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(180);

fn listing_error(app: PluginApp, error: String) -> PluginListing {
    let missing = error == PLUGIN_CLI_NOT_INSTALLED;
    PluginListing {
        app: app.as_str().into(),
        label: app.label().into(),
        cli_available: !missing,
        supports_marketplace: app.supports_marketplace(),
        supports_update: app.supports_update(),
        installed: Vec::new(),
        marketplaces: Vec::new(),
        error: Some(error),
    }
}

/// 已安装插件 + 市场列表（CLI 未安装时 `cliAvailable = false`，不报错）。
pub async fn list_installed(app_key: &str) -> Result<PluginListing, String> {
    let app = PluginApp::parse(app_key).ok_or_else(|| format!("未知插件客户端：{app_key}"))?;
    if !cli_available(app) {
        return Ok(PluginListing {
            app: app.as_str().into(),
            label: app.label().into(),
            cli_available: false,
            supports_marketplace: app.supports_marketplace(),
            supports_update: app.supports_update(),
            installed: Vec::new(),
            marketplaces: Vec::new(),
            error: None,
        });
    }
    if matches!(app, PluginApp::Openclaw | PluginApp::Pi | PluginApp::Agy) {
        return Ok(match list_installed_extended(app).await {
            Ok(listing) => listing,
            Err(error) => listing_error(app, error),
        });
    }
    let installed = match run_json(app, &["plugin", "list", "--json"], LIST_TIMEOUT).await {
        Ok(value) => parse_listing(app, &value),
        Err(error) => return Ok(listing_error(app, error)),
    };
    let mut marketplaces = Vec::new();
    if app.supports_marketplace() {
        if let Ok(value) = run_json(
            app,
            &["plugin", "marketplace", "list", "--json"],
            LIST_TIMEOUT,
        )
        .await
        {
            marketplaces = parse_marketplaces(&value);
        }
    }
    Ok(PluginListing {
        app: app.as_str().into(),
        label: app.label().into(),
        cli_available: true,
        supports_marketplace: app.supports_marketplace(),
        supports_update: app.supports_update(),
        installed,
        marketplaces,
        error: None,
    })
}

/// 去掉 npm spec 的版本后缀：`name@1.2.3` → `name`，`@scope/name@1.2.3` → `@scope/name`。
fn strip_npm_version(spec: &str) -> &str {
    let search_from = if spec.starts_with('@') { 1 } else { 0 };
    match spec[search_from..].rfind('@') {
        Some(idx) if idx > 0 => &spec[..search_from + idx],
        _ => spec,
    }
}

/// 目录条目与已安装条目是否指向同一个插件（各客户端 id 形态不同，对应 cc-switch installedId/catalogId 匹配）。
fn catalog_entry_installed_in(app: PluginApp, catalog: &PluginEntry, installed: &[PluginEntry]) -> Option<String> {
    let catalog_bare = split_plugin_id(&catalog.id).0;
    let catalog_name = catalog.source.clone().unwrap_or_else(|| catalog_bare.clone());
    for inst in installed {
        let matched = match app {
            PluginApp::Agy => {
                let same_name = inst.id == catalog.id || inst.id == catalog_name || inst.id == catalog_bare;
                let market_ok = match (&inst.marketplace, &catalog.marketplace) {
                    (Some(a), Some(b)) => a == b,
                    _ => true,
                };
                same_name && market_ok
            }
            PluginApp::Openclaw => {
                let short = catalog.id.rsplit('/').next().unwrap_or(&catalog.id);
                let inst_short = inst
                    .id
                    .rsplit('/')
                    .next()
                    .unwrap_or(&inst.id)
                    .trim_start_matches("clawhub:");
                inst.id == catalog.id || inst.id == short || inst_short == short
            }
            PluginApp::Pi => {
                let catalog_pkg = catalog.id.trim_start_matches("npm:");
                let inst_pkg = strip_npm_version(inst.id.trim_start_matches("npm:"));
                inst.id == catalog.id || inst_pkg == catalog_pkg
            }
            _ => {
                inst.id == catalog.id
                    || inst.catalog_id.as_deref() == Some(catalog.id.as_str())
                    || catalog.installed_id.as_deref().is_some_and(|id| id == inst.id)
            }
        };
        if matched {
            return Some(inst.id.clone());
        }
    }
    None
}

/// 给目录条目回填 installed / installedId（对应 cc-switch `installedFromCatalog`）。
fn mark_catalog_installed(app: PluginApp, entries: &mut [PluginEntry], installed: &[PluginEntry]) {
    for entry in entries.iter_mut() {
        if let Some(installed_id) = catalog_entry_installed_in(app, entry, installed) {
            entry.installed = true;
            entry.installed_id = Some(installed_id);
        }
    }
}

/// 市场目录里的全部可安装插件（含已安装项；前端用「目录 − 已安装」得到发现）。
pub async fn list_catalog(app_key: &str) -> Result<PluginCatalog, String> {
    let app = PluginApp::parse(app_key).ok_or_else(|| format!("未知插件客户端：{app_key}"))?;
    let mut catalog = if matches!(app, PluginApp::Openclaw | PluginApp::Pi | PluginApp::Agy) {
        if app == PluginApp::Openclaw && !cli_available(app) {
            return Err(PLUGIN_CLI_NOT_INSTALLED.to_string());
        }
        list_catalog_extended(app).await?
    } else {
        if !cli_available(app) {
            return Err(PLUGIN_CLI_NOT_INSTALLED.to_string());
        }
        let value = run_json(
            app,
            &["plugin", "list", "--available", "--json"],
            NETWORK_TIMEOUT,
        )
        .await?;
        PluginCatalog {
            entries: parse_catalog(app, &value),
        }
    };
    // 用已安装列表回填 installed / installedId；已安装信息读取失败不挡目录展示。
    let installed = match list_installed(app_key).await {
        Ok(listing) if listing.cli_available => listing.installed,
        _ => Vec::new(),
    };
    mark_catalog_installed(app, &mut catalog.entries, &installed);
    Ok(catalog)
}

fn validate_plugin_id(id: &str) -> Result<(), String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err("插件 ID 不能为空".into());
    }
    if trimmed.starts_with('-') || trimmed.contains(char::is_whitespace) {
        return Err("插件 ID 不合法".into());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '_' | '-' | '/' | ':'))
    {
        return Err("插件 ID 包含非法字符".into());
    }
    Ok(())
}

fn validate_marketplace_input(source: &str) -> Result<String, String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err("请填写市场来源".into());
    }
    if trimmed.starts_with('-') || trimmed.contains(char::is_whitespace) {
        return Err("市场来源不合法".into());
    }
    if trimmed.len() > 300 {
        return Err("市场来源过长".into());
    }
    Ok(trimmed.to_string())
}

async fn run_action(app: PluginApp, args: &[&str], timeout: Duration) -> Result<PluginActionOutcome, String> {
    if !cli_available(app) {
        return Err(PLUGIN_CLI_NOT_INSTALLED.to_string());
    }
    let out = run_cli(app, args, timeout).await?;
    if out.success {
        Ok(PluginActionOutcome {
            needs_configuration: false,
            changed: true,
            message: None,
        })
    } else {
        Err(friendly_failure(&failure_detail(&out)))
    }
}

pub async fn install_plugin(app_key: &str, id: &str) -> Result<PluginActionOutcome, String> {
    let app = PluginApp::parse(app_key).ok_or_else(|| format!("未知插件客户端：{app_key}"))?;
    validate_plugin_id(id)?;
    match app {
        PluginApp::Claude => {
            run_action(
                app,
                &["plugin", "install", id, "--scope", "user", "--json"],
                NETWORK_TIMEOUT,
            )
            .await
        }
        PluginApp::Codex | PluginApp::Mcode => {
            run_action(app, &["plugin", "add", id, "--json"], NETWORK_TIMEOUT).await
        }
        PluginApp::GrokBuild => {
            run_action(app, &["plugin", "install", id, "--confirm"], NETWORK_TIMEOUT).await
        }
        PluginApp::Openclaw => {
            let source = format!("clawhub:{id}");
            run_action(
                app,
                &["plugins", "install", &source, "--accept-capabilities"],
                NETWORK_TIMEOUT,
            )
            .await
        }
        PluginApp::Pi => {
            if !is_safe_cli_arg(id) {
                return Err(pi_terminal_hint("install", id));
            }
            run_action(app, &["install", id], NETWORK_TIMEOUT).await
        }
        PluginApp::Agy => {
            let outcome = run_action(app, &["plugin", "install", id], NETWORK_TIMEOUT).await?;
            // 安装后若插件仍是停用状态，提示「已安装但还需要配置/启用」（cc-switch needsConfiguration）。
            let bare = split_plugin_id(id).0;
            let needs_configuration = list_installed(app_key)
                .await
                .map(|listing| {
                    listing
                        .installed
                        .iter()
                        .find(|entry| entry.id == id || entry.id == bare)
                        .is_some_and(|entry| !entry.enabled)
                })
                .unwrap_or(false);
            Ok(PluginActionOutcome {
                changed: outcome.changed,
                message: outcome.message,
                needs_configuration,
            })
        }
    }
}

pub async fn uninstall_plugin(app_key: &str, id: &str) -> Result<PluginActionOutcome, String> {
    let app = PluginApp::parse(app_key).ok_or_else(|| format!("未知插件客户端：{app_key}"))?;
    validate_plugin_id(id)?;
    match app {
        PluginApp::Claude => {
            run_action(
                app,
                &[
                    "plugin",
                    "uninstall",
                    id,
                    "--scope",
                    "user",
                    "--keep-data",
                    "--json",
                ],
                ACTION_TIMEOUT,
            )
            .await
        }
        PluginApp::Codex | PluginApp::Mcode => {
            run_action(app, &["plugin", "remove", id, "--json"], ACTION_TIMEOUT).await
        }
        PluginApp::GrokBuild => {
            run_action(app, &["plugin", "uninstall", id, "--confirm"], ACTION_TIMEOUT).await
        }
        PluginApp::Openclaw => {
            run_action(app, &["plugins", "uninstall", id, "--force"], ACTION_TIMEOUT).await
        }
        PluginApp::Pi => {
            if is_safe_cli_arg(id) {
                run_action(app, &["remove", id], NETWORK_TIMEOUT).await
            } else if pi_source_kind(id) == "local" {
                let changed = write_pi_package(id, "remove")?;
                Ok(PluginActionOutcome {
                    needs_configuration: false,
                    changed,
                    message: None,
                })
            } else {
                Err(pi_terminal_hint("remove", id))
            }
        }
        PluginApp::Agy => run_action(app, &["plugin", "uninstall", id], ACTION_TIMEOUT).await,
    }
}

pub async fn set_plugin_enabled(app_key: &str, id: &str, enabled: bool) -> Result<PluginActionOutcome, String> {
    let app = PluginApp::parse(app_key).ok_or_else(|| format!("未知插件客户端：{app_key}"))?;
    validate_plugin_id(id)?;
    let verb = if enabled { "enable" } else { "disable" };
    match app {
        PluginApp::Claude => {
            run_action(
                app,
                &["plugin", verb, id, "--scope", "user", "--json"],
                ACTION_TIMEOUT,
            )
            .await
        }
        PluginApp::Codex => {
            let changed = write_codex_plugin_enabled(id, enabled)?;
            Ok(PluginActionOutcome {
                needs_configuration: false,
                changed,
                message: None,
            })
        }
        PluginApp::Mcode => run_action(app, &["plugin", verb, id, "--json"], ACTION_TIMEOUT).await,
        PluginApp::GrokBuild => run_action(app, &["plugin", verb, id], ACTION_TIMEOUT).await,
        PluginApp::Openclaw => run_action(app, &["plugins", verb, id], ACTION_TIMEOUT).await,
        PluginApp::Pi => {
            let changed = write_pi_package(id, verb)?;
            Ok(PluginActionOutcome {
                needs_configuration: false,
                changed,
                message: None,
            })
        }
        PluginApp::Agy => run_action(app, &["plugin", verb, id], ACTION_TIMEOUT).await,
    }
}

pub async fn update_plugin(app_key: &str, id: &str) -> Result<PluginActionOutcome, String> {
    let app = PluginApp::parse(app_key).ok_or_else(|| format!("未知插件客户端：{app_key}"))?;
    validate_plugin_id(id)?;
    if !app.supports_update() {
        return Err(format!("{} 不支持插件更新", app.label()));
    }
    match app {
        PluginApp::Claude => {
            run_action(
                app,
                &["plugin", "update", id, "--scope", "user", "--json"],
                NETWORK_TIMEOUT,
            )
            .await
        }
        PluginApp::Codex => {
            let (_, market) = split_plugin_id(id);
            if let Some(market) = &market {
                // 先升级所在市场的目录；失败不挡后续（CLI 会给出明确错误）
                let _ = run_cli(
                    app,
                    &["plugin", "marketplace", "upgrade", market, "--json"],
                    NETWORK_TIMEOUT,
                )
                .await;
            }
            // 更新前记住停用状态：`plugin add` 重装后会把插件写回启用，需要恢复为停用
            // （对应 cc-switch Codex 更新流程里按 toggle epoch 保留 enabled=false 的逻辑）。
            let was_disabled = read_codex_config_text()
                .ok()
                .and_then(|text| codex_plugin_enabled_in_text(&text, id))
                .map(|enabled| !enabled)
                .unwrap_or(false);
            let outcome = run_action(app, &["plugin", "add", id, "--json"], NETWORK_TIMEOUT).await?;
            if was_disabled {
                let restored = write_codex_plugin_enabled(id, false)?;
                return Ok(PluginActionOutcome {
                    changed: outcome.changed || restored,
                    message: Some("更新完成，并保持该插件为停用状态".into()),
                    needs_configuration: outcome.needs_configuration,
                });
            }
            Ok(outcome)
        }
        PluginApp::GrokBuild => run_action(app, &["plugin", "update", id], NETWORK_TIMEOUT).await,
        PluginApp::Mcode => Err("MiniMax Code 不支持插件更新".into()),
        PluginApp::Openclaw => {
            if !cli_available(app) {
                return Err(PLUGIN_CLI_NOT_INSTALLED.to_string());
            }
            let out = run_cli(app, &["plugins", "update", id], NETWORK_TIMEOUT).await?;
            if !out.success {
                return Err(friendly_failure(&failure_detail(&out)));
            }
            let lower = strip_ansi_text(&out.stdout).to_ascii_lowercase();
            let unchanged = lower.contains("skipping")
                || lower.contains("up to date")
                || lower.contains("up-to-date")
                || lower.contains("already");
            Ok(PluginActionOutcome {
                needs_configuration: false,
                changed: !unchanged,
                message: unchanged.then(|| "已是最新版本".to_string()),
            })
        }
        PluginApp::Pi => {
            if pi_source_kind(id) == "local" {
                return Ok(PluginActionOutcome {
                    needs_configuration: false,
                    changed: false,
                    message: Some("本地来源包无法通过 CLI 自动更新".into()),
                });
            }
            if !is_safe_cli_arg(id) {
                return Err(pi_terminal_hint("update", id));
            }
            if !cli_available(app) {
                return Err(PLUGIN_CLI_NOT_INSTALLED.to_string());
            }
            let out = run_cli(app, &["update", id], NETWORK_TIMEOUT).await?;
            if !out.success {
                return Err(friendly_failure(&failure_detail(&out)));
            }
            let changed = strip_ansi_text(&out.stdout)
                .lines()
                .any(|line| line.trim_start().starts_with("Updating "));
            Ok(PluginActionOutcome {
                needs_configuration: false,
                changed,
                message: (!changed).then(|| "已是最新版本".to_string()),
            })
        }
        PluginApp::Agy => {
            let listing = list_installed(app_key).await?;
            let installed = listing
                .installed
                .iter()
                .find(|entry| entry.id == id)
                .cloned()
                .ok_or_else(|| format!("未找到已安装的 Antigravity 插件：{id}"))?;
            // 旧版 Antigravity 从市场装进数字目录的插件：重装时 agy 按清单名建目录，不一定原地覆盖，
            // 可能另装一份，所以不代为更新，让用户卸载后在「发现」里重装（对齐 cc-switch）。
            if is_legacy_numeric_dir(&installed.id)
                && !installed.marketplace.as_deref().unwrap_or("").is_empty()
            {
                return Err(PLUGIN_UPDATE_NEEDS_REINSTALL.into());
            }
            let catalog = list_catalog(app_key).await?;
            let remote = catalog
                .entries
                .iter()
                .find(|entry| {
                    entry.id == installed.id
                        || (entry.source.as_deref() == Some(installed.id.as_str())
                            && entry.marketplace == installed.marketplace)
                        || entry
                            .source
                            .as_deref()
                            .is_some_and(|name| name == installed.id)
                })
                .cloned()
                // 不是从市场装的（GitHub 地址 / 本地目录 / 从其它工具导入）：查不到上游版本，
                // 不报「已是最新」，让用户从原安装来源更新。
                .ok_or_else(|| PLUGIN_UPDATE_UNSUPPORTED_SOURCE.to_string())?;
            if remote.version.is_some() && remote.version == installed.version {
                return Ok(PluginActionOutcome {
                    needs_configuration: false,
                    changed: false,
                    message: Some("已是最新版本".into()),
                });
            }
            run_action(app, &["plugin", "install", &remote.id], NETWORK_TIMEOUT).await
        }
    }
}

pub async fn add_marketplace(app_key: &str, source: &str) -> Result<PluginActionOutcome, String> {
    let app = PluginApp::parse(app_key).ok_or_else(|| format!("未知插件客户端：{app_key}"))?;
    if !app.supports_marketplace() {
        return Err(format!("{} 不支持市场管理", app.label()));
    }
    let source = validate_marketplace_input(source)?;
    match app {
        PluginApp::Claude | PluginApp::Codex => {
            run_action(
                app,
                &["plugin", "marketplace", "add", &source, "--json"],
                NETWORK_TIMEOUT,
            )
            .await
        }
        PluginApp::GrokBuild => {
            run_action(app, &["plugin", "marketplace", "add", &source], NETWORK_TIMEOUT).await
        }
        _ => Err(format!("{} 不支持市场管理", app.label())),
    }
}

pub async fn remove_marketplace(app_key: &str, name: &str) -> Result<PluginActionOutcome, String> {
    let app = PluginApp::parse(app_key).ok_or_else(|| format!("未知插件客户端：{app_key}"))?;
    if !app.supports_marketplace() {
        return Err(format!("{} 不支持市场管理", app.label()));
    }
    let name = validate_marketplace_input(name)?;
    match app {
        PluginApp::Claude | PluginApp::Codex => {
            run_action(
                app,
                &["plugin", "marketplace", "remove", &name, "--json"],
                ACTION_TIMEOUT,
            )
            .await
        }
        PluginApp::GrokBuild => {
            run_action(app, &["plugin", "marketplace", "remove", &name], ACTION_TIMEOUT).await
        }
        _ => Err(format!("{} 不支持市场管理", app.label())),
    }
}

/// 逐个刷新所有已登记市场，一个失败不挡其余。
pub async fn refresh_marketplaces(app_key: &str) -> Result<PluginActionOutcome, String> {
    let app = PluginApp::parse(app_key).ok_or_else(|| format!("未知插件客户端：{app_key}"))?;
    if !app.supports_marketplace() {
        return Err(format!("{} 不支持市场管理", app.label()));
    }
    let listing = list_installed(app_key).await?;
    if !listing.cli_available {
        return Err(PLUGIN_CLI_NOT_INSTALLED.to_string());
    }
    if listing.marketplaces.is_empty() {
        return Ok(PluginActionOutcome {
            needs_configuration: false,
            changed: false,
            message: Some("还没有登记的市场".into()),
        });
    }
    let mut failures = Vec::new();
    for market in &listing.marketplaces {
        let args: Vec<&str> = match app {
            PluginApp::Claude => vec!["plugin", "marketplace", "update", &market.name, "--json"],
            PluginApp::Codex => vec!["plugin", "marketplace", "upgrade", &market.name, "--json"],
            PluginApp::GrokBuild => vec!["plugin", "marketplace", "update", &market.name],
            _ => continue,
        };
        if let Err(err) = run_action(app, &args, NETWORK_TIMEOUT).await {
            failures.push(format!("{}：{err}", market.name));
        }
    }
    if failures.is_empty() {
        Ok(PluginActionOutcome {
            needs_configuration: false,
            changed: true,
            message: None,
        })
    } else {
        Err(failures.join("；"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_json_payload_with_noise() {
        let noisy = "warning: something\n[{\"id\":\"a@m\",\"name\":\"a\",\"enabled\":true}]\n";
        let value = parse_json_payload(noisy).unwrap();
        assert!(value.is_array());
    }

    #[test]
    fn parses_listing_entries() {
        let value = serde_json::json!({
            "installed": [
                {"pluginId": "pdf@official", "name": "pdf", "version": "1.0.0", "enabled": true},
                {"id": "x@m", "disabled": true}
            ]
        });
        let entries = parse_listing(PluginApp::Claude, &value);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, "pdf@official");
        assert_eq!(entries[0].marketplace.as_deref(), Some("official"));
        assert!(entries[0].enabled);
        assert!(!entries[1].enabled);
    }

    #[test]
    fn parses_catalog_from_available() {
        let value = serde_json::json!({"installed": [], "available": [{"pluginId": "a@m", "version": "2"}]});
        let entries = parse_catalog(PluginApp::Claude, &value);
        assert_eq!(entries.len(), 1);
        assert!(!entries[0].installed);
        assert!(entries[0].installable);
    }

    #[test]
    fn splits_plugin_ids() {
        assert_eq!(split_plugin_id("a@m"), ("a".into(), Some("m".into())));
        assert_eq!(split_plugin_id("plain"), ("plain".into(), None));
    }

    #[test]
    fn validates_plugin_ids() {
        assert!(validate_plugin_id("pdf@official").is_ok());
        assert!(validate_plugin_id("-rf").is_err());
        assert!(validate_plugin_id("a b").is_err());
        assert!(validate_plugin_id("").is_err());
    }

    #[test]
    fn strips_npm_versions_and_matches_installed_catalog() {
        assert_eq!(strip_npm_version("name@1.2.3"), "name");
        assert_eq!(strip_npm_version("@scope/name@1.2.3"), "@scope/name");
        assert_eq!(strip_npm_version("@scope/name"), "@scope/name");
        assert_eq!(strip_npm_version("name"), "name");

        // Agy：目录 id 为 name@marketplace，已安装 id 为裸 name 且 marketplace 需一致
        let agy_catalog = PluginEntry {
            id: "demo@official".into(),
            source: Some("demo".into()),
            marketplace: Some("official".into()),
            ..Default::default()
        };
        let agy_installed = PluginEntry {
            id: "demo".into(),
            marketplace: Some("official".into()),
            enabled: true,
            ..Default::default()
        };
        let other_market = PluginEntry {
            id: "demo".into(),
            marketplace: Some("partners".into()),
            ..Default::default()
        };
        assert_eq!(
            catalog_entry_installed_in(PluginApp::Agy, &agy_catalog, &[agy_installed.clone()]).as_deref(),
            Some("demo")
        );
        assert_eq!(catalog_entry_installed_in(PluginApp::Agy, &agy_catalog, &[other_market]), None);

        // Pi：目录 id 为 npm:name，已安装为 npm:name@ver 或 name@ver
        let pi_catalog = PluginEntry {
            id: "npm:my-pkg".into(),
            ..Default::default()
        };
        let pi_installed = PluginEntry {
            id: "npm:my-pkg@1.0.0".into(),
            ..Default::default()
        };
        assert_eq!(
            catalog_entry_installed_in(PluginApp::Pi, &pi_catalog, &[pi_installed]).as_deref(),
            Some("npm:my-pkg@1.0.0")
        );
        let pi_scoped = PluginEntry {
            id: "@scope/other@2.0.0".into(),
            ..Default::default()
        };
        let pi_scoped_catalog = PluginEntry {
            id: "npm:@scope/other".into(),
            ..Default::default()
        };
        assert!(catalog_entry_installed_in(PluginApp::Pi, &pi_scoped_catalog, &[pi_scoped]).is_some());

        // OpenClaw：目录 id 可能带 @scope/ 前缀，与已安装短名匹配
        let oc_catalog = PluginEntry {
            id: "@acme/tools".into(),
            ..Default::default()
        };
        let oc_installed = PluginEntry {
            id: "tools".into(),
            ..Default::default()
        };
        assert_eq!(
            catalog_entry_installed_in(PluginApp::Openclaw, &oc_catalog, &[oc_installed]).as_deref(),
            Some("tools")
        );

        // 回填 installed / installedId
        let mut entries = vec![agy_catalog];
        mark_catalog_installed(PluginApp::Agy, &mut entries, &[agy_installed]);
        assert!(entries[0].installed);
        assert_eq!(entries[0].installed_id.as_deref(), Some("demo"));
    }

    #[test]
    fn failure_outputs_map_to_plugin_error_codes() {
        assert_eq!(friendly_failure("NEEDS_TERMINAL_CONFIRM: shownCommand"), PLUGIN_NEEDS_TERMINAL_CONFIRM);
        assert_eq!(friendly_failure("plugin is in use by another process"), PLUGIN_IN_USE);
        assert_eq!(friendly_failure("目录正被占用"), PLUGIN_IN_USE);
        assert_eq!(friendly_failure("PLUGIN_AUTH_REQUIRED\n"), PLUGIN_AUTH_REQUIRED);
        assert_eq!(friendly_failure("something else"), "something else");
        // 错误码就是纯字符串，不带中文或附加输出
        assert_eq!(PLUGIN_CLI_NOT_INSTALLED, "PLUGIN_CLI_NOT_INSTALLED");
        assert_eq!(PLUGIN_UPDATE_NEEDS_REINSTALL, "PLUGIN_UPDATE_NEEDS_REINSTALL");
        assert_eq!(PLUGIN_UPDATE_UNSUPPORTED_SOURCE, "PLUGIN_UPDATE_UNSUPPORTED_SOURCE");
        // CLI 缺失时列表标记 cliAvailable = false
        let listing = listing_error(PluginApp::Claude, PLUGIN_CLI_NOT_INSTALLED.into());
        assert!(!listing.cli_available);
        assert_eq!(listing.error.as_deref(), Some(PLUGIN_CLI_NOT_INSTALLED));
        assert!(listing_error(PluginApp::Claude, "boom".into()).cli_available);
    }

    #[test]
    fn legacy_numeric_antigravity_dirs_are_detected() {
        assert!(is_legacy_numeric_dir("-1234567890"));
        assert!(!is_legacy_numeric_dir("-"));
        assert!(!is_legacy_numeric_dir("demo"));
        assert!(!is_legacy_numeric_dir("-12a"));
        assert!(!is_legacy_numeric_dir("123456"));
    }
}