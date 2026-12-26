//! MCP 中心 · 客户端配置适配（移植自 cc-switch `src-tauri/src/mcp/*`）。
//!
//! 每个客户端各有自己的配置文件、原生字段与“启用”语义；本模块把它们统一成
//! `serde_json::Value` 规范（`type: stdio | http | sse`），并负责写回原生格式：
//!
//! | 客户端 | 位置（相对用户主目录） | 原生结构 |
//! |:--|:--|:--|
//! | Claude Code | `~/.claude.json` | `mcpServers` |
//! | Codex | `~/.codex/config.toml` | `[mcp_servers.<id>]`，远程头写 `http_headers` |
//! | Gemini CLI | `~/.gemini/settings.json` | `mcpServers` |
//! | Grok Build | `~/.grok/config.toml` | `[mcp_servers.<id>]`，远程头写 `headers` |
//! | OpenCode | `~/.config/opencode/opencode.{jsonc,json}` | `mcp`，`local` / `remote` |
//! | Antigravity | `~/.gemini/config/mcp_config.json` | `mcpServers` + `disabled` |
//! | GitHub Copilot | `~/.copilot/mcp-config.json` | `mcpServers`，stdio 写 `type: local` |
//! | Kimi Code | `~/.kimi-code/mcp.json` | `mcpServers` + `enabled` / `transport: sse` |
//! | CodeBuddy | `~/.codebuddy/.mcp.json`（按查找顺序） | `mcpServers` |
//! | MiniMax Code | `~/.minimax/mcp.json` | `mcpServers` + `enabled` |
//! | Pi | `~/.pi/agent/mcp.json` | `mcpServers` + `disabledServers` / `enabledServers` |
//! | Oh My Pi | `~/.omp/agent/mcp.json` | 同 Pi |
//! | ZCode | `~/.zcode/cli/config.json` | `mcp.servers` + `enabled` |
//! | Hermes | `~/.hermes/config.yaml`（`HERMES_HOME` / Windows `%LOCALAPPDATA%\hermes`） | `mcp_servers`（YAML，无 `type` 字段，`enabled` / `timeout` 等原生字段保留） |
//! | WorkBuddy | `~/.workbuddy/mcp.json`（`WORKBUDDY_CONFIG_DIR`） | `mcpServers`（合并写，`managedBy: connector` 条目不碰） |
//! | Qoder CLI | `~/.qoder/settings.json`（`QODER_CONFIG_DIR` / 国内版 `~/.qoder-cn`） | `mcpServers`（合并写，保留 `timeout` / `trust` 等原生字段） |
//! | DeepSeek Harness | `~/.dsh/profiles/<profile>/cordis.patch.yml` | YAML 补丁序列里的 `@deepseek-ai/dsh-mcp-client` 插件条目 |

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::config::{atomic_write, home_dir, now_ms, store_dir};
use super::mcp_center::McpApp;

// ---------------------------------------------------------------------------
// 规范校验（cc-switch `mcp/validation.rs`）
// ---------------------------------------------------------------------------

/// 基础校验：允许 stdio/http/sse；省略 type 视为 stdio；对应必填字段必须存在。
pub fn validate_server_spec(spec: &Value) -> Result<(), String> {
    let obj = spec
        .as_object()
        .ok_or_else(|| "MCP 服务器连接定义必须为 JSON 对象".to_string())?;
    let t_opt = obj.get("type").and_then(Value::as_str);
    let is_stdio = t_opt.map(|t| t == "stdio").unwrap_or(true);
    let is_http = t_opt == Some("http");
    let is_sse = t_opt == Some("sse");
    if !(is_stdio || is_http || is_sse) {
        return Err("MCP 服务器 type 必须是 'stdio'、'http' 或 'sse'（或省略表示 stdio）".into());
    }
    if is_stdio {
        let cmd = obj.get("command").and_then(Value::as_str).unwrap_or("");
        if cmd.trim().is_empty() {
            return Err("stdio 类型的 MCP 服务器缺少 command 字段".into());
        }
        return Ok(());
    }
    let url = obj.get("url").and_then(Value::as_str).unwrap_or("");
    if url.trim().is_empty() {
        return Err(format!("{t_opt:?} 类型的 MCP 服务器缺少 url 字段"));
    }
    Ok(())
}

/// 写出侧的传输类型：显式 `type` 优先；写了 stdio（或省略）却只有 url 没有 command ⇒ http。
pub fn spec_transport_type(spec: &Value) -> &str {
    let has = |key: &str| {
        spec.get(key)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    };
    let explicit = spec.get("type").and_then(Value::as_str);
    if matches!(explicit, None | Some("stdio")) && !has("command") && has("url") {
        return "http";
    }
    explicit.unwrap_or("stdio")
}

/// 原生「标准 mcpServers」条目 → 统一规范（补默认 `type`、去掉 `enabled`）。
fn unified_std(entry: &Value) -> Value {
    let mut spec = entry.clone();
    if let Some(obj) = spec.as_object_mut() {
        obj.remove("enabled");
        obj.remove("disabled");
        if obj.get("type").and_then(Value::as_str).is_none() {
            if obj.get("url").and_then(Value::as_str).is_some_and(|u| !u.trim().is_empty()) {
                obj.insert("type".into(), json!("http"));
            } else {
                obj.insert("type".into(), json!("stdio"));
            }
        }
    }
    spec
}

/// 统一规范 → 原生「标准 mcpServers」条目（补 `type` 默认）。
fn native_std(spec: &Value) -> Value {
    let mut s = spec.clone();
    if let Some(obj) = s.as_object_mut() {
        if obj.get("type").and_then(Value::as_str).is_none() {
            let kind = spec_transport_type(spec);
            obj.insert("type".into(), json!(kind));
        }
        obj.remove("enabled");
        obj.remove("disabled");
    }
    s
}

// ---------------------------------------------------------------------------
// 路径
// ---------------------------------------------------------------------------

