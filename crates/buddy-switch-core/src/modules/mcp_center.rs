//! MCP 服务中心（完整移植 cc-switch 统一 MCP 面板的后端）。
//!
//! 设计对照 cc-switch `app_config::McpServer` + `services/mcp.rs` + `commands/mcp.rs`：
//!
//! * **统一库**：`<store_dir>/mcp-center/servers.json` 保存 `id → McpServer`，每个服务器带
//!   `apps` 逐客户端启用矩阵；这是唯一事实来源，各客户端配置文件由它投影。
//! * **逐客户端写读**：开关某一客户端 = 把该服务器写进（或移出）该客户端的原生配置
//!   （见 [`super::mcp_center_apps`]）。新增 / 编辑保存时同步到所有已启用客户端；
//!   编辑里取消勾选的客户端会被移除。
//! * **发现与导入**：扫描各客户端原生配置里「尚未纳入管理」的服务器，
//!   可忽略（持久化在 `ignored`）或按 id 选择导入。
//! * **重新同步**：按库 + 矩阵重写全部（或指定）客户端的原生配置。
//! * **连通性检测**：stdio 拉起子进程做 `initialize` 握手；http / sse 走 HTTP 探测，
//!   401/403 判定为需要授权。
//! * **不可读条目**：`servers` 里无法解析成 `McpServer` 的条目单独列出，只能删除。

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::config::{atomic_write, store_dir};
use super::mcp_center_apps::{self as apps, spec_transport_type, validate_server_spec};

// ---------------------------------------------------------------------------
// 客户端枚举
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum McpApp {
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "gemini")]
    Gemini,
    #[serde(rename = "grokbuild")]
    GrokBuild,
    #[serde(rename = "opencode")]
    OpenCode,
    #[serde(rename = "agy")]
    Agy,
    #[serde(rename = "copilot")]
    Copilot,
    #[serde(rename = "dsh")]
    Dsh,
    #[serde(rename = "kimi")]
    Kimi,
    #[serde(rename = "codebuddy")]
    Codebuddy,
    #[serde(rename = "mcode")]
    Mcode,
    #[serde(rename = "pi")]
    Pi,
    #[serde(rename = "omp")]
    Omp,
    #[serde(rename = "zcode")]
    Zcode,
    #[serde(rename = "hermes")]
    Hermes,
    #[serde(rename = "workbuddy")]
    WorkBuddy,
    #[serde(rename = "qoder")]
    Qoder,
}

impl McpApp {
    /// 支持 MCP 矩阵的全部客户端（17 个，与 cc-switch `McpApps` 字段一一对应）。
    pub const SUPPORTED: [McpApp; 17] = [
        McpApp::Claude,
        McpApp::Codex,
        McpApp::Gemini,
        McpApp::GrokBuild,
        McpApp::OpenCode,
        McpApp::Agy,
        McpApp::Copilot,
        McpApp::Kimi,
        McpApp::Codebuddy,
        McpApp::Mcode,
        McpApp::Hermes,
        McpApp::Dsh,
        McpApp::WorkBuddy,
        McpApp::Pi,
        McpApp::Omp,
        McpApp::Zcode,
        McpApp::Qoder,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            McpApp::Claude => "claude",
            McpApp::Codex => "codex",
            McpApp::Gemini => "gemini",
            McpApp::GrokBuild => "grokbuild",
            McpApp::OpenCode => "opencode",
            McpApp::Agy => "agy",
            McpApp::Copilot => "copilot",
            McpApp::Dsh => "dsh",
            McpApp::Kimi => "kimi",
            McpApp::Codebuddy => "codebuddy",
            McpApp::Mcode => "mcode",
            McpApp::Pi => "pi",
            McpApp::Omp => "omp",
            McpApp::Zcode => "zcode",
            McpApp::Hermes => "hermes",
            McpApp::WorkBuddy => "workbuddy",
            McpApp::Qoder => "qoder",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            McpApp::Claude => "Claude Code",
            McpApp::Codex => "Codex",
            McpApp::Gemini => "Gemini CLI",
            McpApp::GrokBuild => "Grok Build",
            McpApp::OpenCode => "OpenCode",
            McpApp::Agy => "Antigravity",
            McpApp::Copilot => "GitHub Copilot",
            McpApp::Dsh => "DeepSeek Harness",
            McpApp::Kimi => "Kimi Code",
            McpApp::Codebuddy => "CodeBuddy",
            McpApp::Mcode => "MiniMax Code",
            McpApp::Pi => "Pi",
            McpApp::Omp => "Oh My Pi",
            McpApp::Zcode => "ZCode",
            McpApp::Hermes => "Hermes",
            McpApp::WorkBuddy => "WorkBuddy",
            McpApp::Qoder => "Qoder CLI",
        }
    }

    pub fn parse(value: &str) -> Option<McpApp> {
        McpApp::SUPPORTED
            .iter()
            .find(|app| app.as_str() == value)
            .copied()
    }
}

