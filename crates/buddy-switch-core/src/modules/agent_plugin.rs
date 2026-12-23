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
}

impl PluginApp {
    pub const ALL: [PluginApp; 4] = [
        PluginApp::Claude,
        PluginApp::Codex,
        PluginApp::GrokBuild,
        PluginApp::Mcode,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PluginApp::Claude => "claude",
            PluginApp::Codex => "codex",
            PluginApp::GrokBuild => "grokbuild",
            PluginApp::Mcode => "mcode",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PluginApp::Claude => "Claude Code",
            PluginApp::Codex => "Codex",
            PluginApp::GrokBuild => "Grok Build",
            PluginApp::Mcode => "MiniMax Code",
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
        }
    }

    pub fn supports_marketplace(self) -> bool {
        !matches!(self, PluginApp::Mcode)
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

fn friendly_failure(detail: &str) -> String {
    if detail.contains("NEEDS_TERMINAL_CONFIRM") || detail.to_ascii_lowercase().contains("terminal") {
        return "该插件需要你在终端里亲自确认，无法在应用内代为同意；请在终端运行相应 install 命令".into();
    }
    detail.to_string()
}

async fn run_cli_raw(app: PluginApp, args: &[&str], timeout: Duration) -> Result<CliOutput, CliError> {
    let exe = find_command(app.cli_name()).ok_or_else(|| {
        CliError::Missing(format!(
            "未检测到 {} CLI（{}），请先安装并确保它在 PATH 中",
            app.label(),
            app.cli_name()
        ))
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
// 对外操作
// ---------------------------------------------------------------------------

const LIST_TIMEOUT: Duration = Duration::from_secs(20);
const ACTION_TIMEOUT: Duration = Duration::from_secs(30);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(180);

fn listing_error(app: PluginApp, error: String) -> PluginListing {
    PluginListing {
        app: app.as_str().into(),
        label: app.label().into(),
        cli_available: true,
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

/// 市场目录里的全部可安装插件（含已安装项；前端用「目录 − 已安装」得到发现）。
pub async fn list_catalog(app_key: &str) -> Result<PluginCatalog, String> {
    let app = PluginApp::parse(app_key).ok_or_else(|| format!("未知插件客户端：{app_key}"))?;
    if !cli_available(app) {
        return Err(format!(
            "未检测到 {} CLI（{}），请先安装并确保它在 PATH 中",
            app.label(),
            app.cli_name()
        ));
    }
    let value = run_json(
        app,
        &["plugin", "list", "--available", "--json"],
        NETWORK_TIMEOUT,
    )
    .await?;
    Ok(PluginCatalog {
        entries: parse_catalog(app, &value),
    })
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
        return Err(format!(
            "未检测到 {} CLI（{}），请先安装并确保它在 PATH 中",
            app.label(),
            app.cli_name()
        ));
    }
    let out = run_cli(app, args, timeout).await?;
    if out.success {
        Ok(PluginActionOutcome {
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
                changed,
                message: None,
            })
        }
        PluginApp::Mcode => run_action(app, &["plugin", verb, id, "--json"], ACTION_TIMEOUT).await,
        PluginApp::GrokBuild => run_action(app, &["plugin", verb, id], ACTION_TIMEOUT).await,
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
            run_action(app, &["plugin", "add", id, "--json"], NETWORK_TIMEOUT).await
        }
        PluginApp::GrokBuild => run_action(app, &["plugin", "update", id], NETWORK_TIMEOUT).await,
        PluginApp::Mcode => Err("MiniMax Code 不支持插件更新".into()),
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
        PluginApp::Mcode => Err("MiniMax Code 不支持市场管理".into()),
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
        PluginApp::Mcode => Err("MiniMax Code 不支持市场管理".into()),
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
        return Err(format!("未检测到 {} CLI", app.label()));
    }
    if listing.marketplaces.is_empty() {
        return Ok(PluginActionOutcome {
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
            PluginApp::Mcode => continue,
        };
        if let Err(err) = run_action(app, &args, NETWORK_TIMEOUT).await {
            failures.push(format!("{}：{err}", market.name));
        }
    }
    if failures.is_empty() {
        Ok(PluginActionOutcome {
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
}