fn claude_dir() -> PathBuf {
    home_dir().join(".claude")
}
fn claude_mcp_path() -> PathBuf {
    // CLAUDE_CONFIG_DIR 覆盖时，Claude 把 .claude.json 放在该目录内（cc-switch 同口径）。
    if let Some(dir) = env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir).join(".claude.json");
    }
    home_dir().join(".claude.json")
}
fn gemini_dir() -> PathBuf {
    home_dir().join(".gemini")
}
fn gemini_settings_path() -> PathBuf {
    gemini_dir().join("settings.json")
}
fn codex_dir() -> PathBuf {
    env::var_os("CODEX_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".codex"))
}
fn codex_config_path() -> PathBuf {
    codex_dir().join("config.toml")
}
fn grok_dir() -> PathBuf {
    env::var_os("GROK_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".grok"))
}
fn grok_config_path() -> PathBuf {
    grok_dir().join("config.toml")
}
fn opencode_dir() -> PathBuf {
    home_dir().join(".config").join("opencode")
}
fn opencode_config_path() -> PathBuf {
    let dir = opencode_dir();
    for name in ["opencode.jsonc", "opencode.json"] {
        let path = dir.join(name);
        if path.exists() {
            return path;
        }
    }
    dir.join("opencode.json")
}
fn mcode_data_dir() -> PathBuf {
    if let Some(v) = env::var_os("MINIMAX_DATA_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    home_dir().join(".minimax")
}
fn mcode_mcp_path() -> PathBuf {
    mcode_data_dir().join("mcp.json")
}
fn kimi_data_dir() -> PathBuf {
    if let Some(v) = env::var_os("KIMI_CODE_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    home_dir().join(".kimi-code")
}
fn kimi_mcp_path() -> PathBuf {
    kimi_data_dir().join("mcp.json")
}
fn zcode_dir() -> PathBuf {
    home_dir().join(".zcode")
}
fn zcode_cli_config_path() -> PathBuf {
    zcode_dir().join("cli").join("config.json")
}
fn codebuddy_config_path() -> PathBuf {
    let config_dir = env::var_os("CODEBUDDY_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".codebuddy"));
    let base_dir = home_dir();
    let candidates = [
        config_dir.join(".mcp.json"),
        config_dir.join("mcp.json"),
        base_dir.join(".codebuddy.json"),
    ];
    candidates
        .iter()
        .find(|p| p.exists())
        .cloned()
        .unwrap_or_else(|| candidates[0].clone())
}
fn copilot_dir() -> PathBuf {
    env::var_os("COPILOT_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".copilot"))
}
fn copilot_mcp_path() -> PathBuf {
    copilot_dir().join("mcp-config.json")
}
fn copilot_options_path() -> PathBuf {
    store_dir().join("mcp-center").join("copilot-mcp-options.json")
}
fn agy_custom_dir() -> PathBuf {
    home_dir().join(".gemini").join("config")
}
fn agy_mcp_path() -> PathBuf {
    agy_custom_dir().join("mcp_config.json")
}
fn pi_agent_dir() -> PathBuf {
    env::var_os("PI_CODING_AGENT_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".pi").join("agent"))
}
fn pi_mcp_path() -> PathBuf {
    pi_agent_dir().join("mcp.json")
}
fn omp_agent_dir() -> PathBuf {
    home_dir().join(".omp").join("agent")
}
fn omp_mcp_path() -> PathBuf {
    omp_agent_dir().join("mcp.json")
}

/// Hermes 目录：`HERMES_HOME` → Windows `%LOCALAPPDATA%\hermes` / 其它平台 `~/.hermes`（对齐 cc-switch）。
fn hermes_dir() -> PathBuf {
    if let Some(raw) = env::var_os("HERMES_HOME") {
        let text = raw.to_string_lossy().trim().to_string();
        if !text.is_empty() {
            return PathBuf::from(text);
        }
    }
    #[cfg(windows)]
    {
        if let Some(local) = env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(local).join("hermes");
        }
        home_dir().join("AppData").join("Local").join("hermes")
    }
    #[cfg(not(windows))]
    {
        home_dir().join(".hermes")
    }
}
fn hermes_config_path() -> PathBuf {
    hermes_dir().join("config.yaml")
}

/// WorkBuddy 配置根：`WORKBUDDY_CONFIG_DIR` → `~/.workbuddy`（国内版）/ `~/.workbuddy-ai`（国际版）。
fn workbuddy_data_dir() -> PathBuf {
    if let Some(raw) = env::var_os("WORKBUDDY_CONFIG_DIR") {
        let text = raw.to_string_lossy().trim().to_string();
        if !text.is_empty() {
            return PathBuf::from(text);
        }
    }
    let cn = home_dir().join(".workbuddy");
    if cn.is_dir() {
        return cn;
    }
    let global = home_dir().join(".workbuddy-ai");
    if global.is_dir() {
        return global;
    }
    cn
}
fn workbuddy_mcp_path() -> PathBuf {
    workbuddy_data_dir().join("mcp.json")
}

/// Qoder CLI 配置根：`QODER_CONFIG_DIR` → `~/.qoder`（国际版）/ `~/.qoder-cn`（国内版）。
fn qoder_data_dir() -> PathBuf {
    if let Some(raw) = env::var_os("QODER_CONFIG_DIR") {
        let text = raw.to_string_lossy().trim().to_string();
        if !text.is_empty() {
            return PathBuf::from(text);
        }
    }
    let global = home_dir().join(".qoder");
    if global.is_dir() {
        return global;
    }
    let cn = home_dir().join(".qoder-cn");
    if cn.is_dir() {
        return cn;
    }
    global
}
fn qoder_settings_path() -> PathBuf {
    qoder_data_dir().join("settings.json")
}

const DSH_MCP_PLUGIN: &str = "@deepseek-ai/dsh-mcp-client";

fn dsh_home_dir() -> PathBuf {
    super::agent_wiring::dsh::dsh_home(None)
}
fn dsh_profile_path(profile: &str) -> PathBuf {
    super::agent_wiring::dsh::profile_patch(&dsh_home_dir(), profile)
}
fn dsh_profile_names() -> Vec<String> {
    super::agent_wiring::dsh::writable_profiles(&dsh_home_dir())
}

/// 该客户端是否已安装 / 初始化（未安装时不创建文件，与 cc-switch 一致）。
pub fn app_available(app: McpApp) -> bool {
    match app {
        McpApp::Claude => claude_dir().exists() || claude_mcp_path().exists(),
        McpApp::Gemini => gemini_dir().exists(),
        McpApp::GrokBuild => grok_dir().exists(),
        McpApp::OpenCode => opencode_dir().exists(),
        McpApp::Zcode => zcode_dir().exists(),
        McpApp::Pi => pi_agent_dir().is_dir(),
        McpApp::Omp => omp_agent_dir().is_dir(),
        McpApp::Hermes => hermes_dir().exists(),
        McpApp::Codex
        | McpApp::Mcode
        | McpApp::Kimi
        | McpApp::Codebuddy
        | McpApp::Dsh
        | McpApp::Agy
        | McpApp::Copilot
        | McpApp::WorkBuddy
        | McpApp::Qoder => true,
    }
}

/// 该客户端 MCP 配置文件的位置（提示 / tooltip 用）。
pub fn app_config_path(app: McpApp) -> String {
    let path = match app {
        McpApp::Claude => claude_mcp_path(),
        McpApp::Codex => codex_config_path(),
        McpApp::Gemini => gemini_settings_path(),
        McpApp::GrokBuild => grok_config_path(),
        McpApp::OpenCode => opencode_config_path(),
        McpApp::Agy => agy_mcp_path(),
        McpApp::Copilot => copilot_mcp_path(),
        McpApp::Dsh => dsh_profile_path("web"),
        McpApp::Kimi => kimi_mcp_path(),
        McpApp::Codebuddy => codebuddy_config_path(),
        McpApp::Mcode => mcode_mcp_path(),
        McpApp::Pi => pi_mcp_path(),
        McpApp::Omp => omp_mcp_path(),
        McpApp::Zcode => zcode_cli_config_path(),
        McpApp::Hermes => hermes_config_path(),
        McpApp::WorkBuddy => workbuddy_mcp_path(),
        McpApp::Qoder => qoder_settings_path(),
    };
    path.to_string_lossy().into_owned()
}

// ---------------------------------------------------------------------------
// 文件读写辅助
// ---------------------------------------------------------------------------

fn write_text(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录 {} 失败：{e}", parent.display()))?;
    }
    atomic_write(path, text).map_err(|e| format!("写入 {} 失败：{e}", path.display()))
}

fn read_text_opt(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("读取 {} 失败：{e}", path.display())),
    }
}

fn read_json_doc(path: &Path) -> Result<Value, String> {
    let Some(text) = read_text_opt(path)? else {
        return Ok(json!({}));
    };
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(&text).map_err(|e| format!("解析 {} 失败：{e}", path.display()))
}

fn write_json_doc(path: &Path, doc: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
    write_text(path, &text)
}

/// 读 `{ "mcpServers": { ... } }` 形态（不存在的文件视作空）。
fn read_std_servers(path: &Path) -> Result<BTreeMap<String, Value>, String> {
    let doc = read_json_doc(path)?;
    let mut out = BTreeMap::new();
    if let Some(obj) = doc.get("mcpServers").and_then(Value::as_object) {
        for (k, v) in obj {
            if v.is_object() {
                out.insert(k.clone(), unified_std(v));
            }
        }
    }
    Ok(out)
}

/// 改 `{ "mcpServers": { ... } }` 里的单个条目；`None` 删除。
fn write_std_server(path: &Path, id: &str, spec: Option<&Value>) -> Result<(), String> {
    let mut doc = read_json_doc(path)?;
    if !doc.is_object() {
        doc = json!({});
    }
    let root = doc.as_object_mut().unwrap();
    if !root.get("mcpServers").is_some_and(Value::is_object) {
        root.insert("mcpServers".into(), json!({}));
    }
    let servers = root.get_mut("mcpServers").and_then(Value::as_object_mut).unwrap();
    match spec {
        Some(s) => {
            servers.insert(id.to_string(), native_std(s));
        }
        None => {
            servers.remove(id);
        }
    }
    write_json_doc(path, &doc)
}

// ---------------------------------------------------------------------------
// 原生 spec 转换
// ---------------------------------------------------------------------------

/// Kimi Code / MiniMax Code / ZCode 形态：`enabled: true` +（Kimi）`transport: "sse"`。
fn native_flagged_spec(spec: &Value, transport_key: bool) -> Value {
    let mut s = spec.clone();
    if let Some(obj) = s.as_object_mut() {
        obj.remove("enabled");
        obj.remove("transport");
        if transport_key {
            let kind = spec_transport_type(spec).to_string();
            obj.remove("type");
            if kind == "sse" {
                obj.insert("transport".into(), json!("sse"));
            }
        }
        obj.insert("enabled".into(), json!(true));
    }
    s
}

fn unified_flagged_spec(entry: &Value, transport_key: bool) -> (Value, bool) {
    let enabled = entry.get("enabled").and_then(Value::as_bool).unwrap_or(true);
    let mut spec = entry.clone();
    if let Some(obj) = spec.as_object_mut() {
        obj.remove("enabled");
        let transport = obj.remove("transport");
        if transport_key {
            if let Some(t) = transport {
                if obj.get("type").is_none() {
                    obj.insert("type".into(), t);
                }
            }
        }
        if let Some(t) = obj.get("type").and_then(Value::as_str) {
            if t == "streamable-http" {
                obj.insert("type".into(), json!("http"));
            }
        } else if obj.get("url").and_then(Value::as_str).is_some_and(|u| !u.trim().is_empty()) {
            obj.insert("type".into(), json!("http"));
        } else {
            obj.insert("type".into(), json!("stdio"));
        }
    }
    (spec, enabled)
}

// ── OpenCode ────────────────────────────────────────────────────────────────

fn to_opencode_spec(spec: &Value) -> Result<Value, String> {
    let obj = spec.as_object().ok_or("MCP spec 必须为 JSON 对象")?;
    let mut out = Map::new();
    match spec_transport_type(spec) {
        "stdio" => {
            out.insert("type".into(), json!("local"));
            let cmd = obj.get("command").and_then(Value::as_str).unwrap_or("");
            let mut arr = vec![json!(cmd)];
            if let Some(args) = obj.get("args").and_then(Value::as_array) {
                arr.extend(args.iter().cloned());
            }
            out.insert("command".into(), Value::Array(arr));
            if let Some(env_map) = obj.get("env").and_then(Value::as_object) {
                if !env_map.is_empty() {
                    out.insert("environment".into(), Value::Object(env_map.clone()));
                }
            }
            out.insert("enabled".into(), json!(true));
        }
        "sse" | "http" => {
            out.insert("type".into(), json!("remote"));
            if let Some(url) = obj.get("url") {
                out.insert("url".into(), url.clone());
            }
            if let Some(headers) = obj.get("headers").and_then(Value::as_object) {
                if !headers.is_empty() {
                    out.insert("headers".into(), Value::Object(headers.clone()));
                }
            }
            out.insert("enabled".into(), json!(true));
        }
        other => return Err(format!("未知 MCP 传输类型：{other}")),
    }
    Ok(Value::Object(out))
}

fn from_opencode_spec(entry: &Value) -> Result<Value, String> {
    let obj = entry.as_object().ok_or("OpenCode MCP 条目必须为对象")?;
    let kind = obj.get("type").and_then(Value::as_str).unwrap_or("local");
    let mut out = Map::new();
    match kind {
        "local" => {
            out.insert("type".into(), json!("stdio"));
            if let Some(arr) = obj.get("command").and_then(Value::as_array) {
                if let Some(cmd) = arr.first().and_then(Value::as_str) {
                    out.insert("command".into(), json!(cmd));
                }
                if arr.len() > 1 {
                    out.insert("args".into(), Value::Array(arr[1..].to_vec()));
                }
            }
            if let Some(env_map) = obj.get("environment").and_then(Value::as_object) {
                if !env_map.is_empty() {
                    out.insert("env".into(), Value::Object(env_map.clone()));
                }
            }
        }
        "remote" => {
            out.insert("type".into(), json!("http"));
            if let Some(url) = obj.get("url") {
                out.insert("url".into(), url.clone());
            }
            if let Some(headers) = obj.get("headers").and_then(Value::as_object) {
                if !headers.is_empty() {
                    out.insert("headers".into(), Value::Object(headers.clone()));
                }
            }
        }
        other => return Err(format!("未知 OpenCode MCP 类型：{other}")),
    }
    Ok(Value::Object(out))
}

fn strip_jsonc(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            continue;
        }
        if c == '/' {
            match chars.peek() {
                Some('/') => {
                    for n in chars.by_ref() {
                        if n == '\n' {
                            out.push('\n');
                            break;
                        }
                    }
                    continue;
                }
                Some('*') => {
                    chars.next();
                    let mut prev = '\0';
                    for n in chars.by_ref() {
                        if prev == '*' && n == '/' {
                            break;
                        }
                        prev = n;
                    }
                    continue;
                }
                _ => {}
            }
        }
        out.push(c);
    }
    // 去掉尾随逗号（在字符串之外的 `,` 后紧跟 `}` / `]`）
    let mut cleaned = String::with_capacity(out.len());
    let chars: Vec<char> = out.chars().collect();
    let mut i = 0;
    let mut in_str = false;
    let mut esc = false;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            cleaned.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            cleaned.push(c);
            i += 1;
            continue;
        }
        if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        cleaned.push(c);
        i += 1;
    }
    cleaned
}