/// 逐客户端启用矩阵。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct McpApps {
    pub claude: bool,
    pub codex: bool,
    pub gemini: bool,
    pub grokbuild: bool,
    pub opencode: bool,
    pub agy: bool,
    pub copilot: bool,
    pub dsh: bool,
    pub kimi: bool,
    pub codebuddy: bool,
    pub mcode: bool,
    pub pi: bool,
    pub omp: bool,
    pub zcode: bool,
    pub hermes: bool,
    pub workbuddy: bool,
    pub qoder: bool,
}

impl McpApps {
    pub fn get(&self, app: McpApp) -> bool {
        match app {
            McpApp::Claude => self.claude,
            McpApp::Codex => self.codex,
            McpApp::Gemini => self.gemini,
            McpApp::GrokBuild => self.grokbuild,
            McpApp::OpenCode => self.opencode,
            McpApp::Agy => self.agy,
            McpApp::Copilot => self.copilot,
            McpApp::Dsh => self.dsh,
            McpApp::Kimi => self.kimi,
            McpApp::Codebuddy => self.codebuddy,
            McpApp::Mcode => self.mcode,
            McpApp::Pi => self.pi,
            McpApp::Omp => self.omp,
            McpApp::Zcode => self.zcode,
            McpApp::Hermes => self.hermes,
            McpApp::WorkBuddy => self.workbuddy,
            McpApp::Qoder => self.qoder,
        }
    }

    pub fn set(&mut self, app: McpApp, value: bool) {
        match app {
            McpApp::Claude => self.claude = value,
            McpApp::Codex => self.codex = value,
            McpApp::Gemini => self.gemini = value,
            McpApp::GrokBuild => self.grokbuild = value,
            McpApp::OpenCode => self.opencode = value,
            McpApp::Agy => self.agy = value,
            McpApp::Copilot => self.copilot = value,
            McpApp::Dsh => self.dsh = value,
            McpApp::Kimi => self.kimi = value,
            McpApp::Codebuddy => self.codebuddy = value,
            McpApp::Mcode => self.mcode = value,
            McpApp::Pi => self.pi = value,
            McpApp::Omp => self.omp = value,
            McpApp::Zcode => self.zcode = value,
            McpApp::Hermes => self.hermes = value,
            McpApp::WorkBuddy => self.workbuddy = value,
            McpApp::Qoder => self.qoder = value,
        }
    }

    pub fn is_empty(&self) -> bool {
        McpApp::SUPPORTED.iter().all(|app| !self.get(*app))
    }
}

