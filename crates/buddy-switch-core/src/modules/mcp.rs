//! MCP 服务器中心：一份本地库，对账式同步到 Claude Code / Codex / OpenCode。
//!
//! ## 范围
//!
//! - 库文件 `<store_dir>/mcp_servers.json`（`McpLibrary`）；
//! - 托管状态 `<store_dir>/mcp/state.json`（每个 target 记住写入的托管条目）；
//! - 备份 `<store_dir>/mcp/backups/<target>/<timestamp>/`；
//! - 目标客户端：
//!   - `claude-code` → `~/.claude.json` 顶层 `mcpServers[id]`；
//!   - `codex` → `~/.codex/config.toml` 内 `# >>> buddy-switch mcp >>>` 托管块；
//!   - `opencode` → `~/.config/opencode/opencode.jsonc` 顶层 `mcp[id]`（JSONC）。
//!
//! ## 红线
//!
//! - **只动托管条目**：外部键值原样保留；Codex 仅改写标记块；
//! - 解析失败 **0 写入**；
//! - 写入前先备份原文件，回读校验失败时回滚原字节；
//! - 不读取 / 记录 env / headers 之外的内容到日志；配置只落本机。

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::net::ToSocketAddrs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::config::{atomic_write, home_dir, store_dir, utc_iso};

pub const CODEX_MARKER_START: &str = "# >>> buddy-switch mcp >>>";
pub const CODEX_MARKER_END: &str = "# <<< buddy-switch mcp <<<";
pub const STATUS_WIRED: &str = "wired";
pub const STATUS_DRIFTED: &str = "drifted";
pub const STATUS_NOT_WIRED: &str = "not-wired";
pub const STATUS_PARSE_FAILED: &str = "parse-failed";