fn read_opencode_doc(path: &Path) -> Result<Value, String> {
    let Some(text) = read_text_opt(path)? else {
        return Ok(json!({}));
    };
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(v) => Ok(v),
        Err(_) => serde_json::from_str::<Value>(&strip_jsonc(&text))
            .map_err(|e| format!("解析 {} 失败：{e}", path.display())),
    }
}

// ── Codex / Grok Build（TOML） ─────────────────────────────────────────────

fn json_to_toml_item(value: &Value) -> Option<toml_edit::Item> {
    use toml_edit::{Array, Item, Table};
    match value {
        Value::String(s) => Some(toml_edit::value(s.clone())),
        Value::Bool(b) => Some(toml_edit::value(*b)),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(toml_edit::value(i))
            } else {
                n.as_f64().map(toml_edit::value)
            }
        }
        Value::Array(items) => {
            let mut arr = Array::new();
            for item in items {
                match item {
                    Value::String(s) => arr.push(s.clone()),
                    Value::Bool(b) => arr.push(*b),
                    Value::Number(n) => {
                        if let Some(i) = n.as_i64() {
                            arr.push(i);
                        } else if let Some(f) = n.as_f64() {
                            arr.push(f);
                        }
                    }
                    _ => return None,
                }
            }
            Some(toml_edit::value(arr))
        }
        Value::Object(map) => {
            let mut table = Table::new();
            for (k, v) in map {
                if let Some(item) = json_to_toml_item(v) {
                    table.insert(k, item);
                }
            }
            Some(Item::Table(table))
        }
        Value::Null => None,
    }
}

fn toml_value_to_json(value: &toml_edit::Value) -> Value {
    match value {
        toml_edit::Value::String(s) => json!(s.value()),
        toml_edit::Value::Integer(i) => json!(*i.value()),
        toml_edit::Value::Float(f) => json!(*f.value()),
        toml_edit::Value::Boolean(b) => json!(*b.value()),
        toml_edit::Value::Datetime(d) => json!(d.value().to_string()),
        toml_edit::Value::Array(arr) => Value::Array(arr.iter().map(toml_value_to_json).collect()),
        toml_edit::Value::InlineTable(t) => Value::Object(
            t.iter()
                .map(|(k, v)| (k.to_string(), toml_value_to_json(v)))
                .collect(),
        ),
    }
}

fn toml_item_to_json(item: &toml_edit::Item) -> Option<Value> {
    match item {
        toml_edit::Item::Value(v) => Some(toml_value_to_json(v)),
        toml_edit::Item::Table(t) => Some(Value::Object(
            t.iter()
                .filter_map(|(k, it)| toml_item_to_json(it).map(|v| (k.to_string(), v)))
                .collect(),
        )),
        _ => None,
    }
}

/// `[mcp_servers]` 里的一个 TOML 表 → 统一规范。
fn from_toml_spec(entry: &Value) -> Value {
    let mut spec = entry.clone();
    if let Some(obj) = spec.as_object_mut() {
        let looks_http = obj
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(|u| !u.trim().is_empty());
        let kind = obj
            .get("type")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| if looks_http { "http".into() } else { "stdio".into() });
        if kind != "stdio" {
            if let Some(h) = obj.remove("http_headers") {
                obj.entry("headers".to_string()).or_insert(h);
            }
        }
        obj.insert("type".into(), json!(kind));
    }
    spec
}

/// 统一规范 → `[mcp_servers.<id>]` 表。`grok = true` 时远程头写 `headers`（不写 `http_headers`）。
/// 永不写出 `type`（Codex 0.158+ 会把未知字段告警）。
fn to_toml_table(spec: &Value, grok: bool) -> Result<toml_edit::Table, String> {
    use toml_edit::{Item, Table};
    let obj = spec.as_object().ok_or("MCP 服务器连接定义必须为 JSON 对象")?;
    let kind = spec_transport_type(spec);
    let mut t = Table::new();
    let skipped: &[&str] = match kind {
        "stdio" => &[
            "type", "command", "args", "env", "cwd", "url", "headers", "http_headers", "enabled",
            "disabled",
        ],
        _ => &[
            "type", "url", "headers", "http_headers", "command", "args", "env", "cwd", "enabled",
            "disabled",
        ],
    };
    match kind {
        "stdio" => {
            let cmd = obj.get("command").and_then(Value::as_str).unwrap_or("");
            t["command"] = toml_edit::value(cmd);
            if let Some(args) = obj.get("args").and_then(Value::as_array) {
                let mut arr = toml_edit::Array::new();
                for a in args {
                    if let Some(s) = a.as_str() {
                        arr.push(s);
                    }
                }
                t["args"] = toml_edit::value(arr);
            }
            if let Some(env_map) = obj.get("env").and_then(Value::as_object) {
                let mut env_tbl = Table::new();
                for (k, v) in env_map {
                    if let Some(s) = v.as_str() {
                        env_tbl[k.as_str()] = toml_edit::value(s);
                    }
                }
                if !env_tbl.is_empty() {
                    t["env"] = Item::Table(env_tbl);
                }
            }
            if let Some(cwd) = obj.get("cwd").and_then(Value::as_str) {
                if !cwd.trim().is_empty() {
                    t["cwd"] = toml_edit::value(cwd);
                }
            }
        }
        "http" | "sse" => {
            let url = obj.get("url").and_then(Value::as_str).unwrap_or("");
            t["url"] = toml_edit::value(url);
            if let Some(headers) = obj.get("headers").and_then(Value::as_object) {
                let mut h_tbl = Table::new();
                for (k, v) in headers {
                    if let Some(s) = v.as_str() {
                        h_tbl[k.as_str()] = toml_edit::value(s);
                    }
                }
                if !h_tbl.is_empty() {
                    let key = if grok { "headers" } else { "http_headers" };
                    t[key] = Item::Table(h_tbl);
                }
            }
        }
        other => return Err(format!("未知 MCP 传输类型：{other}")),
    }
    for (key, value) in obj {
        if skipped.contains(&key.as_str()) {
            continue;
        }
        if let Some(item) = json_to_toml_item(value) {
            t[key.as_str()] = item;
        }
    }
    Ok(t)
}

fn read_toml_mcp_servers(path: &Path) -> Result<BTreeMap<String, Value>, String> {
    let Some(text) = read_text_opt(path)? else {
        return Ok(BTreeMap::new());
    };
    if text.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| format!("解析 {} 失败：{e}", path.display()))?;
    let Some(servers) = doc.get("mcp_servers").and_then(|item| item.as_table_like()) else {
        return Ok(BTreeMap::new());
    };
    let mut out = BTreeMap::new();
    for (id, item) in servers.iter() {
        if let Some(value) = toml_item_to_json(item) {
            if value.is_object() {
                out.insert(id.to_string(), from_toml_spec(&value));
            }
        }
    }
    Ok(out)
}

fn write_toml_mcp_server(path: &Path, id: &str, spec: Option<&Value>, grok: bool) -> Result<(), String> {
    let text = read_text_opt(path)?.unwrap_or_default();
    if spec.is_none() && text.trim().is_empty() {
        return Ok(());
    }
    let mut doc = if text.trim().is_empty() {
        toml_edit::DocumentMut::new()
    } else {
        text.parse::<toml_edit::DocumentMut>()
            .map_err(|e| format!("解析 {} 失败：{e}", path.display()))?
    };
    let needs_reset = doc
        .get("mcp_servers")
        .map(|item| item.as_table_like().is_none())
        .unwrap_or(true);
    if needs_reset {
        doc["mcp_servers"] = toml_edit::table();
    }
    let servers = doc
        .get_mut("mcp_servers")
        .and_then(|item| item.as_table_like_mut())
        .ok_or_else(|| format!("{} 的 mcp_servers 不是表", path.display()))?;
    match spec {
        Some(spec) => {
            let table = to_toml_table(spec, grok)?;
            servers.insert(id, toml_edit::Item::Table(table));
        }
        None => {
            servers.remove(id);
        }
    }
    write_text(path, &doc.to_string())
}