/// 库里的一个 MCP 服务器（字段与 cc-switch `McpServer` 对齐）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    pub id: String,
    pub name: String,
    pub server: Value,
    #[serde(default)]
    pub apps: McpApps,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub docs: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpUnreadable {
    pub id: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredMcp {
    pub id: String,
    pub apps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedApp {
    pub app: String,
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpDiscovery {
    pub servers: Vec<DiscoveredMcp>,
    pub failed_apps: Vec<FailedApp>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpAppInfo {
    pub app: String,
    pub label: String,
    pub path: String,
    pub available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCenterView {
    pub servers: Vec<McpServer>,
    pub unreadable: Vec<McpUnreadable>,
    pub discovery: McpDiscovery,
    pub ignored: Vec<String>,
    pub app_infos: Vec<McpAppInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSyncOutcome {
    pub app: String,
    pub label: String,
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpImportResult {
    pub imported: usize,
    pub failures: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpConnectivityResult {
    pub server_id: String,
    /// `connected` | `authRequired` | `failed`
    pub status: String,
    #[serde(default)]
    pub detail: Option<String>,
}

// ---------------------------------------------------------------------------
// 库文件读写
// ---------------------------------------------------------------------------

fn library_path() -> PathBuf {
    store_dir().join("mcp-center").join("servers.json")
}

struct LibraryRaw {
    doc: Value,
    servers: BTreeMap<String, McpServer>,
    unreadable_raw: BTreeMap<String, Value>,
    unreadable: Vec<McpUnreadable>,
    ignored: Vec<String>,
}

fn load_raw() -> LibraryRaw {
    let path = library_path();
    let doc = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| json!({"version": 1, "servers": {}}));
    let mut servers = BTreeMap::new();
    let mut unreadable_raw = BTreeMap::new();
    let mut unreadable = Vec::new();
    if let Some(map) = doc.get("servers").and_then(Value::as_object) {
        for (id, raw) in map {
            match serde_json::from_value::<McpServer>(raw.clone()) {
                Ok(mut server) => {
                    server.id = id.clone();
                    if server.name.trim().is_empty() {
                        server.name = id.clone();
                    }
                    servers.insert(id.clone(), server);
                }
                Err(err) => {
                    unreadable.push(McpUnreadable {
                        id: id.clone(),
                        error: err.to_string(),
                    });
                    unreadable_raw.insert(id.clone(), raw.clone());
                }
            }
        }
    }
    let ignored: Vec<String> = doc
        .get("ignored")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    LibraryRaw {
        doc,
        servers,
        unreadable_raw,
        unreadable,
        ignored,
    }
}

fn save_raw(lib: &LibraryRaw) -> Result<(), String> {
    let mut doc = lib.doc.clone();
    if !doc.is_object() {
        doc = json!({});
    }
    let root = doc.as_object_mut().unwrap();
    root.insert("version".into(), json!(1));
    let mut servers = Map::new();
    for (id, raw) in &lib.unreadable_raw {
        servers.insert(id.clone(), raw.clone());
    }
    for (id, server) in &lib.servers {
        servers.insert(id.clone(), serde_json::to_value(server).map_err(|e| e.to_string())?);
    }
    root.insert("servers".into(), Value::Object(servers));
    root.insert(
        "ignored".into(),
        Value::Array(lib.ignored.iter().map(|id| json!(id)).collect()),
    );
    let path = library_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录 {} 失败：{e}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    atomic_write(&path, &text).map_err(|e| format!("写入 {} 失败：{e}", path.display()))
}

// ---------------------------------------------------------------------------
// 发现 / 视图
// ---------------------------------------------------------------------------

/// 扫描所有客户端原生配置里尚未纳入本库管理的服务器（跳过 `ignored`）。
fn scan_unmanaged(servers: &BTreeMap<String, McpServer>, ignored: &[String]) -> McpDiscovery {
    let ignored_set: BTreeSet<&str> = ignored.iter().map(String::as_str).collect();
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut failed_apps = Vec::new();
    for app in McpApp::SUPPORTED {
        match apps::read_app(app) {
            Ok(entries) => {
                for id in entries.keys() {
                    if servers.contains_key(id) || ignored_set.contains(id.as_str()) {
                        continue;
                    }
                    found.entry(id.clone()).or_default().push(app.as_str().to_string());
                }
            }
            Err(error) => failed_apps.push(FailedApp {
                app: app.as_str().to_string(),
                error,
            }),
        }
    }
    McpDiscovery {
        servers: found
            .into_iter()
            .map(|(id, apps)| DiscoveredMcp { id, apps })
            .collect(),
        failed_apps,
    }
}

fn app_infos() -> Vec<McpAppInfo> {
    McpApp::SUPPORTED
        .iter()
        .map(|app| McpAppInfo {
            app: app.as_str().to_string(),
            label: app.label().to_string(),
            path: apps::app_config_path(*app),
            available: apps::app_available(*app),
        })
        .collect()
}

fn sorted_servers(map: &BTreeMap<String, McpServer>) -> Vec<McpServer> {
    let mut list: Vec<McpServer> = map.values().cloned().collect();
    list.sort_by(|a, b| {
        let an = a.name.to_lowercase();
        let bn = b.name.to_lowercase();
        an.cmp(&bn).then_with(|| a.id.cmp(&b.id))
    });
    list
}

/// 面板首屏 / 刷新：服务器列表 + 不可读条目 + 未管理发现 + 客户端配置位置。
pub fn list_view() -> McpCenterView {
    let lib = load_raw();
    let discovery = scan_unmanaged(&lib.servers, &lib.ignored);
    let mut unreadable = lib.unreadable;
    unreadable.sort_by(|a, b| a.id.cmp(&b.id));
    McpCenterView {
        servers: sorted_servers(&lib.servers),
        unreadable,
        discovery,
        ignored: lib.ignored,
        app_infos: app_infos(),
    }
}

/// 单独重新扫描未管理服务器（发现横幅刷新 / 重试）。
pub fn scan_unmanaged_servers() -> McpDiscovery {
    let lib = load_raw();
    scan_unmanaged(&lib.servers, &lib.ignored)
}

// ---------------------------------------------------------------------------
// 保存 / 开关 / 删除
// ---------------------------------------------------------------------------

/// 待保存的服务器（新增或编辑）。`original_id` 用于编辑时改 id。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerDraft {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub server: Value,
    #[serde(default)]
    pub apps: McpApps,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub docs: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub original_id: Option<String>,
}

fn normalize_optional(value: Option<&String>) -> Option<String> {
    value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 新增或编辑服务器：先写各客户端原生配置，全部成功后才落库；任一客户端写失败则不改库。
#[allow(clippy::if_same_then_else)]
pub fn save_server(draft: McpServerDraft) -> Result<McpServer, String> {
    let id = draft.id.trim().to_string();
    if id.is_empty() {
        return Err("请填写服务器 ID".into());
    }
    if id.contains(char::is_whitespace) {
        return Err("服务器 ID 不能包含空白字符".into());
    }
    let name = {
        let n = draft.name.trim();
        if n.is_empty() { id.clone() } else { n.to_string() }
    };
    validate_server_spec(&draft.server)?;
    let mut lib = load_raw();
    let original_id = draft
        .original_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != id)
        .map(str::to_string);
    if original_id.is_none() && lib.servers.contains_key(&id) {
        // 同 id 覆盖，视为编辑
    }

    // 1) 写入各客户端（按草稿里的 apps 开关）
    let mut failures = Vec::new();
    for app in McpApp::SUPPORTED {
        let enabled = draft.apps.get(app);
        if enabled {
            if let Err(err) = apps::write_app(app, &id, Some(&draft.server)) {
                failures.push(format!("{}：{err}", app.label()));
            }
        } else {
            // 取消勾选的历史启用客户端要移除；新增时也顺手清理同名残留
            let had = lib.servers.get(&id).map(|s| s.apps.get(app)).unwrap_or(false);
            if had {
                if let Err(err) = apps::write_app(app, &id, None) {
                    failures.push(format!("{}：{err}", app.label()));
                }
            }
        }
    }
    // 2) 编辑时改了 id：把旧 id 从原先启用的客户端移除，并从库里换键
    if let Some(old_id) = &original_id {
        if let Some(old) = lib.servers.get(old_id).cloned() {
            for app in McpApp::SUPPORTED {
                if old.apps.get(app) && draft.apps.get(app) && old_id != &id {
                    let _ = apps::write_app(app, old_id, None);
                } else if old.apps.get(app) {
                    let _ = apps::write_app(app, old_id, None);
                }
            }
            lib.servers.remove(old_id);
        }
    }
    if !failures.is_empty() {
        return Err(format!("同步到客户端失败：{}", failures.join("；")));
    }

    let server = McpServer {
        id: id.clone(),
        name,
        server: draft.server,
        apps: draft.apps,
        description: normalize_optional(draft.description.as_ref()),
        homepage: normalize_optional(draft.homepage.as_ref()),
        docs: normalize_optional(draft.docs.as_ref()),
        tags: draft
            .tags
            .into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect(),
    };
    lib.servers.insert(id, server.clone());
    save_raw(&lib)?;
    Ok(server)
}

/// 开关某客户端：开启 = 写进该客户端原生配置；关闭 = 移除（或在原生里禁用）。
pub fn toggle_app(server_id: &str, app_key: &str, enabled: bool) -> Result<McpServer, String> {
    let app = McpApp::parse(app_key).ok_or_else(|| format!("未知客户端：{app_key}"))?;
    if !McpApp::SUPPORTED.contains(&app) {
        return Err(format!("{} 暂不支持自动写入 MCP 配置", app.label()));
    }
    let mut lib = load_raw();
    let server = lib
        .servers
        .get(server_id)
        .cloned()
        .ok_or_else(|| format!("未找到 MCP 服务器：{server_id}"))?;
    let spec = Some(&server.server);
    apps::write_app(app, server_id, if enabled { spec } else { None })
        .map_err(|err| format!("{}：{err}", app.label()))?;
    let mut updated = server;
    updated.apps.set(app, enabled);
    lib.servers.insert(server_id.to_string(), updated.clone());
    save_raw(&lib)?;
    Ok(updated)
}

/// 删除服务器：从所有已启用客户端移除，全部成功后再从库里删掉。
pub fn delete_server(server_id: &str) -> Result<Vec<McpSyncOutcome>, String> {
    let mut lib = load_raw();
    let server = lib
        .servers
        .get(server_id)
        .cloned()
        .ok_or_else(|| format!("未找到 MCP 服务器：{server_id}"))?;
    let mut outcomes = Vec::new();
    let mut failed = false;
    for app in McpApp::SUPPORTED {
        if !server.apps.get(app) {
            continue;
        }
        match apps::write_app(app, server_id, None) {
            Ok(()) => outcomes.push(McpSyncOutcome {
                app: app.as_str().into(),
                label: app.label().into(),
                ok: true,
                error: None,
            }),
            Err(error) => {
                failed = true;
                outcomes.push(McpSyncOutcome {
                    app: app.as_str().into(),
                    label: app.label().into(),
                    ok: false,
                    error: Some(error),
                });
            }
        }
    }
    if failed {
        return Err("部分客户端移除失败，服务器仍保留在库中，可重试删除".into());
    }
    lib.servers.remove(server_id);
    save_raw(&lib)?;
    Ok(outcomes)
}

/// 删除不可读条目（只动原始条目，不影响其它服务器）。
pub fn delete_unreadable(id: &str) -> Result<Vec<McpUnreadable>, String> {
    let mut lib = load_raw();
    if !lib.unreadable_raw.contains_key(id) {
        return Err(format!("未找到不可读条目：{id}"));
    }
    lib.unreadable_raw.remove(id);
    lib.unreadable.retain(|u| u.id != id);
    save_raw(&lib)?;
    Ok(lib.unreadable)
}

/// 忽略若干「未管理服务器」发现（不再提示）。
pub fn ignore_discoveries(ids: &[String]) -> Result<Vec<String>, String> {
    let mut lib = load_raw();
    for id in ids {
        if !lib.ignored.contains(id) {
            lib.ignored.push(id.clone());
        }
    }
    save_raw(&lib)?;
    Ok(lib.ignored)
}

// ---------------------------------------------------------------------------
// 导入 / 重新同步
// ---------------------------------------------------------------------------

/// 把各客户端原生配置里的 MCP 服务器导入统一库。
///
/// * `ids = None`：全量导入全部客户端；`Some(list)`：只导入这些服务器 id。
/// * 已有服务器：传输定义一致则勾选该客户端；传输冲突记入 `failures`。
/// * 新服务器：以原生启用态建条目（原生禁用则 `apps` 保持 false）。
pub fn import_from_apps(ids: Option<Vec<String>>) -> McpImportResult {
    let mut lib = load_raw();
    let filter: Option<BTreeSet<String>> = ids.map(|list| list.into_iter().collect());
    let mut imported = 0usize;
    let mut failures = Vec::new();
    for app in McpApp::SUPPORTED {
        let entries = match apps::read_app(app) {
            Ok(entries) => entries,
            Err(error) => {
                failures.push(format!("{}：{error}", app.label()));
                continue;
            }
        };
        for (id, (spec, native_enabled)) in entries {
            if let Some(filter) = &filter {
                if !filter.contains(&id) {
                    continue;
                }
            }
            if let Some(existing) = lib.servers.get_mut(&id) {
                if existing.apps.get(app) {
                    continue;
                }
                let same = normalize_spec_for_compare(&existing.server)
                    == normalize_spec_for_compare(&spec);
                if !same {
                    failures.push(format!(
                        "{}：已存在同名服务器「{id}」但连接定义不同（跳过）",
                        app.label()
                    ));
                    continue;
                }
                existing.apps.set(app, native_enabled);
                imported += 1;
                continue;
            }
            if let Err(err) = validate_server_spec(&spec) {
                failures.push(format!("{}：「{id}」{err}", app.label()));
                continue;
            }
            let mut flags = McpApps::default();
            flags.set(app, native_enabled);
            lib.servers.insert(
                id.clone(),
                McpServer {
                    id: id.clone(),
                    name: id,
                    server: spec,
                    apps: flags,
                    description: None,
                    homepage: None,
                    docs: None,
                    tags: Vec::new(),
                },
            );
            imported += 1;
        }
    }
    if imported > 0 {
        if let Err(error) = save_raw(&lib) {
            failures.push(error);
        }
    }
    McpImportResult { imported, failures }
}

fn normalize_spec_for_compare(spec: &Value) -> Value {
    let mut s = spec.clone();
    if let Some(obj) = s.as_object_mut() {
        obj.remove("enabled");
        obj.remove("disabled");
        let kind = spec_transport_type(spec).to_string();
        obj.insert("type".into(), json!(kind));
    }
    s
}

/// 把这些客户端里不在本库管理的条目删掉（Claude / Codex / Gemini / Grok Build / OpenCode 采用
/// 「库为唯一事实来源」的投影语义）。
fn app_removes_disabled(app: McpApp) -> bool {
    matches!(
        app,
        McpApp::Claude | McpApp::Codex | McpApp::Gemini | McpApp::GrokBuild | McpApp::OpenCode
    )
}

/// 按「库 + 启用矩阵」重写客户端原生配置。`app_keys = None` 表示全部支持的客户端。
pub fn resync(app_keys: Option<Vec<String>>) -> Vec<McpSyncOutcome> {
    let lib = load_raw();
    let targets: Vec<McpApp> = match app_keys {
        Some(keys) => keys
            .iter()
            .filter_map(|key| McpApp::parse(key))
            .filter(|app| McpApp::SUPPORTED.contains(app))
            .collect(),
        None => McpApp::SUPPORTED.to_vec(),
    };
    let mut outcomes = Vec::new();
    for app in targets {
        let mut first_error: Option<String> = None;
        for server in lib.servers.values() {
            let enabled = server.apps.get(app);
            if enabled {
                if let Err(err) = apps::write_app(app, &server.id, Some(&server.server)) {
                    first_error.get_or_insert(err);
                }
            } else if app_removes_disabled(app) {
                if let Err(err) = apps::write_app(app, &server.id, None) {
                    first_error.get_or_insert(err);
                }
            }
        }
        outcomes.push(McpSyncOutcome {
            app: app.as_str().into(),
            label: app.label().into(),
            ok: first_error.is_none(),
            error: first_error,
        });
    }
    outcomes
}

// ---------------------------------------------------------------------------
// 连通性检测
// ---------------------------------------------------------------------------

fn initialize_request() -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "buddy-switch", "version": env!("CARGO_PKG_VERSION") }
        }
    })
}

fn result(server_id: &str, status: &str, detail: Option<String>) -> McpConnectivityResult {
    McpConnectivityResult {
        server_id: server_id.to_string(),
        status: status.to_string(),
        detail,
    }
}

/// 逐个（最多 3 并发）检测给定服务器的连通性。
pub async fn check_servers(ids: &[String]) -> Vec<McpConnectivityResult> {
    let lib = load_raw();
    let mut targets: Vec<McpServer> = Vec::new();
    for id in ids {
        if let Some(server) = lib.servers.get(id) {
            targets.push(server.clone());
        } else {
            targets.push(McpServer {
                id: id.clone(),
                name: id.clone(),
                server: Value::Null,
                apps: McpApps::default(),
                description: None,
                homepage: None,
                docs: None,
                tags: Vec::new(),
            });
        }
    }
    let mut results = Vec::new();
    for chunk in targets.chunks(3) {
        let mut handles = Vec::new();
        for server in chunk {
            let server = server.clone();
            handles.push(tokio::spawn(async move { check_one(&server).await }));
        }
        for handle in handles {
            match handle.await {
                Ok(res) => results.push(res),
                Err(err) => results.push(result("", "failed", Some(format!("检测任务失败：{err}")))),
            }
        }
    }
    results
}

async fn check_one(server: &McpServer) -> McpConnectivityResult {
    let id = server.id.as_str();
    if validate_server_spec(&server.server).is_err() {
        return result(id, "failed", Some("连接定义不完整".into()));
    }
    let kind = spec_transport_type(&server.server).to_string();
    if kind == "stdio" {
        check_stdio(id, &server.server).await
    } else {
        check_http(id, &server.server, &kind).await
    }
}

fn find_command(command: &str) -> PathBuf {
    let direct = PathBuf::from(command);
    if direct.components().count() > 1 {
        return direct;
    }
    if let Some(paths) = env::var_os("PATH") {
        let candidates: Vec<String> = if cfg!(windows) {
            vec![
                format!("{command}.exe"),
                format!("{command}.cmd"),
                format!("{command}.bat"),
                command.to_string(),
            ]
        } else {
            vec![command.to_string()]
        };
        for dir in env::split_paths(&paths) {
            for name in &candidates {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return candidate;
                }
            }
        }
    }
    direct
}