fn default_version() -> u32 {
    1
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum McpTransport {
    Stdio,
    Http,
    Sse,
}

impl McpTransport {
    pub fn as_str(self) -> &'static str {
        match self {
            McpTransport::Stdio => "stdio",
            McpTransport::Http => "http",
            McpTransport::Sse => "sse",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub transport: McpTransport,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpLibrary {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub servers: Vec<McpServer>,
}

impl Default for McpLibrary {
    fn default() -> Self {
        Self {
            version: 1,
            servers: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum McpTarget {
    ClaudeCode,
    Codex,
    OpenCode,
}

impl McpTarget {
    pub fn all() -> [McpTarget; 3] {
        [McpTarget::ClaudeCode, McpTarget::Codex, McpTarget::OpenCode]
    }

    pub fn as_str(self) -> &'static str {
        match self {
            McpTarget::ClaudeCode => "claude-code",
            McpTarget::Codex => "codex",
            McpTarget::OpenCode => "opencode",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            McpTarget::ClaudeCode => "Claude Code",
            McpTarget::Codex => "Codex",
            McpTarget::OpenCode => "OpenCode",
        }
    }

    pub fn parse(input: &str) -> Result<Self, String> {
        match input.trim() {
            "claude-code" | "claude" => Ok(McpTarget::ClaudeCode),
            "codex" => Ok(McpTarget::Codex),
            "opencode" => Ok(McpTarget::OpenCode),
            other => Err(format!("不支持的 MCP 目标客户端：{other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpPlanChange {
    pub server_id: String,
    /// `add` / `update` / `unchanged` / `remove`
    pub action: String,
    #[serde(default)]
    pub external_conflict: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSyncPlan {
    pub target: String,
    pub path: String,
    #[serde(default)]
    pub changes: Vec<McpPlanChange>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parse_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTargetStatus {
    pub target: String,
    pub label: String,
    pub path: String,
    pub exists: bool,
    /// `wired` / `drifted` / `not-wired` / `parse-failed`
    pub status: String,
    #[serde(default)]
    pub managed_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServersView {
    #[serde(default)]
    pub servers: Vec<McpServer>,
    #[serde(default)]
    pub targets: Vec<McpTargetStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpApplyResult {
    pub ok: bool,
    pub target: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
    #[serde(default)]
    pub applied: Vec<String>,
    #[serde(default)]
    pub removed: Vec<String>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpRestoreResult {
    pub ok: bool,
    pub target: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
    #[serde(default)]
    pub removed: Vec<String>,
    pub status: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct McpTargetState {
    applied_at: String,
    managed: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    codex_block: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct McpSyncState {
    version: u32,
    targets: BTreeMap<String, McpTargetState>,
}

impl Default for McpSyncState {
    fn default() -> Self {
        Self {
            version: 1,
            targets: BTreeMap::new(),
        }
    }
}

pub fn mcp_servers_file() -> PathBuf {
    store_dir().join("mcp_servers.json")
}

pub fn mcp_state_file() -> PathBuf {
    store_dir().join("mcp").join("state.json")
}

pub fn mcp_backups_dir() -> PathBuf {
    store_dir().join("mcp").join("backups")
}

pub fn target_path(target: McpTarget) -> PathBuf {
    let home = home_dir();
    match target {
        McpTarget::ClaudeCode => home.join(".claude.json"),
        McpTarget::Codex => home.join(".codex").join("config.toml"),
        McpTarget::OpenCode => home.join(".config").join("opencode").join("opencode.jsonc"),
    }
}

/* ───────────────────────── 库读写与校验 ───────────────────────── */

fn load_library_at(path: &Path) -> McpLibrary {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<McpLibrary>(&text).ok())
        .map(|mut library| {
            library.version = 1;
            library
        })
        .unwrap_or_default()
}

fn save_library_at(path: &Path, library: &McpLibrary) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建 MCP 目录失败：{error}"))?;
    }
    let text = serde_json::to_string_pretty(library)
        .map_err(|error| format!("序列化 MCP 库失败：{error}"))?;
    atomic_write(path, &text).map_err(|error| format!("写入 MCP 库失败：{error}"))
}

pub fn load_mcp_library() -> McpLibrary {
    load_library_at(&mcp_servers_file())
}

fn is_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        && !trimmed.contains(char::is_whitespace)
}

fn valid_server_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return false;
    }
    if id.len() > 48 {
        return false;
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_')
}

fn slugify(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() {
            slug.push(lower);
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "server".to_string()
    } else {
        slug
    }
}

fn unique_slug(base: &str, existing: &BTreeSet<String>) -> String {
    if !existing.contains(base) {
        return base.to_string();
    }
    for index in 2..1000 {
        let candidate = format!("{base}-{index}");
        if !existing.contains(&candidate) && valid_server_id(&candidate) {
            return candidate;
        }
    }
    format!("{base}-{}", uuid::Uuid::new_v4().simple())
}

fn normalize_server(
    mut server: McpServer,
    existing: Option<&McpServer>,
    existing_ids: &BTreeSet<String>,
) -> Result<McpServer, String> {
    server.name = server.name.trim().to_string();
    server.description = server.description.trim().to_string();
    server.command = server.command.trim().to_string();
    server.url = server.url.trim().to_string();
    server.id = server.id.trim().to_string();
    if server.name.is_empty() {
        return Err("MCP 服务器名称不能为空".to_string());
    }
    if server.id.is_empty() {
        let base = slugify(&server.name);
        let ids: BTreeSet<String> = existing_ids
            .iter()
            .filter(|id| existing.map(|item| item.id != **id).unwrap_or(true))
            .cloned()
            .collect();
        server.id = unique_slug(&base, &ids);
    } else if !valid_server_id(&server.id) {
        return Err(
            "MCP 服务器 id 需以小写字母或数字开头，仅含小写字母、数字、-、_，且不超过 48 字符"
                .to_string(),
        );
    }
    let mut env = BTreeMap::new();
    for (key, value) in &server.env {
        let key = key.trim();
        if key.is_empty() {
            return Err("环境变量名不能为空".to_string());
        }
        env.insert(key.to_string(), value.clone());
    }
    server.env = env;
    let mut headers = BTreeMap::new();
    for (key, value) in &server.headers {
        let key = key.trim();
        if key.is_empty() {
            return Err("HTTP Header 名不能为空".to_string());
        }
        headers.insert(key.to_string(), value.trim().to_string());
    }
    server.headers = headers;
    match server.transport {
        McpTransport::Stdio => {
            if server.command.is_empty() {
                return Err("stdio 类型的 MCP 服务器需要填写启动命令".to_string());
            }
        }
        McpTransport::Http | McpTransport::Sse => {
            if !is_http_url(&server.url) {
                return Err("HTTP / SSE 类型的 MCP 服务器地址需以 http:// 或 https:// 开头".to_string());
            }
        }
    }
    let now = utc_iso();
    server.created_at = existing
        .and_then(|item| item.created_at.clone())
        .or(server.created_at)
        .or_else(|| Some(now.clone()));
    server.updated_at = Some(now);
    Ok(server)
}

/// 保存（新建或更新）一个 MCP 服务器到本地库。
pub fn save_mcp_server(server: McpServer) -> Result<(McpServer, McpServersView), String> {
    let path = mcp_servers_file();
    let mut library = load_library_at(&path);
    let existing_ids: BTreeSet<String> = library.servers.iter().map(|item| item.id.clone()).collect();
    let explicit_id = server.id.trim().to_string();
    let existing_index = if explicit_id.is_empty() {
        None
    } else {
        library.servers.iter().position(|item| item.id == explicit_id)
    };
    if !explicit_id.is_empty() && existing_index.is_none() && library.servers.iter().any(|item| item.id == explicit_id) {
        return Err(format!("已存在 id 为 {} 的 MCP 服务器", explicit_id));
    }
    let existing = existing_index.map(|index| library.servers[index].clone());
    let normalized = normalize_server(server, existing.as_ref(), &existing_ids)?;
    if let Some(index) = existing_index {
        library.servers[index] = normalized.clone();
    } else {
        if library.servers.iter().any(|item| item.id == normalized.id) {
            return Err(format!("已存在 id 为 {} 的 MCP 服务器", normalized.id));
        }
        library.servers.push(normalized.clone());
    }
    library.version = 1;
    save_library_at(&path, &library)?;
    Ok((normalized, load_view_at(&path, &mcp_state_file())))
}

/// 从本地库删除一个 MCP 服务器（不自动改动已同步的目标客户端配置）。
pub fn delete_mcp_server(id: &str) -> Result<McpServersView, String> {
    let path = mcp_servers_file();
    let mut library = load_library_at(&path);
    let before = library.servers.len();
    library.servers.retain(|item| item.id != id);
    if library.servers.len() == before {
        return Err(format!("未找到 MCP 服务器：{id}"));
    }
    save_library_at(&path, &library)?;
    Ok(load_view_at(&path, &mcp_state_file()))
}

/* ───────────────────────── 目标配置格式 ───────────────────────── */

fn canonical_claude_entry(server: &McpServer) -> Value {
    match server.transport {
        McpTransport::Stdio => json!({
            "type": "stdio",
            "command": &server.command,
            "args": &server.args,
            "env": &server.env,
        }),
        McpTransport::Http => json!({
            "type": "http",
            "url": &server.url,
            "headers": &server.headers,
        }),
        McpTransport::Sse => json!({
            "type": "sse",
            "url": &server.url,
            "headers": &server.headers,
        }),
    }
}

fn canonical_opencode_entry(server: &McpServer) -> Value {
    match server.transport {
        McpTransport::Stdio => {
            let mut command = Vec::with_capacity(1 + server.args.len());
            command.push(server.command.clone());
            command.extend(server.args.iter().cloned());
            json!({
                "type": "local",
                "command": command,
                "environment": &server.env,
                "enabled": true,
            })
        }
        McpTransport::Http | McpTransport::Sse => json!({
            "type": "remote",
            "url": &server.url,
            "headers": &server.headers,
            "enabled": true,
        }),
    }
}

fn canonical_codex_entry(server: &McpServer) -> Value {
    match server.transport {
        McpTransport::Stdio => json!({
            "command": &server.command,
            "args": &server.args,
            "env": &server.env,
        }),
        McpTransport::Http | McpTransport::Sse => json!({
            "url": &server.url,
            "httpHeaders": &server.headers,
        }),
    }
}

fn canonical_entry(target: McpTarget, server: &McpServer) -> Value {
    match target {
        McpTarget::ClaudeCode => canonical_claude_entry(server),
        McpTarget::Codex => canonical_codex_entry(server),
        McpTarget::OpenCode => canonical_opencode_entry(server),
    }
}

fn toml_escape(input: &str) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn toml_string(input: &str) -> String {
    format!("\"{}\"", toml_escape(input))
}

fn toml_inline_table(map: &BTreeMap<String, String>) -> String {
    if map.is_empty() {
        "{}".to_string()
    } else {
        let entries: Vec<String> = map
            .iter()
            .map(|(key, value)| format!("{} = {}", toml_string(key), toml_string(value)))
            .collect();
        format!("{{ {} }}", entries.join(", "))
    }
}

fn toml_array(items: &[String]) -> String {
    let values: Vec<String> = items.iter().map(|item| toml_string(item)).collect();
    format!("[{}]", values.join(", "))
}

fn render_codex_inner(servers: &BTreeMap<String, McpServer>) -> String {
    let mut blocks = Vec::new();
    for (id, server) in servers {
        let mut lines = vec![format!("[mcp_servers.{id}]")];
        match server.transport {
            McpTransport::Stdio => {
                lines.push(format!("command = {}", toml_string(&server.command)));
                lines.push(format!("args = {}", toml_array(&server.args)));
                lines.push(format!("env = {}", toml_inline_table(&server.env)));
            }
            McpTransport::Http | McpTransport::Sse => {
                lines.push(format!("url = {}", toml_string(&server.url)));
                lines.push(format!(
                    "http_headers = {}",
                    toml_inline_table(&server.headers)
                ));
            }
        }
        blocks.push(lines.join("\n"));
    }
    blocks.join("\n\n")
}

fn wrap_codex_block(inner: &str) -> String {
    if inner.trim().is_empty() {
        return format!("{CODEX_MARKER_START}\n{CODEX_MARKER_END}");
    }
    format!("{CODEX_MARKER_START}\n{}\n{CODEX_MARKER_END}", inner.trim_end())
}

/// 提取 Codex 托管块内部文本（不含标记行）；未找到返回 `None`。
/// 标记不配对 / 重复视为解析失败。
fn extract_codex_block(raw: &str) -> Result<Option<String>, String> {
    let lines: Vec<&str> = raw.lines().collect();
    let mut start: Option<usize> = None;
    let mut end: Option<usize> = None;
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed == CODEX_MARKER_START {
            if start.is_some() {
                return Err("Codex 配置中存在多个托管块起始标记".to_string());
            }
            if end.is_some() {
                return Err("Codex 托管块标记顺序异常".to_string());
            }
            start = Some(index);
        } else if trimmed == CODEX_MARKER_END {
            if start.is_none() || end.is_some() {
                return Err("Codex 托管块结束标记不配对".to_string());
            }
            end = Some(index);
        }
    }
    match (start, end) {
        (None, None) => Ok(None),
        (Some(_), None) | (None, Some(_)) => Err("Codex 托管块标记不配对".to_string()),
        (Some(start), Some(end)) => {
            if end <= start {
                return Err("Codex 托管块标记顺序异常".to_string());
            }
            let inner = lines[start + 1..end].join("\n");
            Ok(Some(inner.trim_end_matches('\n').to_string()))
        }
    }
}

fn replace_codex_block(raw: &str, block: Option<&str>) -> Result<String, String> {
    let lines: Vec<&str> = raw.lines().collect();
    let mut start: Option<usize> = None;
    let mut end: Option<usize> = None;
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed == CODEX_MARKER_START {
            if start.is_some() {
                return Err("Codex 配置中存在多个托管块起始标记".to_string());
            }
            if end.is_some() {
                return Err("Codex 托管块标记顺序异常".to_string());
            }
            start = Some(index);
        } else if trimmed == CODEX_MARKER_END {
            if start.is_none() || end.is_some() {
                return Err("Codex 托管块结束标记不配对".to_string());
            }
            end = Some(index);
        }
    }
    let remaining: Vec<&str> = match (start, end) {
        (None, None) => lines.clone(),
        (Some(start), Some(end)) if end > start => {
            let mut kept = Vec::new();
            kept.extend_from_slice(&lines[..start]);
            kept.extend_from_slice(&lines[end + 1..]);
            kept
        }
        _ => return Err("Codex 托管块标记不配对".to_string()),
    };
    let base = remaining.join("\n");
    let base = base.trim_end_matches(['\n', ' ', '\t']);
    let output = match block {
        Some(block) if !block.trim().is_empty() => {
            if base.is_empty() {
                format!("{block}\n")
            } else {
                format!("{base}\n\n{block}\n")
            }
        }
        _ => {
            if base.is_empty() {
                String::new()
            } else {
                format!("{base}\n")
            }
        }
    };
    Ok(output)
}

fn codex_external_server_ids(raw: &str) -> Result<HashSet<String>, String> {
    let lines: Vec<&str> = raw.lines().collect();
    let mut in_block = false;
    let mut ids = HashSet::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed == CODEX_MARKER_START {
            in_block = true;
            continue;
        }
        if trimmed == CODEX_MARKER_END {
            in_block = false;
            continue;
        }
        if in_block {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("[mcp_servers.") {
            if let Some(header) = rest.strip_suffix(']') {
                let first = header.split('.').next().unwrap_or("").trim().trim_matches('"');
                if !first.is_empty() {
                    ids.insert(first.to_string());
                }
            }
        }
    }
    Ok(ids)
}

/* ───────────────────────── JSONC 解析 ───────────────────────── */

fn strip_jsonc(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut without_comments = String::new();
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < chars.len() {
        let ch = chars[index];
        if in_string {
            without_comments.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            without_comments.push(ch);
            index += 1;
            continue;
        }
        if ch == '/' && index + 1 < chars.len() && chars[index + 1] == '/' {
            index += 2;
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
            continue;
        }
        if ch == '/' && index + 1 < chars.len() && chars[index + 1] == '*' {
            index += 2;
            while index + 1 < chars.len() && !(chars[index] == '*' && chars[index + 1] == '/') {
                index += 1;
            }
            if index + 1 < chars.len() {
                index += 2;
            } else {
                index = chars.len();
            }
            continue;
        }
        without_comments.push(ch);
        index += 1;
    }

    let chars: Vec<char> = without_comments.chars().collect();
    let mut cleaned = String::new();
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < chars.len() {
        let ch = chars[index];
        if in_string {
            cleaned.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            cleaned.push(ch);
            index += 1;
            continue;
        }
        if ch == ',' {
            let mut look = index + 1;
            while look < chars.len() && chars[look].is_whitespace() {
                look += 1;
            }
            if look < chars.len() && (chars[look] == '}' || chars[look] == ']') {
                index += 1;
                continue;
            }
        }
        cleaned.push(ch);
        index += 1;
    }
    cleaned
}

fn read_json_object(path: &Path) -> Result<(Value, bool), String> {
    if !path.exists() {
        return Ok((json!({}), false));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
    if text.trim().is_empty() {
        return Ok((json!({}), true));
    }
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| format!("解析 {} 失败：{error}", path.display()))?;
    if !value.is_object() {
        return Err(format!("{} 顶层不是 JSON 对象", path.display()));
    }
    Ok((value, true))
}

fn read_opencode_root(path: &Path) -> Result<(Value, bool), String> {
    if !path.exists() {
        return Ok((json!({}), false));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
    if text.trim().is_empty() {
        return Ok((json!({}), true));
    }
    let value: Value = serde_json::from_str(&strip_jsonc(&text))
        .map_err(|error| format!("解析 {} 失败：{error}", path.display()))?;
    if !value.is_object() {
        return Err(format!("{} 顶层不是 JSON 对象", path.display()));
    }
    Ok((value, true))
}

fn root_entries(root: &Value, key: &str) -> Result<BTreeMap<String, Value>, String> {
    match root.get(key) {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(Value::Object(map)) => Ok(map
            .iter()
            .map(|(id, value)| (id.clone(), value.clone()))
            .collect()),
        Some(_) => Err(format!("{key} 不是 JSON 对象")),
    }
}

/* ───────────────────────── 状态与备份 ───────────────────────── */

fn load_state_at(path: &Path) -> McpSyncState {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<McpSyncState>(&text).ok())
        .map(|mut state| {
            state.version = 1;
            state
        })
        .unwrap_or_default()
}

fn save_state_at(path: &Path, state: &McpSyncState) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建 MCP 状态目录失败：{error}"))?;
    }
    let text = serde_json::to_string_pretty(state)
        .map_err(|error| format!("序列化 MCP 状态失败：{error}"))?;
    atomic_write(path, &text).map_err(|error| format!("写入 MCP 状态失败：{error}"))
}

fn backup_original(
    backups_root: &Path,
    target: McpTarget,
    target_path: &Path,
) -> Result<Option<PathBuf>, String> {
    let Ok(bytes) = std::fs::read(target_path) else {
        return Ok(None);
    };
    let stamp = utc_iso()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect::<String>();
    let mut dir = backups_root.join(target.as_str()).join(stamp);
    if dir.exists() {
        dir = dir.join(uuid::Uuid::new_v4().simple().to_string()[..8].to_string());
    }
    std::fs::create_dir_all(&dir).map_err(|error| format!("创建 MCP 备份目录失败：{error}"))?;
    let filename = target_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config");
    let backup_path = dir.join(filename);
    std::fs::write(&backup_path, bytes)
        .map_err(|error| format!("写入 MCP 备份失败：{error}"))?;
    Ok(Some(backup_path))
}

fn rollback_file(path: &Path, original: Option<&[u8]>) {
    match original {
        Some(bytes) => {
            let _ = std::fs::write(path, bytes);
        }
        None => {
            let _ = std::fs::remove_file(path);
        }
    }
}

/* ───────────────────────── 校验 ───────────────────────── */

fn verify_at(
    target: McpTarget,
    path: &Path,
    state: &McpSyncState,
) -> McpTargetStatus {
    let target_key = target.as_str();
    let state_target = state.targets.get(target_key);
    let exists = path.exists();
    let mut status = McpTargetStatus {
        target: target_key.to_string(),
        label: target.label().to_string(),
        path: path.display().to_string(),
        exists,
        status: STATUS_NOT_WIRED.to_string(),
        managed_ids: state_target
            .map(|item| item.managed.keys().cloned().collect())
            .unwrap_or_default(),
        applied_at: state_target
            .filter(|item| !item.applied_at.is_empty())
            .map(|item| item.applied_at.clone()),
        error: None,
    };
    match target {
        McpTarget::ClaudeCode | McpTarget::OpenCode => {
            let parsed = if target == McpTarget::ClaudeCode {
                read_json_object(path)
            } else {
                read_opencode_root(path)
            };
            let (root, _) = match parsed {
                Ok(value) => value,
                Err(error) => {
                    status.status = STATUS_PARSE_FAILED.to_string();
                    status.error = Some(error);
                    return status;
                }
            };
            let key = if target == McpTarget::ClaudeCode {
                "mcpServers"
            } else {
                "mcp"
            };
            let map = match root_entries(&root, key) {
                Ok(map) => map,
                Err(error) => {
                    status.status = STATUS_PARSE_FAILED.to_string();
                    status.error = Some(error);
                    return status;
                }
            };
            let Some(state_target) = state_target else {
                return status;
            };
            if state_target.managed.is_empty() {
                return status;
            }
            if !exists {
                status.status = STATUS_DRIFTED.to_string();
                return status;
            }
            let all_match = state_target
                .managed
                .iter()
                .all(|(id, expected)| map.get(id) == Some(expected));
            status.status = if all_match {
                STATUS_WIRED.to_string()
            } else {
                STATUS_DRIFTED.to_string()
            };
            status
        }
        McpTarget::Codex => {
            let text = if exists {
                match std::fs::read_to_string(path) {
                    Ok(text) => text,
                    Err(error) => {
                        status.status = STATUS_PARSE_FAILED.to_string();
                        status.error = Some(error.to_string());
                        return status;
                    }
                }
            } else {
                String::new()
            };
            let block = match extract_codex_block(&text) {
                Ok(block) => block,
                Err(error) => {
                    status.status = STATUS_PARSE_FAILED.to_string();
                    status.error = Some(error);
                    return status;
                }
            };
            let Some(state_target) = state_target else {
                return status;
            };
            if state_target.managed.is_empty() && state_target.codex_block.is_none() {
                return status;
            }
            if !exists {
                status.status = STATUS_DRIFTED.to_string();
                return status;
            }
            let expected = state_target.codex_block.clone().unwrap_or_default();
            let matches = block
                .map(|inner| inner.trim_end().to_string())
                .unwrap_or_default()
                == expected.trim_end();
            status.status = if matches {
                STATUS_WIRED.to_string()
            } else {
                STATUS_DRIFTED.to_string()
            };
            status
        }
    }
}

/* ───────────────────────── 预检 / 应用 / 还原 ───────────────────────── */

fn resolve_selected<'a>(
    library: &'a McpLibrary,
    server_ids: &[String],
) -> Result<BTreeMap<String, &'a McpServer>, String> {
    let by_id: BTreeMap<&str, &McpServer> = library
        .servers
        .iter()
        .map(|server| (server.id.as_str(), server))
        .collect();
    let mut selected = BTreeMap::new();
    for id in server_ids {
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        let Some(server) = by_id.get(id) else {
            return Err(format!("未找到 MCP 服务器：{id}"));
        };
        selected.insert(id.to_string(), *server);
    }
    Ok(selected)
}

fn compute_plan_at<'a>(
    target: McpTarget,
    path: &Path,
    library: &'a McpLibrary,
    state: &McpSyncState,
    server_ids: &[String],
) -> Result<(McpSyncPlan, BTreeMap<String, &'a McpServer>), String> {
    let selected = resolve_selected(library, server_ids)?;
    let target_key = target.as_str();
    let state_target = state.targets.get(target_key);
    let old_managed = state_target
        .map(|item| item.managed.clone())
        .unwrap_or_default();
    let mut plan = McpSyncPlan {
        target: target_key.to_string(),
        path: path.display().to_string(),
        changes: Vec::new(),
        warnings: Vec::new(),
        parse_error: None,
    };
    let existing_current: BTreeMap<String, Value>;
    let mut external_ids: HashSet<String> = HashSet::new();
    match target {
        McpTarget::ClaudeCode | McpTarget::OpenCode => {
            let parsed = if target == McpTarget::ClaudeCode {
                read_json_object(path)
            } else {
                read_opencode_root(path)
            };
            match parsed {
                Ok((root, _)) => {
                    let key = if target == McpTarget::ClaudeCode {
                        "mcpServers"
                    } else {
                        "mcp"
                    };
                    match root_entries(&root, key) {
                        Ok(map) => existing_current = map,
                        Err(error) => {
                            plan.parse_error = Some(error.clone());
                            plan.warnings.push(error);
                            return Ok((plan, selected));
                        }
                    }
                }
                Err(error) => {
                    plan.parse_error = Some(error.clone());
                    plan.warnings.push(error);
                    return Ok((plan, selected));
                }
            }
            for id in existing_current.keys() {
                if !old_managed.contains_key(id) {
                    external_ids.insert(id.clone());
                }
            }
        }
        McpTarget::Codex => {
            let text = if path.exists() {
                match std::fs::read_to_string(path) {
                    Ok(text) => text,
                    Err(error) => {
                        let message = format!("读取 {} 失败：{error}", path.display());
                        plan.parse_error = Some(message.clone());
                        plan.warnings.push(message);
                        return Ok((plan, selected));
                    }
                }
            } else {
                String::new()
            };
            match extract_codex_block(&text) {
                Ok(block) => {
                    if let Some(state_target) = state_target {
                        if !state_target.managed.is_empty()
                            || state_target.codex_block.is_some()
                        {
                            let expected = state_target.codex_block.clone().unwrap_or_default();
                            let actual = block.unwrap_or_default();
                            if actual.trim_end() != expected.trim_end() {
                                plan.warnings
                                    .push("检测到 Codex 托管块被外部修改，应用时会按本地库重写".to_string());
                            }
                        }
                    }
                }
                Err(error) => {
                    plan.parse_error = Some(error.clone());
                    plan.warnings.push(error);
                    return Ok((plan, selected));
                }
            }
            external_ids = match codex_external_server_ids(&text) {
                Ok(ids) => ids,
                Err(error) => {
                    plan.parse_error = Some(error.clone());
                    plan.warnings.push(error);
                    return Ok((plan, selected));
                }
            };
            existing_current = old_managed.clone();
        }
    }

    let mut all_ids: BTreeSet<String> = BTreeSet::new();
    all_ids.extend(selected.keys().cloned());
    all_ids.extend(old_managed.keys().cloned());
    for id in all_ids {
        match selected.get(&id) {
            Some(server) => {
                let desired = canonical_entry(target, server);
                let current = existing_current.get(&id);
                let old_was_managed = old_managed.contains_key(&id);
                let external_conflict = if target == McpTarget::Codex {
                    external_ids.contains(&id)
                } else {
                    current.is_some() && !old_was_managed
                };
                let action = if current == Some(&desired) {
                    "unchanged"
                } else if current.is_some() {
                    "update"
                } else {
                    "add"
                };
                if external_conflict {
                    plan.warnings.push(format!(
                        "服务器 {id} 与外部配置同名，应用后将由 Buddy Switch 托管"
                    ));
                }
                plan.changes.push(McpPlanChange {
                    server_id: id,
                    action: action.to_string(),
                    external_conflict,
                });
            }
            None => {
                plan.changes.push(McpPlanChange {
                    server_id: id,
                    action: "remove".to_string(),
                    external_conflict: false,
                });
            }
        }
    }
    Ok((plan, selected))
}

/// 预检：只读，不写任何文件。
pub fn plan_mcp_sync(target: &str, server_ids: &[String]) -> Result<McpSyncPlan, String> {
    let target = McpTarget::parse(target)?;
    let library = load_library_at(&mcp_servers_file());
    let state = load_state_at(&mcp_state_file());
    let path = target_path(target);
    let (plan, _) = compute_plan_at(target, &path, &library, &state, server_ids)?;
    Ok(plan)
}

/// 对账式同步到目标客户端：写入选定服务器，移除不再选中的旧托管条目，保留外部键值。
pub fn apply_mcp_sync(target: &str, server_ids: &[String]) -> Result<McpApplyResult, String> {
    let target = McpTarget::parse(target)?;
    let library = load_library_at(&mcp_servers_file());
    let state_path = mcp_state_file();
    let backups_root = mcp_backups_dir();
    let path = target_path(target);
    apply_sync_at(
        target,
        &path,
        &library,
        &state_path,
        &backups_root,
        server_ids,
    )
}

fn apply_sync_at(
    target: McpTarget,
    path: &Path,
    library: &McpLibrary,
    state_path: &Path,
    backups_root: &Path,
    server_ids: &[String],
) -> Result<McpApplyResult, String> {
    let mut state = load_state_at(state_path);
    let (plan, selected) = compute_plan_at(target, path, library, &state, server_ids)?;
    if let Some(error) = plan.parse_error {
        return Err(error);
    }
    let old_managed = state
        .targets
        .get(target.as_str())
        .map(|item| item.managed.clone())
        .unwrap_or_default();
    let original_bytes = std::fs::read(path).ok();

    let applied: Vec<String> = selected.keys().cloned().collect();
    let removed: Vec<String> = plan
        .changes
        .iter()
        .filter(|change| change.action == "remove")
        .map(|change| change.server_id.clone())
        .collect();
    let (new_state, backup) = match target {
        McpTarget::ClaudeCode | McpTarget::OpenCode => {
            let mut root = if target == McpTarget::ClaudeCode {
                read_json_object(path)?.0
            } else {
                read_opencode_root(path)?.0
            };
            let key = if target == McpTarget::ClaudeCode {
                "mcpServers"
            } else {
                "mcp"
            };
            let root_obj = root
                .as_object_mut()
                .ok_or_else(|| format!("{} 顶层不是 JSON 对象", path.display()))?;
            let map_value = root_obj
                .entry(key.to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            let map = map_value
                .as_object_mut()
                .ok_or_else(|| format!("{key} 不是 JSON 对象"))?;
            for id in old_managed.keys() {
                map.remove(id);
            }
            let mut managed = BTreeMap::new();
            for (id, server) in &selected {
                let entry = canonical_entry(target, server);
                map.insert(id.clone(), entry.clone());
                managed.insert(id.clone(), entry);
            }
            let content = serde_json::to_string_pretty(&root)
                .map_err(|error| format!("序列化配置失败：{error}"))?
                + "\n";
            let backup = write_with_backup_and_verify(
                path,
                &content,
                original_bytes.as_deref(),
                backups_root,
                target,
                |written_path| {
                    let verify_root = if target == McpTarget::ClaudeCode {
                        read_json_object(written_path)?.0
                    } else {
                        read_opencode_root(written_path)?.0
                    };
                    let verify_map = root_entries(&verify_root, key)?;
                    for (id, expected) in &managed {
                        if verify_map.get(id) != Some(expected) {
                            return Err(format!("回读校验失败：{id} 未按预期写入"));
                        }
                    }
                    for id in old_managed.keys() {
                        if !managed.contains_key(id) && verify_map.contains_key(id) {
                            return Err(format!("回读校验失败：旧托管条目 {id} 未移除"));
                        }
                    }
                    Ok(())
                },
            )?;
            (
                McpTargetState {
                    applied_at: utc_iso(),
                    managed,
                    codex_block: None,
                },
                backup,
            )
        }
        McpTarget::Codex => {
            let raw = if path.exists() {
                std::fs::read_to_string(path)
                    .map_err(|error| format!("读取 {} 失败：{error}", path.display()))?
            } else {
                String::new()
            };
            let servers_by_id: BTreeMap<String, McpServer> = selected
                .iter()
                .map(|(id, server)| (id.clone(), (*server).clone()))
                .collect();
            let inner = if selected.is_empty() {
                String::new()
            } else {
                render_codex_inner(&servers_by_id)
            };
            let block = if selected.is_empty() {
                None
            } else {
                Some(wrap_codex_block(&inner))
            };
            let content = replace_codex_block(&raw, block.as_deref())?;
            let mut managed = BTreeMap::new();
            for (id, server) in &selected {
                managed.insert(id.clone(), canonical_entry(target, server));
            }
            let backup = write_with_backup_and_verify(
                path,
                &content,
                original_bytes.as_deref(),
                backups_root,
                target,
                |written_path| {
                    let written = std::fs::read_to_string(written_path)
                        .map_err(|error| format!("回读 {} 失败：{error}", written_path.display()))?;
                    let written_block = extract_codex_block(&written)?
                        .map(|text| text.trim_end().to_string())
                        .unwrap_or_default();
                    let expected = if selected.is_empty() {
                        String::new()
                    } else {
                        inner.trim_end().to_string()
                    };
                    if written_block != expected {
                        return Err("回读校验失败：Codex 托管块与预期不一致".to_string());
                    }
                    Ok(())
                },
            )?;
            (
                McpTargetState {
                    applied_at: utc_iso(),
                    managed,
                    codex_block: if selected.is_empty() {
                        None
                    } else {
                        Some(inner.trim_end().to_string())
                    },
                },
                backup,
            )
        }
    };
    let previous = state
        .targets
        .insert(target.as_str().to_string(), new_state);
    if let Err(error) = save_state_at(state_path, &state) {
        match previous {
            Some(old) => {
                state.targets.insert(target.as_str().to_string(), old);
            }
            None => {
                state.targets.remove(target.as_str());
            }
        }
        rollback_file(path, original_bytes.as_deref());
        return Err(format!("保存 MCP 同步状态失败：{error}"));
    }
    Ok(McpApplyResult {
        ok: true,
        target: target.as_str().to_string(),
        path: path.display().to_string(),
        backup,
        applied,
        removed,
        status: STATUS_WIRED.to_string(),
    })
}

fn write_with_backup_and_verify<F>(
    path: &Path,
    content: &str,
    original_bytes: Option<&[u8]>,
    backups_root: &Path,
    target: McpTarget,
    verify: F,
) -> Result<Option<String>, String>
where
    F: FnOnce(&Path) -> Result<(), String>,
{
    let backup = backup_original(backups_root, target, path)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建 {} 失败：{error}", parent.display()))?;
    }
    if let Err(error) = atomic_write(path, content) {
        rollback_file(path, original_bytes);
        return Err(format!("写入 {} 失败：{error}", path.display()));
    }
    if let Err(error) = verify(path) {
        rollback_file(path, original_bytes);
        return Err(error);
    }
    Ok(backup.map(|item| item.display().to_string()))
}

/// 还原：只移除本工具托管的条目 / 托管块，保留外部配置。
pub fn restore_mcp_sync(target: &str) -> Result<McpRestoreResult, String> {
    let target = McpTarget::parse(target)?;
    let state_path = mcp_state_file();
    let backups_root = mcp_backups_dir();
    let path = target_path(target);
    restore_at(target, &path, &state_path, &backups_root)
}

fn restore_at(
    target: McpTarget,
    path: &Path,
    state_path: &Path,
    backups_root: &Path,
) -> Result<McpRestoreResult, String> {
    let mut state = load_state_at(state_path);
    let state_target = state.targets.get(target.as_str()).cloned();
    let managed_ids: Vec<String> = state_target
        .as_ref()
        .map(|item| item.managed.keys().cloned().collect())
        .unwrap_or_default();
    if state_target.is_none() && !path.exists() {
        return Ok(McpRestoreResult {
            ok: true,
            target: target.as_str().to_string(),
            path: path.display().to_string(),
            backup: None,
            removed: Vec::new(),
            status: STATUS_NOT_WIRED.to_string(),
        });
    }
    let original_bytes = std::fs::read(path).ok();
    if !path.exists() {
        if state_target.is_some() {
            state.targets.remove(target.as_str());
            save_state_at(state_path, &state)
                .map_err(|error| format!("更新 MCP 状态失败：{error}"))?;
        }
        return Ok(McpRestoreResult {
            ok: true,
            target: target.as_str().to_string(),
            path: path.display().to_string(),
            backup: None,
            removed: if state_target.is_some() { managed_ids } else { Vec::new() },
            status: STATUS_NOT_WIRED.to_string(),
        });
    }
    let content = match target {
        McpTarget::ClaudeCode => {
            let (mut root, _) = read_json_object(path)?;
            if let Some(obj) = root.as_object_mut() {
                if let Some(Value::Object(map)) = obj.get_mut("mcpServers") {
                    for id in &managed_ids {
                        map.remove(id);
                    }
                }
            }
            serde_json::to_string_pretty(&root).map_err(|error| error.to_string())? + "\n"
        }
        McpTarget::OpenCode => {
            let (mut root, _) = read_opencode_root(path)?;
            if let Some(obj) = root.as_object_mut() {
                if let Some(Value::Object(map)) = obj.get_mut("mcp") {
                    for id in &managed_ids {
                        map.remove(id);
                    }
                }
            }
            serde_json::to_string_pretty(&root).map_err(|error| error.to_string())? + "\n"
        }
        McpTarget::Codex => {
            let raw = std::fs::read_to_string(path)
                .map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
            extract_codex_block(&raw)?;
            replace_codex_block(&raw, None)?
        }
    };
    let backup = backup_original(backups_root, target, path)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    if let Err(error) = atomic_write(path, &content) {
        rollback_file(path, original_bytes.as_deref());
        return Err(format!("还原 {} 失败：{error}", path.display()));
    }
    let verify_result: Result<(), String> = match target {
        McpTarget::ClaudeCode | McpTarget::OpenCode => {
            let root = if target == McpTarget::ClaudeCode {
                read_json_object(path).map(|(root, _)| root)
            } else {
                read_opencode_root(path).map(|(root, _)| root)
            };
            match root {
                Ok(root) => {
                    let key = if target == McpTarget::ClaudeCode {
                        "mcpServers"
                    } else {
                        "mcp"
                    };
                    let entries = root_entries(&root, key)?;
                    if managed_ids.iter().any(|id| entries.contains_key(id)) {
                        Err("回读校验失败：托管条目未完全移除".to_string())
                    } else {
                        Ok(())
                    }
                }
                Err(error) => Err(error),
            }
        }
        McpTarget::Codex => {
            let written = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
            match extract_codex_block(&written) {
                Ok(None) => Ok(()),
                Ok(Some(_)) => Err("回读校验失败：Codex 托管块未移除".to_string()),
                Err(error) => Err(error),
            }
        }
    };
    if let Err(error) = verify_result {
        rollback_file(path, original_bytes.as_deref());
        return Err(error);
    }
    state.targets.remove(target.as_str());
    if let Err(error) = save_state_at(state_path, &state) {
        rollback_file(path, original_bytes.as_deref());
        return Err(format!("更新 MCP 状态失败：{error}"));
    }
    Ok(McpRestoreResult {
        ok: true,
        target: target.as_str().to_string(),
        path: path.display().to_string(),
        backup: backup.map(|item| item.display().to_string()),
        removed: managed_ids,
        status: STATUS_NOT_WIRED.to_string(),
    })
}

/* ───────────────────────── 视图汇总 ───────────────────────── */

fn load_view_at(servers_path: &Path, state_path: &Path) -> McpServersView {
    let library = load_library_at(servers_path);
    let state = load_state_at(state_path);
    let targets = McpTarget::all()
        .into_iter()
        .map(|target| verify_at(target, &target_path(target), &state))
        .collect();
    McpServersView {
        servers: library.servers,
        targets,
    }
}

pub fn get_mcp_servers_view() -> McpServersView {
    load_view_at(&mcp_servers_file(), &mcp_state_file())
}

// ---------------------------------------------------------------------------
// 连接探测（配置校验 + TCP 可达性；不做 MCP initialize 握手）
// ---------------------------------------------------------------------------

/// 一次连接探测的结论。
///
/// 边界：stdio 只校验命令可在 PATH / 绝对路径上解析；http / sse 只做 TCP 端口可达性，
/// 不发送 MCP 握手、不校验鉴权。真正的会话级连通仍以客户端实际拉起为准。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpProbeResult {
    pub id: String,
    pub name: String,
    pub transport: String,
    /// TCP 可连 / 命令可解析 ⇒ `true`；配置非法或不可达 ⇒ `false`。
    pub reachable: bool,
    /// http/sse 为 `host:port`；stdio 为解析到的可执行路径（未解析时为命令原文）。
    pub target: String,
    pub detail: String,
    pub checked_at: String,
}

/// 对一个已保存的服务器做连接探测（同步；短超时，避免长时间挂起）。
pub fn probe_mcp_server(server: &McpServer) -> McpProbeResult {
    let now = utc_iso();
    match server.transport {
        McpTransport::Stdio => {
            let resolved = resolve_stdio_command(&server.command);
            match resolved {
                Some(path) => McpProbeResult {
                    id: server.id.clone(),
                    name: server.name.clone(),
                    transport: server.transport.as_str().to_string(),
                    reachable: true,
                    target: path.to_string_lossy().to_string(),
                    detail: "启动命令已解析到可执行文件（未实际拉起进程）".to_string(),
                    checked_at: now,
                },
                None => McpProbeResult {
                    id: server.id.clone(),
                    name: server.name.clone(),
                    transport: server.transport.as_str().to_string(),
                    reachable: false,
                    target: server.command.clone(),
                    detail: "未在 PATH 或绝对路径上找到启动命令".to_string(),
                    checked_at: now,
                },
            }
        }
        McpTransport::Http | McpTransport::Sse => {
            let Some((host, port)) = parse_authority(&server.url) else {
                return McpProbeResult {
                    id: server.id.clone(),
                    name: server.name.clone(),
                    transport: server.transport.as_str().to_string(),
                    reachable: false,
                    target: server.url.clone(),
                    detail: "URL 无法解析出主机与端口".to_string(),
                    checked_at: now,
                };
            };
            let (reachable, detail) = probe_tcp(&host, port);
            McpProbeResult {
                id: server.id.clone(),
                name: server.name.clone(),
                transport: server.transport.as_str().to_string(),
                reachable,
                target: format!("{host}:{port}"),
                detail,
                checked_at: now,
            }
        }
    }
}

/// 在 PATH 与绝对路径上解析 stdio 启动命令；命中可执行文件返回其路径。
fn resolve_stdio_command(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    if command.is_empty() {
        return None;
    }
    let candidate = PathBuf::from(command);
    if candidate.is_absolute() {
        return candidate.exists().then_some(candidate);
    }

    let path_var = std::env::var_os("PATH")?;
    #[cfg(windows)]
    const EXTS: [&str; 4] = [".exe", ".cmd", ".bat", ".com"];
    #[cfg(not(windows))]
    const EXTS: [&str; 0] = [];

    for dir in std::env::split_paths(&path_var) {
        let base = dir.join(command);
        if base.exists() {
            return Some(base);
        }
        for ext in EXTS {
            let with_ext = dir.join(format!("{command}{ext}"));
            if with_ext.exists() {
                return Some(with_ext);
            }
        }
    }
    None
}

/// 从 `http(s)://host[:port]/path` 解析主机与端口；缺省 80 / 443。
fn parse_authority(url: &str) -> Option<(String, u16)> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let authority = rest.split('/').next()?.to_string();
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host.to_string(), port.parse::<u16>().ok()?),
        None => (authority, if trimmed.starts_with("https://") { 443 } else { 80 }),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
    if host.is_empty() {
        return None;
    }
    Some((host, port))
}

/// TCP 短超时探测；返回 `(可达, 说明)`。
fn probe_tcp(host: &str, port: u16) -> (bool, String) {
    let addrs: Vec<std::net::SocketAddr> = match (host, port).to_socket_addrs() {
        Ok(addrs) => addrs.collect(),
        Err(error) => return (false, format!("地址解析失败：{error}")),
    };
    if addrs.is_empty() {
        return (false, "地址解析失败：无可用地址".to_string());
    }
    for addr in addrs {
        if std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(3)).is_ok() {
            return (true, format!("TCP 端口 {port} 可连接（未发送 MCP 握手）"));
        }
    }
    (false, format!("TCP 端口 {port} 连接失败"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdio_server(id: &str, name: &str) -> McpServer {
        McpServer {
            id: id.to_string(),
            name: name.to_string(),
            description: String::new(),
            transport: McpTransport::Stdio,
            command: "npx".to_string(),
            args: vec!["-y".to_string(), "@modelcontextprotocol/server-filesystem".to_string()],
            env: BTreeMap::new(),
            url: String::new(),
            headers: BTreeMap::new(),
            enabled: true,
            created_at: None,
            updated_at: None,
        }
    }

    fn remote_server(id: &str, name: &str, transport: McpTransport) -> McpServer {
        McpServer {
            id: id.to_string(),
            name: name.to_string(),
            description: String::new(),
            transport,
            command: String::new(),
            args: Vec::new(),
            env: BTreeMap::new(),
            url: "https://mcp.example.com/sse".to_string(),
            headers: BTreeMap::from([("Authorization".to_string(), "Bearer tok".to_string())]),
            enabled: true,
            created_at: None,
            updated_at: None,
        }
    }

    #[test]
    fn normalize_and_library_crud_validation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp_servers.json");
        let mut library = McpLibrary::default();

        // 空 id 由名称生成 slug，重名递增。
        let first = normalize_server(stdio_server("", "Filesystem Server!"), None, &BTreeSet::new())
            .expect("slug");
        assert_eq!(first.id, "filesystem-server");
        library.servers.push(first);
        let existing_ids: BTreeSet<String> = library.servers.iter().map(|s| s.id.clone()).collect();
        let second = normalize_server(stdio_server("", "Filesystem Server!"), None, &existing_ids)
            .expect("dedup slug");
        assert_eq!(second.id, "filesystem-server-2");

        // 校验：stdio 必须有 command；http 必须是 http(s)；非法 id。
        let mut bad = stdio_server("bad", "Bad");
        bad.command = "  ".into();
        assert!(normalize_server(bad, None, &BTreeSet::new()).is_err());
        let mut bad = remote_server("bad", "Bad", McpTransport::Http);
        bad.url = "ftp://example.com".into();
        assert!(normalize_server(bad, None, &BTreeSet::new()).is_err());
        let mut bad = stdio_server("Bad ID", "Bad");
        bad.id = "Bad ID".into();
        assert!(normalize_server(bad, None, &BTreeSet::new()).is_err());

        // 落盘 / 读回。
        save_library_at(&path, &library).unwrap();
        let loaded = load_library_at(&path);
        assert_eq!(loaded.servers.len(), 1);
        assert_eq!(loaded.servers[0].id, "filesystem-server");
        assert_eq!(loaded.servers[0].created_at, loaded.servers[0].updated_at);
        // 损坏文件回落空库。
        std::fs::write(&path, "{broken").unwrap();
        assert!(load_library_at(&path).servers.is_empty());
    }

    #[test]
    fn parse_authority_extracts_host_and_port() {
        assert_eq!(
            parse_authority("http://example.com:9000/sse"),
            Some(("example.com".to_string(), 9000))
        );
        assert_eq!(
            parse_authority("https://example.com/"),
            Some(("example.com".to_string(), 443))
        );
        assert_eq!(
            parse_authority("http://example.com"),
            Some(("example.com".to_string(), 80))
        );
        assert_eq!(parse_authority("ftp://example.com"), None);
        assert_eq!(parse_authority("not-a-url"), None);
    }

    #[test]
    fn probe_reports_unreachable_for_missing_stdio_command() {
        let mut server = stdio_server("probe-missing", "Probe");
        server.command = "definitely-not-a-real-binary-xyz".to_string();
        let result = probe_mcp_server(&server);
        assert!(!result.reachable, "PATH 上找不到命令必须判不可达");
        assert!(result.detail.contains("PATH"));
    }

    #[test]
    fn probe_rejects_unparseable_remote_url() {
        let mut server = remote_server("probe-bad-url", "Probe", McpTransport::Http);
        server.url = "ftp://example.com".to_string();
        let result = probe_mcp_server(&server);
        assert!(!result.reachable);
        assert!(result.detail.contains("URL"));
    }

    #[test]
    fn claude_plan_apply_verify_drift_restore_preserves_external() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".claude.json");
        let state_path = dir.path().join("store/mcp/state.json");
        let backups = dir.path().join("store/mcp/backups");
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&json!({
                "theme": "dark",
                "mcpServers": {
                    "external": { "type": "stdio", "command": "ext", "args": [], "env": {} }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let library = McpLibrary {
            version: 1,
            servers: vec![
                stdio_server("fs", "Filesystem"),
                remote_server("web", "Web", McpTransport::Http),
            ],
        };
        let state = McpSyncState::default();
        let ids = vec!["fs".to_string(), "web".to_string()];
        let (plan, _) = compute_plan_at(McpTarget::ClaudeCode, &path, &library, &state, &ids).unwrap();
        assert!(plan.parse_error.is_none());
        assert_eq!(
            plan.changes
                .iter()
                .map(|c| (c.server_id.as_str(), c.action.as_str(), c.external_conflict))
                .collect::<Vec<_>>(),
            vec![
                ("fs", "add", false),
                ("web", "add", false),
            ]
        );

        let result = apply_sync_at(
            McpTarget::ClaudeCode,
            &path,
            &library,
            &state_path,
            &backups,
            &ids,
        )
        .unwrap();
        assert!(result.ok);
        assert_eq!(result.applied, vec!["fs".to_string(), "web".to_string()]);
        let root: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(root["theme"], "dark");
        assert!(root["mcpServers"]["external"]["command"] == "ext");
        assert_eq!(root["mcpServers"]["fs"]["type"], "stdio");
        assert_eq!(root["mcpServers"]["fs"]["command"], "npx");
        assert_eq!(root["mcpServers"]["web"]["type"], "http");
        // 备份存在。
        let backup_dir = backups.join("claude-code");
        assert!(std::fs::read_dir(&backup_dir).unwrap().count() >= 1);

        let state = load_state_at(&state_path);
        let status = verify_at(McpTarget::ClaudeCode, &path, &state);
        assert_eq!(status.status, STATUS_WIRED);
        assert_eq!(status.managed_ids, vec!["fs".to_string(), "web".to_string()]);

        // 外部修改托管条目 -> 漂移。
        let mut root: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        root["mcpServers"]["fs"]["command"] = json!("evil");
        std::fs::write(&path, serde_json::to_string_pretty(&root).unwrap()).unwrap();
        assert_eq!(verify_at(McpTarget::ClaudeCode, &path, &state).status, STATUS_DRIFTED);

        // 再次应用应修复漂移（plan 为 update）。
        let (plan, _) = compute_plan_at(McpTarget::ClaudeCode, &path, &library, &state, &ids).unwrap();
        let fs_change = plan.changes.iter().find(|c| c.server_id == "fs").unwrap();
        assert_eq!(fs_change.action, "update");
        apply_sync_at(
            McpTarget::ClaudeCode,
            &path,
            &library,
            &state_path,
            &backups,
            &ids,
        )
        .unwrap();
        let state = load_state_at(&state_path);
        assert_eq!(verify_at(McpTarget::ClaudeCode, &path, &state).status, STATUS_WIRED);

        // 只选一个：旧的另一个托管条目被移除，外部条目保留。
        apply_sync_at(
            McpTarget::ClaudeCode,
            &path,
            &library,
            &state_path,
            &backups,
            &["web".to_string()],
        )
        .unwrap();
        let root: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(root["mcpServers"].get("fs").is_none());
        assert_eq!(root["mcpServers"]["web"]["url"], "https://mcp.example.com/sse");
        assert!(root["mcpServers"]["external"]["command"] == "ext");

        // 还原：移除托管条目，保留外部键值。
        restore_at(McpTarget::ClaudeCode, &path, &state_path, &backups).unwrap();
        let root: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(root["theme"], "dark");
        assert!(root["mcpServers"].get("web").is_none());
        assert_eq!(root["mcpServers"]["external"]["command"], "ext");
        let state = load_state_at(&state_path);
        assert_eq!(verify_at(McpTarget::ClaudeCode, &path, &state).status, STATUS_NOT_WIRED);
    }

    #[test]
    fn opencode_jsonc_parses_comments_and_trailing_commas_and_preserves_external() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("opencode.jsonc");
        let state_path = dir.path().join("state.json");
        let backups = dir.path().join("backups");
        let raw = r#"{
  // user comment
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "external": { "type": "local", "command": ["ext"], },
  },
}"#;
        std::fs::write(&path, raw).unwrap();
        let library = McpLibrary {
            version: 1,
            servers: vec![
                stdio_server("fs", "Filesystem"),
                remote_server("web", "Web", McpTransport::Sse),
            ],
        };
        let ids = vec!["fs".to_string(), "web".to_string()];
        apply_sync_at(
            McpTarget::OpenCode,
            &path,
            &library,
            &state_path,
            &backups,
            &ids,
        )
        .unwrap();
        let root: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(root["$schema"], "https://opencode.ai/config.json");
        assert_eq!(root["mcp"]["external"]["command"][0], "ext");
        assert_eq!(root["mcp"]["fs"]["type"], "local");
        assert_eq!(root["mcp"]["fs"]["command"][0], "npx");
        assert_eq!(root["mcp"]["fs"]["enabled"], true);
        assert_eq!(root["mcp"]["fs"]["environment"], json!({}));
        assert_eq!(root["mcp"]["web"]["type"], "remote");
        assert_eq!(root["mcp"]["web"]["headers"]["Authorization"], "Bearer tok");

        let state = load_state_at(&state_path);
        assert_eq!(verify_at(McpTarget::OpenCode, &path, &state).status, STATUS_WIRED);
        restore_at(McpTarget::OpenCode, &path, &state_path, &backups).unwrap();
        let root: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(root["mcp"].get("fs").is_none());
        assert!(root["mcp"].get("web").is_none());
        assert_eq!(root["mcp"]["external"]["command"][0], "ext");
    }

    #[test]
    fn codex_block_roundtrip_removal_and_malformed_markers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let state_path = dir.path().join("state.json");
        let backups = dir.path().join("backups");
        std::fs::write(
            &path,
            "model = \"o3\"\n\n[mcp_servers.external]\ncommand = \"ext\"\n",
        )
        .unwrap();
        let mut fs_server = stdio_server("fs", "Filesystem");
        fs_server.env.insert("ROOT".to_string(), "/tmp/\"quoted\"".to_string());
        let library = McpLibrary {
            version: 1,
            servers: vec![
                fs_server,
                remote_server("web", "Web", McpTransport::Http),
            ],
        };
        let ids = vec!["fs".to_string(), "web".to_string()];
        let state = McpSyncState::default();
        let (plan, _) = compute_plan_at(McpTarget::Codex, &path, &library, &state, &ids).unwrap();
        assert!(plan.parse_error.is_none());
        // 外部同名 mcp_servers.external 在 codex 中不与选中 id 冲突；
        // 若本地库也有 external id 则冲突。
        let mut library_conflict = library.clone();
        library_conflict
            .servers
            .push(stdio_server("external", "Conflict"));
        let (plan, _) = compute_plan_at(
            McpTarget::Codex,
            &path,
            &library_conflict,
            &state,
            &["external".to_string()],
        )
        .unwrap();
        assert!(plan.changes[0].external_conflict);
        assert!(plan.warnings.iter().any(|w| w.contains("外部配置同名")));

        apply_sync_at(
            McpTarget::Codex,
            &path,
            &library,
            &state_path,
            &backups,
            &ids,
        )
        .unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("model = \"o3\""));
        assert!(written.contains("[mcp_servers.external]\ncommand = \"ext\""));
        assert_eq!(written.matches(CODEX_MARKER_START).count(), 1);
        assert!(written.contains("[mcp_servers.fs]"));
        assert!(written.contains("args = [\"-y\", \"@modelcontextprotocol/server-filesystem\"]"));
        assert!(written.contains("http_headers = { \"Authorization\" = \"Bearer tok\" }"));
        assert!(written.contains("\\\"quoted\\\""));
        let state = load_state_at(&state_path);
        assert_eq!(verify_at(McpTarget::Codex, &path, &state).status, STATUS_WIRED);

        // 重放相同集合：无重复块。
        apply_sync_at(
            McpTarget::Codex,
            &path,
            &library,
            &state_path,
            &backups,
            &ids,
        )
        .unwrap();
        let written_again = std::fs::read_to_string(&path).unwrap();
        assert_eq!(written_again.matches(CODEX_MARKER_START).count(), 1);
        assert!(written_again.contains("[mcp_servers.external]"));

        // 外部篡改托管块 -> 漂移。
        let tampered = written_again.replace("command = \"npx\"", "command = \"tampered\"");
        std::fs::write(&path, tampered).unwrap();
        let state = load_state_at(&state_path);
        assert_eq!(verify_at(McpTarget::Codex, &path, &state).status, STATUS_DRIFTED);

        // 只选 web：块内移除 fs，外部配置仍保留。
        apply_sync_at(
            McpTarget::Codex,
            &path,
            &library,
            &state_path,
            &backups,
            &["web".to_string()],
        )
        .unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(!written.contains("[mcp_servers.fs]"));
        assert!(written.contains("[mcp_servers.web]"));
        assert!(written.contains("[mcp_servers.external]\ncommand = \"ext\""));
        // extract 块内文本。
        let block = extract_codex_block(&written).unwrap().unwrap();
        assert_eq!(block, "[mcp_servers.web]\nurl = \"https://mcp.example.com/sse\"\nhttp_headers = { \"Authorization\" = \"Bearer tok\" }");

        restore_at(McpTarget::Codex, &path, &state_path, &backups).unwrap();
        let restored = std::fs::read_to_string(&path).unwrap();
        assert!(!restored.contains(CODEX_MARKER_START));
        assert!(!restored.contains("[mcp_servers.web]"));
        assert!(restored.contains("[mcp_servers.external]\ncommand = \"ext\""));

        // 标记不配对 -> parse 失败且 0 写入。
        let broken = format!("model = \"o3\"\n{CODEX_MARKER_START}\n[mcp_servers.x]\nurl = \"http://x\"\n");
        std::fs::write(&path, &broken).unwrap();
        let state = load_state_at(&state_path);
        let (plan, _) = compute_plan_at(McpTarget::Codex, &path, &library, &state, &ids).unwrap();
        assert!(plan.parse_error.is_some());
        let error = apply_sync_at(
            McpTarget::Codex,
            &path,
            &library,
            &state_path,
            &backups,
            &ids,
        )
        .unwrap_err();
        assert!(error.contains("标记"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
        assert_eq!(
            verify_at(McpTarget::Codex, &path, &state).status,
            STATUS_PARSE_FAILED
        );
    }

    #[test]
    fn json_parse_failure_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".claude.json");
        let state_path = dir.path().join("state.json");
        let backups = dir.path().join("backups");
        let broken = "{ not valid json";
        std::fs::write(&path, broken).unwrap();
        let library = McpLibrary::default();
        let ids: Vec<String> = Vec::new();
        let state = McpSyncState::default();
        let (plan, _) = compute_plan_at(McpTarget::ClaudeCode, &path, &library, &state, &ids).unwrap();
        assert!(plan.parse_error.is_some());
        let error = apply_sync_at(
            McpTarget::ClaudeCode,
            &path,
            &library,
            &state_path,
            &backups,
            &ids,
        )
        .unwrap_err();
        assert!(error.contains("解析"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
        assert!(!state_path.exists());
        assert_eq!(
            verify_at(McpTarget::ClaudeCode, &path, &state).status,
            STATUS_PARSE_FAILED
        );
    }

    #[test]
    fn claude_external_same_name_is_reported_as_conflict_and_overwritten_on_apply() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".claude.json");
        let _state_path = dir.path().join("state.json");
        let _backups = dir.path().join("backups");
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&json!({
                "mcpServers": { "fs": { "type": "stdio", "command": "old", "args": [], "env": {} } }
            }))
            .unwrap(),
        )
        .unwrap();
        let library = McpLibrary {
            version: 1,
            servers: vec![stdio_server("fs", "Filesystem")],
        };
        let state = McpSyncState::default();
        let ids = vec!["fs".to_string()];
        let (plan, _) = compute_plan_at(McpTarget::ClaudeCode, &path, &library, &state, &ids).unwrap();
        assert_eq!(plan.changes.len(), 1);
        assert_eq!(plan.changes[0].action, "update");
        assert!(plan.changes[0].external_conflict);
        assert!(plan.warnings.iter().any(|w| w.contains("外部配置同名")));
    }

    #[test]
    fn strip_jsonc_keeps_urls_and_removes_only_trailing_commas() {
        let stripped = strip_jsonc(
            r#"{
  // c1
  "url": "https://example.com/a//b",
  /* c2 */
  "list": [1, 2, ],
}"#,
        );
        let value: Value = serde_json::from_str(&stripped).unwrap();
        assert_eq!(value["url"], "https://example.com/a//b");
        assert_eq!(value["list"], json!([1, 2]));
    }
}