// ── Copilot ─────────────────────────────────────────────────────────────────

fn read_copilot_options() -> Map<String, Value> {
    let path = copilot_options_path();
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default(),
        Err(_) => Map::new(),
    }
}

fn write_copilot_options(options: &Map<String, Value>) -> Result<(), String> {
    write_json_doc(&copilot_options_path(), &Value::Object(options.clone()))
}

fn from_copilot_spec(entry: &Value) -> Value {
    let mut spec = unified_std(entry);
    if let Some(obj) = spec.as_object_mut() {
        if obj.get("type").and_then(Value::as_str) == Some("local") {
            obj.insert("type".into(), json!("stdio"));
        }
    }
    spec
}

fn to_copilot_spec(spec: &Value, options: Option<&Value>) -> Value {
    let mut native = native_std(spec);
    if let Some(obj) = native.as_object_mut() {
        if spec_transport_type(spec) == "stdio" {
            obj.insert("type".into(), json!("local"));
        }
        if let Some(opts) = options.and_then(Value::as_object) {
            for (k, v) in opts {
                obj.insert(k.clone(), v.clone());
            }
        }
        if !obj.contains_key("tools") {
            obj.insert("tools".into(), json!(["*"]));
        }
    }
    native
}

// ── Pi / Oh My Pi ───────────────────────────────────────────────────────────

const PI_TRANSPORT_FIELDS: [&str; 7] = ["command", "args", "env", "cwd", "url", "headers", "type"];

fn read_pi_doc(path: &Path) -> Result<Value, String> {
    let doc = read_json_doc(path)?;
    if doc.get("mcpServers").is_some_and(|v| !v.is_object()) {
        return Err("Pi MCP 的 mcpServers 必须是对象".into());
    }
    Ok(doc)
}

fn list_contains(doc: &Value, key: &str, id: &str) -> bool {
    doc.get(key)
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|v| v.as_str() == Some(id)))
}

fn update_list(doc: &mut Value, field: &str, id: &str, include: bool) -> Result<(), String> {
    if doc.get(field).is_none() && !include {
        return Ok(());
    }
    let root = doc.as_object_mut().unwrap();
    let list = root
        .entry(field)
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| format!("Pi MCP 的 {field} 必须是数组"))?;
    list.retain(|value| value.as_str() != Some(id));
    if include {
        list.push(json!(id));
    }
    Ok(())
}

fn pi_entry_enabled(doc: &Value, id: &str, entry: &Value) -> bool {
    if list_contains(doc, "disabledServers", id) {
        return false;
    }
    if list_contains(doc, "enabledServers", id) {
        return true;
    }
    !matches!(entry.get("enabled"), Some(Value::Bool(false)))
}

fn read_pi_servers(path: &Path) -> Result<BTreeMap<String, (Value, bool)>, String> {
    let doc = read_pi_doc(path)?;
    let mut out = BTreeMap::new();
    if let Some(servers) = doc.get("mcpServers").and_then(Value::as_object) {
        for (id, entry) in servers {
            if !entry.is_object() {
                continue;
            }
            let enabled = pi_entry_enabled(&doc, id, entry);
            let spec = unified_std(entry);
            out.insert(id.clone(), (spec, enabled));
        }
    }
    Ok(out)
}

fn write_pi_server(path: &Path, id: &str, spec: Option<&Value>, enabled: bool) -> Result<(), String> {
    let mut doc = read_pi_doc(path)?;
    if !doc.is_object() {
        doc = json!({});
    }
    {
        let root = doc.as_object_mut().unwrap();
        if !root.get("mcpServers").is_some_and(Value::is_object) {
            root.insert("mcpServers".into(), json!({}));
        }
    }
    let servers = doc.get_mut("mcpServers").and_then(Value::as_object_mut).unwrap();
    match spec {
        Some(spec) => {
            validate_server_spec(spec)?;
            let native = native_std(spec);
            let mut merged = servers.get(id).cloned().unwrap_or_else(|| json!({}));
            let entry = merged
                .as_object_mut()
                .ok_or_else(|| "Pi MCP 条目必须是对象".to_string())?;
            for field in PI_TRANSPORT_FIELDS {
                entry.remove(field);
            }
            if let Some(obj) = native.as_object() {
                for (k, v) in obj {
                    if PI_TRANSPORT_FIELDS.contains(&k.as_str()) {
                        entry.insert(k.clone(), v.clone());
                    }
                }
            }
            entry.insert("enabled".into(), json!(enabled));
            servers.insert(id.to_string(), merged);
            update_list(&mut doc, "disabledServers", id, !enabled)?;
            update_list(&mut doc, "enabledServers", id, false)?;
        }
        None => {
            servers.remove(id);
            update_list(&mut doc, "disabledServers", id, false)?;
            update_list(&mut doc, "enabledServers", id, false)?;
        }
    }
    write_json_doc(path, &doc)
}

// ── Hermes（YAML：<hermes>/config.yaml · mcp_servers） ──────────────────────

const HERMES_EXTRA_FIELDS: [&str; 7] = [
    "enabled",
    "timeout",
    "connect_timeout",
    "tools",
    "sampling",
    "roots",
    "auth",
];

fn read_hermes_doc(path: &Path) -> Result<serde_yaml::Value, String> {
    let Some(text) = read_text_opt(path)? else {
        return Ok(serde_yaml::Value::Mapping(serde_yaml::Mapping::new()));
    };
    if text.trim().is_empty() {
        return Ok(serde_yaml::Value::Mapping(serde_yaml::Mapping::new()));
    }
    let value: serde_yaml::Value =
        serde_yaml::from_str(&text).map_err(|e| format!("解析 {} 失败：{e}", path.display()))?;
    if value.is_null() {
        return Ok(serde_yaml::Value::Mapping(serde_yaml::Mapping::new()));
    }
    if !value.is_mapping() {
        return Err(format!("{} 顶层必须是 YAML 映射", path.display()));
    }
    Ok(value)
}

fn hermes_yaml_to_json(value: &serde_yaml::Value) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| format!("转换 Hermes YAML 失败：{e}"))
}

fn hermes_yaml_entry_to_spec(id: &str, entry: &serde_yaml::Value) -> Result<Value, String> {
    let value = hermes_yaml_to_json(entry)?;
    let obj = value
        .as_object()
        .ok_or_else(|| format!("Hermes MCP 条目 '{id}' 必须为对象"))?;
    let mut out = Map::new();
    if obj.contains_key("command") {
        out.insert("type".into(), json!("stdio"));
        if let Some(command) = obj.get("command") {
            out.insert("command".into(), command.clone());
        }
        if let Some(args) = obj.get("args").filter(|a| a.as_array().is_some_and(|a| !a.is_empty())) {
            out.insert("args".into(), args.clone());
        }
        if let Some(env_map) = obj.get("env").filter(|e| e.as_object().is_some_and(|e| !e.is_empty())) {
            out.insert("env".into(), env_map.clone());
        }
    } else if obj.contains_key("url") {
        let typ = if obj.get("transport").and_then(Value::as_str) == Some("sse") {
            "sse"
        } else {
            "http"
        };
        out.insert("type".into(), json!(typ));
        if let Some(url) = obj.get("url") {
            out.insert("url".into(), url.clone());
        }
        if let Some(headers) = obj.get("headers").filter(|h| h.as_object().is_some_and(|h| !h.is_empty())) {
            out.insert("headers".into(), headers.clone());
        }
    } else {
        return Err(format!("Hermes MCP 服务器 '{id}' 缺少 command / url 字段"));
    }
    Ok(Value::Object(out))
}

fn hermes_native_core(spec: &Value) -> Result<Value, String> {
    let obj = spec.as_object().ok_or("MCP spec 必须为 JSON 对象")?;
    let mut out = Map::new();
    match spec_transport_type(spec) {
        "stdio" => {
            if let Some(command) = obj.get("command") {
                out.insert("command".into(), command.clone());
            }
            if let Some(args) = obj.get("args").filter(|a| a.as_array().is_some_and(|a| !a.is_empty())) {
                out.insert("args".into(), args.clone());
            }
            if let Some(env_map) = obj.get("env").filter(|e| e.as_object().is_some_and(|e| !e.is_empty())) {
                out.insert("env".into(), env_map.clone());
            }
        }
        "sse" | "http" => {
            if let Some(url) = obj.get("url") {
                out.insert("url".into(), url.clone());
            }
            if let Some(headers) = obj.get("headers").filter(|h| h.as_object().is_some_and(|h| !h.is_empty())) {
                out.insert("headers".into(), headers.clone());
            }
        }
        other => return Err(format!("未知 MCP 传输类型：{other}")),
    }
    out.insert("enabled".into(), json!(true));
    Ok(Value::Object(out))
}

/// 合并写：保留 Hermes 原生字段（timeout / tools / auth 等）；sse 且原条目带 `transport: sse` 时保留之。
fn hermes_merge(existing: Option<&Value>, hermes_spec: &Value, server_spec: &Value) -> Value {
    let mut out = Map::new();
    if let Some(obj) = existing.and_then(Value::as_object) {
        for field in HERMES_EXTRA_FIELDS {
            if let Some(v) = obj.get(field) {
                out.insert(field.to_string(), v.clone());
            }
        }
    }
    if let Some(obj) = hermes_spec.as_object() {
        for (k, v) in obj {
            if HERMES_EXTRA_FIELDS.contains(&k.as_str()) && out.contains_key(k) {
                continue;
            }
            out.insert(k.clone(), v.clone());
        }
    }
    if spec_transport_type(server_spec) == "sse"
        && existing.and_then(|e| e.get("transport")).and_then(Value::as_str) == Some("sse")
    {
        out.insert("transport".into(), json!("sse"));
    }
    Value::Object(out)
}