async fn check_stdio(server_id: &str, spec: &Value) -> McpConnectivityResult {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::process::Command;

    let command = spec.get("command").and_then(Value::as_str).unwrap_or("");
    if command.trim().is_empty() {
        return result(server_id, "failed", Some("缺少 command".into()));
    }
    let exe = find_command(command);
    let mut cmd = Command::new(&exe);
    if let Some(args) = spec.get("args").and_then(Value::as_array) {
        for arg in args {
            if let Some(s) = arg.as_str() {
                cmd.arg(s);
            }
        }
    }
    if let Some(env_map) = spec.get("env").and_then(Value::as_object) {
        for (k, v) in env_map {
            if let Some(s) = v.as_str() {
                cmd.env(k, s);
            }
        }
    }
    if let Some(cwd) = spec.get("cwd").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        cmd.current_dir(cwd);
    }
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            return result(
                server_id,
                "failed",
                Some(format!("无法启动命令 {}：{err}", exe.display())),
            )
        }
    };
    let mut stdin = match child.stdin.take() {
        Some(stdin) => stdin,
        None => return result(server_id, "failed", Some("无法写入子进程 stdin".into())),
    };
    let payload = format!("{}\n", initialize_request());
    if let Err(err) = stdin.write_all(payload.as_bytes()).await {
        let _ = child.kill().await;
        return result(server_id, "failed", Some(format!("写入 initialize 失败：{err}")));
    }
    let _ = stdin.flush().await;

    let stdout = child.stdout.take();
    let some_stdout = match stdout {
        Some(stdout) => stdout,
        None => return result(server_id, "failed", Some("子进程没有 stdout".into())),
    };
    let read_fut = async move {
        let mut lines = BufReader::new(some_stdout).lines();
        loop {
            match lines.next_line().await {
                Ok(Some(line)) => {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                        if value.get("id").and_then(Value::as_i64) == Some(1) {
                            if let Some(error) = value.get("error") {
                                let message = error
                                    .get("message")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                                    .unwrap_or_else(|| error.to_string());
                                return Err(format!("initialize 返回错误：{message}"));
                            }
                            if value.get("result").is_some() {
                                return Ok(());
                            }
                        }
                    }
                }
                Ok(None) => return Err("MCP 服务器在返回 initialize 响应前退出".to_string()),
                Err(err) => return Err(format!("读取 stdout 失败：{err}")),
            }
        }
    };
    let outcome = tokio::time::timeout(Duration::from_secs(12), read_fut).await;
    let _ = child.kill().await;
    let _ = child.wait().await;
    match outcome {
        Ok(Ok(())) => result(server_id, "connected", None),
        Ok(Err(detail)) => result(server_id, "failed", Some(detail)),
        Err(_) => result(server_id, "failed", Some("连接超时（12 秒）".into())),
    }
}

async fn check_http(server_id: &str, spec: &Value, kind: &str) -> McpConnectivityResult {
    let url = spec.get("url").and_then(Value::as_str).unwrap_or("").to_string();
    if url.trim().is_empty() {
        return result(server_id, "failed", Some("缺少 url".into()));
    }
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
    {
        Ok(c) => c,
        Err(err) => return result(server_id, "failed", Some(format!("创建 HTTP 客户端失败：{err}"))),
    };
    let mut headers = Vec::new();
    if let Some(map) = spec.get("headers").and_then(Value::as_object) {
        for (k, v) in map {
            if let Some(s) = v.as_str() {
                headers.push((k.clone(), s.to_string()));
            }
        }
    }

    let send_post = |client: &reqwest::Client, headers: &[(String, String)]| {
        let url = url.clone();
        let mut request = client
            .post(&url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .json(&initialize_request());
        for (k, v) in headers {
            request = request.header(k.as_str(), v.as_str());
        }
        request.send()
    };

    match send_post(&client, &headers).await {
        Ok(resp) => {
            let status = resp.status();
            if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
                return result(server_id, "authRequired", Some(format!("HTTP {status}")));
            }
            if status.is_success() {
                let text = resp.text().await.unwrap_or_default();
                if text.contains("\"error\"") && !text.contains("\"result\"") {
                    let snippet: String = text.chars().take(200).collect();
                    return result(
                        server_id,
                        "failed",
                        Some(format!("initialize 返回错误：{snippet}")),
                    );
                }
                return result(server_id, "connected", None);
            }
            // SSE 端点通常只接受 GET 建流：POST 404/405/406/415 时退回 GET 探测。
            if status == reqwest::StatusCode::NOT_FOUND
                || status == reqwest::StatusCode::METHOD_NOT_ALLOWED
                || status == reqwest::StatusCode::NOT_ACCEPTABLE
                || status == reqwest::StatusCode::UNSUPPORTED_MEDIA_TYPE
            {
                let mut request = client
                    .get(&url)
                    .header("accept", "text/event-stream")
                    .timeout(Duration::from_secs(8));
                for (k, v) in &headers {
                    request = request.header(k.as_str(), v.as_str());
                }
                match request.send().await {
                    Ok(get_resp) => {
                        let gs = get_resp.status();
                        if gs == reqwest::StatusCode::UNAUTHORIZED || gs == reqwest::StatusCode::FORBIDDEN {
                            return result(server_id, "authRequired", Some(format!("HTTP {gs}")));
                        }
                        if gs.is_success() {
                            return result(server_id, "connected", None);
                        }
                        return result(server_id, "failed", Some(format!("HTTP {gs}")));
                    }
                    Err(err) => return result(server_id, "failed", Some(short_err(&err))),
                }
            }
            let hint = if kind == "sse" { "（SSE 端点无法建立会话）" } else { "" };
            result(server_id, "failed", Some(format!("HTTP {status}{hint}")))
        }
        Err(err) => result(server_id, "failed", Some(short_err(&err))),
    }
}