fn hermes_servers_map(doc: &serde_yaml::Value) -> serde_yaml::Mapping {
    doc.get("mcp_servers")
        .and_then(|v| v.as_mapping())
        .cloned()
        .unwrap_or_default()
}

/// 只替换顶层 `mcp_servers:` 块（其余内容逐字保留；块不存在时追加）。
fn splice_hermes_section(text: &str, servers: &serde_yaml::Mapping) -> Result<String, String> {
    let mut doc = serde_yaml::Mapping::new();
    doc.insert(
        serde_yaml::Value::String("mcp_servers".into()),
        serde_yaml::Value::Mapping(servers.clone()),
    );
    let section = serde_yaml::to_string(&serde_yaml::Value::Mapping(doc))
        .map_err(|e| format!("序列化 Hermes mcp_servers 失败：{e}"))?;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut start: Option<usize> = None;
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with("mcp_servers:") {
            start = Some(i);
            break;
        }
    }
    let Some(start) = start else {
        let mut next = text.to_string();
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        if !next.is_empty() && !next.ends_with("\n\n") {
            next.push('\n');
        }
        next.push_str(&section);
        return Ok(next);
    };
    let mut end = lines.len();
    for (i, line) in lines.iter().enumerate().skip(start + 1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') || trimmed == "-" || line.starts_with("- ") {
            continue;
        }
        end = i;
        break;
    }
    let mut out = String::new();
    for line in &lines[..start] {
        out.push_str(line);
    }
    out.push_str(&section);
    for line in &lines[end..] {
        out.push_str(line);
    }
    Ok(out)
}

fn read_hermes_servers() -> Result<BTreeMap<String, (Value, bool)>, String> {
    let path = hermes_config_path();
    let doc = read_hermes_doc(&path)?;
    let servers = hermes_servers_map(&doc);
    let mut out = BTreeMap::new();
    for (k, v) in servers {
        let Some(id) = k.as_str() else { continue };
        let Ok(spec) = hermes_yaml_entry_to_spec(id, &v) else { continue };
        let enabled = v
            .get("enabled")
            .and_then(|e| e.as_bool())
            .unwrap_or(true);
        out.insert(id.to_string(), (spec, enabled));
    }
    Ok(out)
}

fn write_hermes_server(id: &str, spec: Option<&Value>) -> Result<(), String> {
    if let Some(s) = spec {
        validate_server_spec(s)?;
    }
    let path = hermes_config_path();
    let text = read_text_opt(&path)?.unwrap_or_default();
    let doc = read_hermes_doc(&path)?;
    let mut servers = hermes_servers_map(&doc);
    let key = serde_yaml::Value::String(id.to_string());
    match spec {
        Some(s) => {
            let native = hermes_native_core(s)?;
            let existing_json = match servers.get(&key) {
                Some(v) => Some(hermes_yaml_to_json(v)?),
                None => None,
            };
            let merged = hermes_merge(existing_json.as_ref(), &native, s);
            let yaml = serde_yaml::to_value(&merged)
                .map_err(|e| format!("转换 Hermes MCP 条目失败：{e}"))?;
            servers.insert(key, yaml);
        }
        None => {
            if servers.remove(&key).is_none() {
                return Ok(());
            }
        }
    }
    let next = splice_hermes_section(&text, &servers)?;
    write_text(&path, &next)
}

// ── WorkBuddy（~/.workbuddy/mcp.json · 合并写） ─────────────────────────────

const WORKBUDDY_TRANSPORT_FIELDS: [&str; 7] =
    ["type", "command", "args", "env", "cwd", "url", "headers"];

fn is_workbuddy_connector(entry: &Value) -> bool {
    entry.get("managedBy").and_then(Value::as_str) == Some("connector")
}

fn workbuddy_transport_spec(entry: &Value) -> Value {
    let mut spec = entry.clone();
    if let Some(obj) = spec.as_object_mut() {
        obj.remove("disabled");
        match obj.get("type").and_then(Value::as_str) {
            Some("streamable-http" | "streamableHttp" | "remote") => {
                obj.insert("type".into(), json!("http"));
            }
            Some(_) => {}
            None if obj.contains_key("command") => {
                obj.insert("type".into(), json!("stdio"));
            }
            None if obj.contains_key("url") => {
                obj.insert("type".into(), json!("http"));
            }
            None => {}
        }
        obj.retain(|k, _| WORKBUDDY_TRANSPORT_FIELDS.contains(&k.as_str()));
    }
    spec
}

fn read_workbuddy_servers() -> Result<BTreeMap<String, (Value, bool)>, String> {
    let doc = read_json_doc(&workbuddy_mcp_path())?;
    let mut out = BTreeMap::new();
    if let Some(map) = doc.get("mcpServers").and_then(Value::as_object) {
        for (id, entry) in map {
            if !entry.is_object() || is_workbuddy_connector(entry) {
                continue;
            }
            let enabled = entry.get("disabled").and_then(Value::as_bool) != Some(true);
            out.insert(id.clone(), (workbuddy_transport_spec(entry), enabled));
        }
    }
    Ok(out)
}

fn write_workbuddy_server(path: &Path, id: &str, spec: Option<&Value>) -> Result<(), String> {
    if let Some(s) = spec {
        validate_server_spec(s)?;
    }
    let mut doc = read_json_doc(path)?;
    if !doc.is_object() {
        doc = json!({});
    }
    let root = doc.as_object_mut().unwrap();
    let present = root
        .get("mcpServers")
        .and_then(|m| m.get(id))
        .is_some();
    if spec.is_none() && !present {
        return Ok(());
    }
    if !root.get("mcpServers").is_some_and(Value::is_object) {
        root.insert("mcpServers".into(), json!({}));
    }
    let servers = root.get_mut("mcpServers").and_then(Value::as_object_mut).unwrap();
    if servers.get(id).is_some_and(is_workbuddy_connector) {
        return Err(format!("WorkBuddy MCP 服务器 '{id}' 由 WorkBuddy connector 管理，不能在外部改写"));
    }
    match spec {
        Some(s) => {
            let mut native = native_std(s);
            if let Some(obj) = native.as_object_mut() {
                if obj.get("type").and_then(Value::as_str) == Some("streamable-http") {
                    obj.insert("type".into(), json!("http"));
                }
            }
            let mut merged = servers.get(id).cloned().unwrap_or_else(|| json!({}));
            let object = merged
                .as_object_mut()
                .ok_or_else(|| format!("WorkBuddy MCP 条目 '{id}' 必须为对象"))?;
            for field in WORKBUDDY_TRANSPORT_FIELDS {
                object.remove(field);
            }
            object.remove("disabled");
            object.extend(native.as_object().cloned().unwrap_or_default());
            servers.insert(id.to_string(), merged);
        }
        None => {
            servers.remove(id);
        }
    }
    write_json_doc(path, &doc)
}

// ── Qoder CLI（settings.json · 合并写） ─────────────────────────────────────

const QODER_TRANSPORT_FIELDS: [&str; 8] = [
    "command",
    "args",
    "env",
    "url",
    "headers",
    "type",
    "transport",
    "cwd",
];

fn qoder_unified_spec(entry: &Value) -> Value {
    let mut spec = entry.clone();
    if let Some(obj) = spec.as_object_mut() {
        obj.remove("disabled");
        if let Some(transport) = obj.remove("transport") {
            obj.insert("type".into(), transport);
        }
        if obj.get("type").and_then(Value::as_str) == Some("streamable-http")
            || (obj.get("type").is_none() && obj.get("url").is_some())
        {
            obj.insert("type".into(), json!("http"));
        } else if obj.get("type").is_none() && obj.get("command").is_some() {
            obj.insert("type".into(), json!("stdio"));
        }
        obj.retain(|k, _| QODER_TRANSPORT_FIELDS.contains(&k.as_str()));
    }
    spec
}

fn read_qoder_servers() -> Result<BTreeMap<String, (Value, bool)>, String> {
    let doc = read_opencode_doc(&qoder_settings_path())?;
    let mut out = BTreeMap::new();
    if let Some(map) = doc.get("mcpServers").and_then(Value::as_object) {
        for (id, entry) in map {
            if !entry.is_object() {
                continue;
            }
            let enabled = entry
                .get("disabled")
                .and_then(Value::as_bool)
                .map(|d| !d)
                .unwrap_or(true);
            out.insert(id.clone(), (qoder_unified_spec(entry), enabled));
        }
    }
    Ok(out)
}

fn write_qoder_server(path: &Path, id: &str, spec: Option<&Value>) -> Result<(), String> {
    if let Some(s) = spec {
        validate_server_spec(s)?;
    }
    let mut doc = read_opencode_doc(path)?;
    if !doc.is_object() {
        doc = json!({});
    }
    let root = doc.as_object_mut().unwrap();
    if !root.get("mcpServers").is_some_and(Value::is_object) {
        root.insert("mcpServers".into(), json!({}));
    }
    let servers = root.get_mut("mcpServers").and_then(Value::as_object_mut).unwrap();
    match spec {
        Some(s) => {
            let native = native_std(s);
            let mut merged = servers.get(id).cloned().unwrap_or_else(|| json!({}));
            let object = merged
                .as_object_mut()
                .ok_or_else(|| format!("Qoder MCP 条目 '{id}' 必须为对象"))?;
            for field in QODER_TRANSPORT_FIELDS {
                if field == "cwd" && native.get("type").and_then(Value::as_str) == Some("stdio") && native.get("cwd").is_none() {
                    continue;
                }
                object.remove(field);
            }
            object.extend(native.as_object().cloned().unwrap_or_default());
            servers.insert(id.to_string(), merged);
        }
        None => {
            servers.remove(id);
        }
    }
    write_json_doc(path, &doc)
}

// ── DeepSeek Harness（profiles/<name>/cordis.patch.yml） ────────────────────

fn dsh_parse_profile(text: &str) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Ok(json!([]));
    }
    let parsed = super::agent_wiring::dsh::parse_root_seq(text)?;
    match parsed {
        Value::Array(_) => Ok(parsed),
        Value::Null => Ok(json!([])),
        _ => Err("DeepSeek Harness profile 补丁顶层必须是 YAML 序列".into()),
    }
}

fn dsh_emit_profile(doc: &Value) -> String {
    let empty = Vec::new();
    let arr = doc.as_array().unwrap_or(&empty);
    if arr.is_empty() {
        "[]\n".to_string()
    } else {
        super::agent_wiring::dsh::emit_root_seq(arr)
    }
}

/// 补丁序列里所有插件条目：顶层条目 + 各 `insert` 数组里的条目（扁平迭代）。
fn dsh_plugin_entries(doc: &Value) -> Vec<&Value> {
    let mut out = Vec::new();
    if let Some(arr) = doc.as_array() {
        for item in arr {
            out.push(item);
            if let Some(inserts) = item.get("insert").and_then(Value::as_array) {
                for entry in inserts {
                    out.push(entry);
                }
            }
        }
    }
    out
}

fn dsh_entry_server_id(entry: &Value) -> Option<&str> {
    if entry.get("name").and_then(Value::as_str) != Some(DSH_MCP_PLUGIN) {
        return None;
    }
    entry
        .get("config")
        .and_then(|c| c.get("serverName"))
        .and_then(Value::as_str)
}

fn dsh_config_to_spec(cfg: &Value) -> Option<Value> {
    let obj = cfg.as_object()?;
    let transport = obj
        .get("transport")
        .and_then(Value::as_str)
        .unwrap_or(if obj.contains_key("url") { "streamable-http" } else { "stdio" });
    let typ = match transport {
        "stdio" => "stdio",
        "streamable-http" | "streamable_http" | "http" => "http",
        _ => return None,
    };
    let mut out = Map::new();
    out.insert("type".into(), json!(typ));
    for field in ["command", "args", "env", "cwd", "url", "headers"] {
        if let Some(v) = obj.get(field).filter(|v| !v.is_null()) {
            if field == "args" && v.as_array().is_some_and(|a| a.is_empty()) {
                continue;
            }
            if (field == "env" || field == "headers") && v.as_object().is_some_and(|m| m.is_empty()) {
                continue;
            }
            out.insert(field.into(), v.clone());
        }
    }
    Some(Value::Object(out))
}

fn dsh_validate_spec(id: &str, spec: &Value) -> Result<(), String> {
    validate_server_spec(spec)?;
    if spec_transport_type(spec) == "sse" {
        return Err("DeepSeek Harness 只支持 stdio 与 Streamable HTTP MCP，请改用 HTTP 端点而不是 SSE".into());
    }
    if id.is_empty()
        || id.len() > 32
        || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("DeepSeek Harness MCP 名称只能包含 1–32 位字母、数字、'-' 或 '_'".into());
    }
    Ok(())
}

fn read_dsh_servers() -> Result<BTreeMap<String, (Value, bool)>, String> {
    let mut out = BTreeMap::new();
    for profile in dsh_profile_names() {
        let path = dsh_profile_path(&profile);
        let Some(text) = read_text_opt(&path)? else { continue };
        let Ok(doc) = dsh_parse_profile(&text) else { continue };
        for entry in dsh_plugin_entries(&doc) {
            let Some(id) = dsh_entry_server_id(entry) else { continue };
            if out.contains_key(id) {
                continue;
            }
            let Some(cfg) = entry.get("config") else { continue };
            let Some(spec) = dsh_config_to_spec(cfg) else { continue };
            let enabled = entry.get("disabled").and_then(Value::as_bool) != Some(true);
            out.insert(id.to_string(), (spec, enabled));
        }
    }
    Ok(out)
}

/// 在补丁序列里定位 MCP 条目，返回 (顶层下标, insert 内下标或 None)。
fn dsh_locate<'a>(doc: &'a Value, id: &str) -> Option<(usize, Option<usize>, &'a Value)> {
    let arr = doc.as_array()?;
    for (i, item) in arr.iter().enumerate() {
        if dsh_entry_server_id(item) == Some(id) {
            return Some((i, None, item));
        }
        if let Some(inserts) = item.get("insert").and_then(Value::as_array) {
            for (j, entry) in inserts.iter().enumerate() {
                if dsh_entry_server_id(entry) == Some(id) {
                    return Some((i, Some(j), entry));
                }
            }
        }
    }
    None
}