fn short_err(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        "连接超时（12 秒）".to_string()
    } else if err.is_connect() {
        "无法建立连接".to_string()
    } else {
        err.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_apps_matrix_round_trips() {
        let mut apps = McpApps::default();
        apps.set(McpApp::Claude, true);
        apps.set(McpApp::Codex, true);
        let json = serde_json::to_value(&apps).unwrap();
        assert_eq!(json["claude"], true);
        assert_eq!(json["codex"], true);
        assert_eq!(json["zcode"], false);
        let back: McpApps = serde_json::from_value(json).unwrap();
        assert!(back.get(McpApp::Claude));
        assert!(!back.get(McpApp::Mcode));
    }

    #[test]
    fn parse_app_keys() {
        assert_eq!(McpApp::parse("grokbuild"), Some(McpApp::GrokBuild));
        assert_eq!(McpApp::parse("opencode"), Some(McpApp::OpenCode));
        assert_eq!(McpApp::parse("dsh"), Some(McpApp::Dsh));
        assert_eq!(McpApp::parse("hermes"), Some(McpApp::Hermes));
        assert_eq!(McpApp::parse("workbuddy"), Some(McpApp::WorkBuddy));
        assert_eq!(McpApp::parse("qoder"), Some(McpApp::Qoder));
        assert_eq!(McpApp::parse("nope"), None);
        assert_eq!(McpApp::SUPPORTED.len(), 17);
    }
}