fn write_dsh_server(id: &str, spec: Option<&Value>) -> Result<(), String> {
    if let Some(s) = spec {
        dsh_validate_spec(id, s)?;
    }
    let profiles = dsh_profile_names();
    // 1) 读取全部目标 profile，并确认同名条目在各 profile 里一致。
    let mut docs: Vec<(PathBuf, String, Value)> = Vec::new();
    for profile in &profiles {
        let path = dsh_profile_path(profile);
        let text = read_text_opt(&path)?.unwrap_or_default();
        let doc = dsh_parse_profile(&text)
            .map_err(|e| format!("解析 {} 失败：{e}", path.display()))?;
        docs.push((path, text, doc));
    }
    let mut source: Option<&Value> = None;
    let mut source_profile = String::new();
    for (profile, (_, _, doc)) in profiles.iter().zip(docs.iter()) {
        if let Some((_, _, entry)) = dsh_locate(doc, id) {
            match source {
                Some(first) if first != entry => {
                    return Err(format!(
                        "MCP 服务器 '{id}' 在 profile '{source_profile}' 与 '{profile}' 里的配置不同；请先在 DeepSeek Harness 里改成一致，或手动编辑 profiles/{profile}/cordis.patch.yml"
                    ));
                }
                None => {
                    source = Some(entry);
                    source_profile = profile.clone();
                }
                _ => {}
            }
        }
    }
    // 2) 逐 profile 改写（先全部算好，任一失败都不落盘）。
    let mut outputs: Vec<(PathBuf, String, String)> = Vec::new();
    for (path, text, mut doc) in docs {
        let before = doc.clone();
        let Some(arr) = doc.as_array_mut() else {
            return Err("DeepSeek Harness profile 补丁顶层必须是 YAML 序列".into());
        };
        let location: Option<(usize, Option<usize>)> = dsh_locate(&Value::Array(arr.clone()), id)
            .map(|(i, j, _)| (i, j));
        match (spec, location) {
            (Some(s), loc) => {
                let existing = loc.map(|(i, j)| match j {
                    Some(j) => arr[i]["insert"][j].clone(),
                    None => arr[i].clone(),
                });
                let plugin_id = existing
                    .as_ref()
                    .and_then(|e| e.get("id"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("buddy-switch-mcp-{id}"));
                if existing.is_some()
                    && existing
                        .as_ref()
                        .and_then(|e| e.get("id"))
                        .and_then(Value::as_str)
                        .is_none()
                {
                    return Err("这个原生 MCP 条目缺少 id，请先在 DeepSeek Harness 里补上 id 再编辑".into());
                }
                // 插件 id 冲突检查（其它条目占用了同一 id）
                let mut other_matches = 0usize;
                for (i, item) in arr.iter().enumerate() {
                    if loc != Some((i, None))
                        && item.get("id").and_then(Value::as_str) == Some(plugin_id.as_str())
                    {
                        other_matches += 1;
                    }
                    if let Some(inserts) = item.get("insert").and_then(Value::as_array) {
                        for (j, entry) in inserts.iter().enumerate() {
                            if loc == Some((i, Some(j))) {
                                continue;
                            }
                            if entry.get("id").and_then(Value::as_str) == Some(plugin_id.as_str()) {
                                other_matches += 1;
                            }
                        }
                    }
                }
                if other_matches > 0 {
                    return Err(format!("DeepSeek Harness 插件 id '{plugin_id}' 已被占用"));
                }
                let mut config = existing
                    .as_ref()
                    .and_then(|e| e.get("config"))
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                for field in ["command", "args", "env", "cwd", "url", "headers", "transport"] {
                    config.remove(field);
                }
                for (k, v) in s.as_object().map(|o| o.iter()).into_iter().flatten() {
                    if k != "type" {
                        config.insert(k.clone(), v.clone());
                    }
                }
                config.insert("serverName".into(), json!(id));
                config.insert(
                    "transport".into(),
                    json!(if s.get("url").is_some() { "streamable-http" } else { "stdio" }),
                );
                let entry = json!({
                    "id": plugin_id,
                    "name": DSH_MCP_PLUGIN,
                    "config": Value::Object(config),
                });
                match loc {
                    Some((i, Some(j))) => {
                        if let Some(slot) = arr[i]
                            .get_mut("insert")
                            .and_then(Value::as_array_mut)
                            .and_then(|a| a.get_mut(j))
                        {
                            *slot = entry;
                        }
                    }
                    Some((i, None)) => {
                        arr[i] = entry;
                    }
                    None => {
                        arr.push(json!({ "insert": [entry] }));
                    }
                }
            }
            (None, Some((i, Some(j)))) => {
                let empty = if let Some(inserts) = arr[i].get_mut("insert").and_then(Value::as_array_mut) {
                    inserts.remove(j);
                    inserts.is_empty()
                } else {
                    false
                };
                if empty {
                    arr.remove(i);
                }
            }
            (None, Some((i, None))) => {
                arr.remove(i);
            }
            (None, None) => continue,
        }
        // 该 profile 的文档没有实际变化就不重写：避免把只含注释 / 原始排版的既有文件规范化。
        if doc == before && path.exists() {
            continue;
        }
        let next = dsh_emit_profile(&doc);
        if next != text || !path.exists() {
            outputs.push((path, text, next));
        }
    }
    // 覆盖前保留原字节：同目录 `cordis.patch.yml.bak-<epoch_ms>`（与 dsh 自身的备份命名一致）。
    for (path, text, _) in &outputs {
        if !path.exists() {
            continue;
        }
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("cordis.patch.yml");
        let backup = path.with_file_name(format!("{file_name}.bak-{}", now_ms()));
        fs::write(&backup, text).map_err(|e| format!("备份 {} 失败：{e}", backup.display()))?;
    }
    for (path, _, next) in outputs {
        write_text(&path, &next)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 对外：读 / 写 / 删
// ---------------------------------------------------------------------------

/// 读某客户端原生配置里的全部 MCP 条目（统一规范 + 原生启用态）。
pub fn read_app(app: McpApp) -> Result<BTreeMap<String, (Value, bool)>, String> {
    match app {
        McpApp::Claude => Ok(read_std_servers(&claude_mcp_path())?
            .into_iter()
            .map(|(k, v)| (k, (v, true)))
            .collect()),
        McpApp::Gemini => Ok(read_std_servers(&gemini_settings_path())?
            .into_iter()
            .map(|(k, v)| (k, (v, true)))
            .collect()),
        McpApp::Codex => Ok(read_toml_mcp_servers(&codex_config_path())?
            .into_iter()
            .map(|(k, v)| (k, (v, true)))
            .collect()),
        McpApp::GrokBuild => Ok(read_toml_mcp_servers(&grok_config_path())?
            .into_iter()
            .map(|(k, v)| (k, (v, true)))
            .collect()),
        McpApp::OpenCode => {
            let doc = read_opencode_doc(&opencode_config_path())?;
            let mut out = BTreeMap::new();
            if let Some(map) = doc.get("mcp").and_then(Value::as_object) {
                for (id, entry) in map {
                    if !entry.is_object() {
                        continue;
                    }
                    let enabled = entry.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                    if let Ok(spec) = from_opencode_spec(entry) {
                        out.insert(id.clone(), (spec, enabled));
                    }
                }
            }
            Ok(out)
        }
        McpApp::Agy => {
            let doc = read_json_doc(&agy_mcp_path())?;
            let mut out = BTreeMap::new();
            if let Some(map) = doc.get("mcpServers").and_then(Value::as_object) {
                for (id, entry) in map {
                    if !entry.is_object() {
                        continue;
                    }
                    let enabled = entry.get("disabled").and_then(Value::as_bool) != Some(true);
                    let mut spec = unified_std(entry);
                    if let Some(obj) = spec.as_object_mut() {
                        obj.remove("serverUrl");
                    }
                    if spec.get("url").is_none() && spec.get("command").is_none() {
                        // 无法识别的条目（例如 agy 专属 serverUrl 形态）也照实列出，交给导入校验。
                    }
                    out.insert(id.clone(), (spec, enabled));
                }
            }
            Ok(out)
        }
        McpApp::Copilot => {
            let doc = read_json_doc(&copilot_mcp_path())?;
            let mut out = BTreeMap::new();
            if let Some(map) = doc.get("mcpServers").and_then(Value::as_object) {
                for (id, entry) in map {
                    if entry.is_object() {
                        out.insert(id.clone(), (from_copilot_spec(entry), true));
                    }
                }
            }
            Ok(out)
        }
        McpApp::Kimi => {
            let doc = read_json_doc(&kimi_mcp_path())?;
            Ok(flagged_map(&doc, true))
        }
        McpApp::Mcode => {
            let doc = read_json_doc(&mcode_mcp_path())?;
            Ok(flagged_map(&doc, false))
        }
        McpApp::Zcode => {
            let doc = read_json_doc(&zcode_cli_config_path())?;
            let mut out = BTreeMap::new();
            if let Some(map) = doc
                .get("mcp")
                .and_then(|m| m.get("servers"))
                .and_then(Value::as_object)
            {
                for (id, entry) in map {
                    if entry.is_object() {
                        let (spec, enabled) = unified_flagged_spec(entry, false);
                        out.insert(id.clone(), (spec, enabled));
                    }
                }
            }
            Ok(out)
        }
        McpApp::Codebuddy => Ok(read_std_servers(&codebuddy_config_path())?
            .into_iter()
            .map(|(k, v)| (k, (v, true)))
            .collect()),
        McpApp::Pi => read_pi_servers(&pi_mcp_path()),
        McpApp::Omp => read_pi_servers(&omp_mcp_path()),
        McpApp::Dsh => read_dsh_servers(),
        McpApp::Hermes => read_hermes_servers(),
        McpApp::WorkBuddy => read_workbuddy_servers(),
        McpApp::Qoder => read_qoder_servers(),
    }
}

fn flagged_map(doc: &Value, transport_key: bool) -> BTreeMap<String, (Value, bool)> {
    let mut out = BTreeMap::new();
    if let Some(map) = doc.get("mcpServers").and_then(Value::as_object) {
        for (id, entry) in map {
            if entry.is_object() {
                out.insert(id.clone(), unified_flagged_spec(entry, transport_key));
            }
        }
    }
    out
}

/// 写入（`Some` 启用 / 更新）或停用 / 移除（`None`）一个条目。
pub fn write_app(app: McpApp, id: &str, spec: Option<&Value>) -> Result<(), String> {
    match app {
        McpApp::Claude => {
            if !app_available(app) {
                return Ok(());
            }
            write_std_server(&claude_mcp_path(), id, spec)
        }
        McpApp::Gemini => {
            if !app_available(app) {
                return Ok(());
            }
            write_std_server(&gemini_settings_path(), id, spec)
        }
        McpApp::Codex => {
            if let Some(s) = spec {
                validate_server_spec(s)?;
            }
            write_toml_mcp_server(&codex_config_path(), id, spec, false)
        }
        McpApp::GrokBuild => {
            if !app_available(app) {
                return Ok(());
            }
            if let Some(s) = spec {
                validate_server_spec(s)?;
            }
            write_toml_mcp_server(&grok_config_path(), id, spec, true)
        }
        McpApp::OpenCode => {
            if !app_available(app) {
                return Ok(());
            }
            let path = opencode_config_path();
            let mut doc = read_opencode_doc(&path)?;
            if !doc.is_object() {
                doc = json!({});
            }
            let root = doc.as_object_mut().unwrap();
            if !root.get("mcp").is_some_and(Value::is_object) {
                root.insert("mcp".into(), json!({}));
            }
            let map = root.get_mut("mcp").and_then(Value::as_object_mut).unwrap();
            match spec {
                Some(s) => {
                    validate_server_spec(s)?;
                    let native = to_opencode_spec(s)?;
                    map.insert(id.to_string(), native);
                }
                None => {
                    map.remove(id);
                }
            }
            write_json_doc(&path, &doc)
        }
        McpApp::Agy => {
            let path = agy_mcp_path();
            let mut doc = read_json_doc(&path)?;
            if !doc.is_object() {
                doc = json!({});
            }
            let root = doc.as_object_mut().unwrap();
            if !root.get("mcpServers").is_some_and(Value::is_object) {
                root.insert("mcpServers".into(), json!({}));
            }
            let map = root.get_mut("mcpServers").and_then(Value::as_object_mut).unwrap();
            match spec {
                Some(s) => {
                    validate_server_spec(s)?;
                    if spec_transport_type(s) == "sse" {
                        return Err("Antigravity 只支持 stdio 与 streamable HTTP，不支持 SSE".into());
                    }
                    let mut native = native_std(s);
                    if let Some(obj) = native.as_object_mut() {
                        obj.remove("type");
                        obj.remove("enabled");
                        obj.remove("disabled");
                        obj.insert("disabled".into(), json!(false));
                    }
                    map.insert(id.to_string(), native);
                }
                None => {
                    if let Some(entry) = map.get_mut(id).and_then(Value::as_object_mut) {
                        entry.insert("disabled".into(), json!(true));
                    }
                }
            }
            write_json_doc(&path, &doc)
        }
        McpApp::Copilot => {
            let path = copilot_mcp_path();
            let mut options = read_copilot_options();
            let mut doc = read_json_doc(&path)?;
            if !doc.is_object() {
                doc = json!({});
            }
            let root = doc.as_object_mut().unwrap();
            if !root.get("mcpServers").is_some_and(Value::is_object) {
                root.insert("mcpServers".into(), json!({}));
            }
            let map = root.get_mut("mcpServers").and_then(Value::as_object_mut).unwrap();
            match spec {
                Some(s) => {
                    validate_server_spec(s)?;
                    let saved = options.get(id).cloned();
                    let native = to_copilot_spec(s, saved.as_ref());
                    map.insert(id.to_string(), native);
                    options.remove(id);
                }
                None => {
                    if let Some(entry) = map.remove(id) {
                        // 记下 Copilot 专属选项（tools / timeout），下次启用时还回去。
                        let mut saved = Map::new();
                        for field in ["tools", "timeout"] {
                            if let Some(v) = entry.get(field) {
                                saved.insert(field.to_string(), v.clone());
                            }
                        }
                        if !saved.is_empty() {
                            options.insert(id.to_string(), Value::Object(saved));
                        }
                    }
                }
            }
            write_json_doc(&path, &doc)?;
            write_copilot_options(&options)
        }
        McpApp::Kimi => {
            let path = kimi_mcp_path();
            write_flagged_json(&path, id, spec, true)?;
            Ok(())
        }
        McpApp::Mcode => {
            let path = mcode_mcp_path();
            write_flagged_json(&path, id, spec, false)?;
            Ok(())
        }
        McpApp::Zcode => {
            if !app_available(app) {
                return Ok(());
            }
            let path = zcode_cli_config_path();
            let mut doc = read_json_doc(&path)?;
            if !doc.is_object() {
                doc = json!({});
            }
            {
                let root = doc.as_object_mut().unwrap();
                let mcp = root.entry("mcp").or_insert_with(|| json!({}));
                if !mcp.is_object() {
                    *mcp = json!({});
                }
                let servers = mcp.as_object_mut().unwrap().entry("servers").or_insert_with(|| json!({}));
                if !servers.is_object() {
                    *servers = json!({});
                }
            }
            let servers = doc["mcp"]["servers"].as_object_mut().unwrap();
            match spec {
                Some(s) => {
                    validate_server_spec(s)?;
                    servers.insert(id.to_string(), native_flagged_spec(s, false));
                }
                None => {
                    servers.remove(id);
                }
            }
            write_json_doc(&path, &doc)
        }
        McpApp::Codebuddy => write_std_server(&codebuddy_config_path(), id, spec),
        McpApp::Pi => {
            if !app_available(app) {
                return Ok(());
            }
            write_pi_server(&pi_mcp_path(), id, spec, spec.is_some())
        }
        McpApp::Omp => {
            if !app_available(app) {
                return Ok(());
            }
            write_pi_server(&omp_mcp_path(), id, spec, spec.is_some())
        }
        McpApp::Dsh => write_dsh_server(id, spec),
        McpApp::Hermes => {
            if !app_available(app) && spec.is_none() {
                return Ok(());
            }
            write_hermes_server(id, spec)
        }
        McpApp::WorkBuddy => write_workbuddy_server(&workbuddy_mcp_path(), id, spec),
        McpApp::Qoder => write_qoder_server(&qoder_settings_path(), id, spec),
    }
}

fn write_flagged_json(path: &Path, id: &str, spec: Option<&Value>, transport_key: bool) -> Result<(), String> {
    let mut doc = read_json_doc(path)?;
    if !doc.is_object() {
        doc = json!({});
    }
    let root = doc.as_object_mut().unwrap();
    if !root.get("mcpServers").is_some_and(Value::is_object) {
        root.insert("mcpServers".into(), json!({}));
    }
    let map = root.get_mut("mcpServers").and_then(Value::as_object_mut).unwrap();
    match spec {
        Some(s) => {
            validate_server_spec(s)?;
            map.insert(id.to_string(), native_flagged_spec(s, transport_key));
        }
        None => {
            map.remove(id);
        }
    }
    write_json_doc(path, &doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_accepts_three_transports() {
        assert!(validate_server_spec(&json!({"command": "npx"})).is_ok());
        assert!(validate_server_spec(&json!({"type": "http", "url": "https://x/mcp"})).is_ok());
        assert!(validate_server_spec(&json!({"type": "sse", "url": "https://x/sse"})).is_ok());
        assert!(validate_server_spec(&json!({"type": "stdio"})).is_err());
        assert!(validate_server_spec(&json!({"type": "http"})).is_err());
        assert!(validate_server_spec(&json!("x")).is_err());
    }

    #[test]
    fn opencode_round_trips() {
        let stdio = json!({"type":"stdio","command":"npx","args":["-y","srv"],"env":{"A":"1"}});
        let native = to_opencode_spec(&stdio).unwrap();
        assert_eq!(native["type"], "local");
        assert_eq!(native["command"][0], "npx");
        let back = from_opencode_spec(&native).unwrap();
        assert_eq!(back["type"], "stdio");
        assert_eq!(back["command"], "npx");
        assert_eq!(back["args"][1], "srv");
        assert_eq!(back["env"]["A"], "1");

        let remote = json!({"type":"sse","url":"https://x/sse","headers":{"Authorization":"Bearer t"}});
        let native = to_opencode_spec(&remote).unwrap();
        assert_eq!(native["type"], "remote");
        let back = from_opencode_spec(&native).unwrap();
        assert_eq!(back["type"], "http");
        assert_eq!(back["url"], "https://x/sse");
    }

    #[test]
    fn toml_round_trips_codex_and_grok_headers() {
        let http = json!({"type":"http","url":"https://x/mcp","headers":{"Authorization":"Bearer t"}});
        let codex = to_toml_table(&http, false).unwrap();
        assert!(codex.get("type").is_none());
        assert!(codex.contains_key("http_headers"));
        assert!(!codex.contains_key("headers"));
        let grok = to_toml_table(&http, true).unwrap();
        assert!(grok.contains_key("headers"));
        assert!(!grok.contains_key("http_headers"));

        let mut doc = toml_edit::DocumentMut::new();
        doc["mcp_servers"] = toml_edit::table();
        doc["mcp_servers"]["srv"] = toml_edit::Item::Table(codex);
        let parsed: Value = serde_json::from_str("{invalid").unwrap_or(Value::Null);
        assert!(parsed.is_null());
        let doc_text = doc.to_string();
        let reparsed = doc_text.parse::<toml_edit::DocumentMut>().unwrap();
        let entry = toml_item_to_json(reparsed.get("mcp_servers").unwrap().get("srv").unwrap()).unwrap();
        let spec = from_toml_spec(&entry);
        assert_eq!(spec["type"], "http");
        assert_eq!(spec["headers"]["Authorization"], "Bearer t");
    }

    #[test]
    fn strip_jsonc_removes_comments_and_trailing_commas() {
        let text = r#"{
          // line comment
          "a": "http://x//y", /* block */
          "b": [1, 2,],
        }"#;
        let parsed: Value = serde_json::from_str(&strip_jsonc(text)).unwrap();
        assert_eq!(parsed["a"], "http://x//y");
        assert_eq!(parsed["b"][1], 2);
    }

    /// 回归（真实 desktop profile 形态）：补丁含多行 `descriptionEn`、浮点、引号键与行内注释时，
    /// dsh MCP 读写不再报「无法解析 YAML 键值行」；写回语义保留、写前留备份、文档未变不重写。
    #[test]
    fn dsh_write_survives_multiline_scalar_profile() {
        struct EnvGuard {
            _lock: std::sync::MutexGuard<'static, ()>,
            prev: Option<std::ffi::OsString>,
        }
        impl Drop for EnvGuard {
            fn drop(&mut self) {
                match self.prev.take() {
                    Some(value) => std::env::set_var("DSH_HOME", value),
                    None => std::env::remove_var("DSH_HOME"),
                }
            }
        }
        let lock = super::super::config::env_lock();
        let prev = std::env::var_os("DSH_HOME");
        let home = std::env::temp_dir().join(format!("bs-dsh-mcp-test-{}", now_ms()));
        let _ = fs::remove_dir_all(&home);
        let web_dir = home.join("profiles").join("web");
        let desktop_dir = home.join("profiles").join("desktop");
        fs::create_dir_all(&web_dir).unwrap();
        fs::create_dir_all(&desktop_dir).unwrap();
        let profile_text = "\
# dsh profile patch
- id: llm-pi-ai
  config:
    providers:
      workbuddy:
        displayName: WorkBuddy
        models:
          - id: deep-model
            name: 极致
            descriptionEn: Prioritizes depth and accuracy for complex analysis and
              high-stakes tasks
            creditMultiplier: 0.72
            reasoningEfforts:
              \"off\": none
        quickQuotaMode: off
        name: 'dsh-connect-doubao' # dsh-market
- insert:
    - id: cc-switch-mcp-codegraph
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        command: codegraph
        args:
          - serve
          - --mcp
        serverName: codegraph
        transport: stdio
";
        fs::write(desktop_dir.join("cordis.patch.yml"), profile_text).unwrap();
        fs::write(web_dir.join("cordis.patch.yml"), profile_text).unwrap();
        std::env::set_var("DSH_HOME", &home);
        let _guard = EnvGuard { _lock: lock, prev };

        let servers = read_dsh_servers().expect("多行标量 profile 必须可读");
        assert!(servers.contains_key("codegraph"), "既有 MCP 条目应被识别");

        let spec = json!({
            "type": "stdio",
            "command": "npx",
            "args": ["-y", "artemis-mcp"],
            "env": {"TOKEN": "a b"}
        });
        write_dsh_server("artemis", Some(&spec)).expect("写入 dsh MCP 不得失败");

        for dir in [&desktop_dir, &web_dir] {
            let path = dir.join("cordis.patch.yml");
            let text = fs::read_to_string(&path).unwrap();
            let doc = crate::modules::agent_wiring::dsh::parse_root_seq(&text)
                .expect("写回的 profile 必须可再解析");
            let cfg = &doc[0]["config"]["providers"]["workbuddy"];
            assert_eq!(
                cfg["models"][0]["descriptionEn"],
                json!("Prioritizes depth and accuracy for complex analysis and high-stakes tasks")
            );
            assert_eq!(cfg["models"][0]["creditMultiplier"].as_f64(), Some(0.72));
            assert_eq!(cfg["models"][0]["reasoningEfforts"]["off"], json!("none"));
            assert_eq!(cfg["quickQuotaMode"], json!("off"));
            assert_eq!(cfg["name"], json!("dsh-connect-doubao"));
            assert!(text.contains("buddy-switch-mcp-artemis"), "{text}");
            assert!(text.contains("serverName: artemis"), "{text}");
            let backups = fs::read_dir(dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().starts_with("cordis.patch.yml.bak-"))
                .count();
            assert_eq!(backups, 1, "覆盖前应保留一份原文件备份");
        }
        let after = read_dsh_servers().unwrap();
        assert!(after.contains_key("artemis") && after.contains_key("codegraph"));

        // 同一 spec 再写一次：文档无变化 → 跳过重写、不新增备份。
        let desktop_path = desktop_dir.join("cordis.patch.yml");
        let text_before = fs::read_to_string(&desktop_path).unwrap();
        let backups_before = fs::read_dir(&desktop_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("cordis.patch.yml.bak-"))
            .count();
        write_dsh_server("artemis", Some(&spec)).unwrap();
        assert_eq!(fs::read_to_string(&desktop_path).unwrap(), text_before);
        let backups_after = fs::read_dir(&desktop_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("cordis.patch.yml.bak-"))
            .count();
        assert_eq!(backups_after, backups_before, "无变化不应重写或新增备份");

        drop(_guard);
        let _ = fs::remove_dir_all(&home);
    }
}