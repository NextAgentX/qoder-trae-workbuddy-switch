//! 方向 D · 客户端接入闭环：把「额度」送到用户手里的最后一公里。
//!
//! ## 它做什么
//!
//! 把本网关的端点 / Key / 模型，**外科式**写进首批 4 个 Agent 客户端的官方配置入口：
//!
//! | 目标 id | 客户端 | 配置文件（相对用户主目录） | 格式 | 托管块 |
//! |:--|:--|:--|:--|:--|
//! | `claude-code` | Claude Code | `~/.claude/settings.json` | JSON | 顶层 `env` |
//! | `codex` | Codex CLI | `~/.codex/config.toml` | TOML | 标记块 `[model_providers.buddy-switch]` |
//! | `opencode` | OpenCode | `~/.config/opencode/opencode.jsonc` | JSONC | 顶层 `provider` |
//! | `dsh` | DeepSeek Harness | `~/.dsh/profiles.json` | JSON | 顶层 `profiles` |
//!
//! ## 写操作纪律（红线，逐条对应方向稿 D1 / D2）
//!
//! 1. **预检失败 0 写入**：JSON / JSONC 目标先解析现有文件；解析失败即中止，原文件字节不变。
//! 2. **先备份 → 再写入 → 回读校验 → 失败回滚**：备份落在本工具自己的状态目录
//!    （`<base>/.buddy-switch/agent-wiring/<target>/backups/<iso>/`），不污染客户端目录；
//!    写入后自读一遍校验托管块 == 期望值；任何一步失败都把原字节写回。
//! 3. **只动自己的块 / 字段**：其余键值原样保留；还原（[`restore`]）只剔除本工具托管块。
//! 4. **指纹漂移检测**：[`apply`] 后把托管块的 SHA-256 指纹记进状态记录；[`verify`] 比对当前
//!    文件里的托管块指纹，判 `wired` / `drifted` / `not-wired` / `parse-failed`。
//! 5. **凭据红线**：本模块产出 / 写入的文本不得命中 [`super::backup::CREDENTIAL_KEYS`]
//!    （键名层面；接入写入的是本网关自己的 `sk-uni-…` Key，不落 access_token / refresh_token / jwt 等键）。
//!
//! ## 边界与已知限制
//!
//! - 本模块**不碰**客户端私有协议，只写官方支持的配置入口；不替用户创建 / 吊销网关 Key
//!   （Key 由命令面从既有网关 Key 体系带入，见 D3 后续迭代）。
//! - TOML 目标用 **标记块**（`# >>> buddy-switch` / `# <<< buddy-switch`）圈定托管段，
//!   不做整文件 TOML 解析；块外文本逐字不动。
//! - JSON / JSONC 合并后以 2 空格缩进重排本文件；块外**键值**保留，既有排版缩进属于已知限制
//!   （与 `client_settings` 的字节级扫描器相比，这里是第二档：值级保留）。
//! - 进程守卫（客户端运行中拒写）在本批**未接**：CLI 类目标的进程名判定列入 D2 后续迭代。

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use super::backup::contains_credential_key;
use super::config::{atomic_write, home_dir, utc_iso};
use super::error_code::{AppError, ErrorCode};
use super::process;
use super::runtime_log;

// ---------------------------------------------------------------------------
// 目标规格表
// ---------------------------------------------------------------------------

/// 配置文件格式档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WiringFormat {
    /// 纯 JSON（`settings.json` / `profiles.json`）。
    Json,
    /// 带注释的 JSONC（`opencode.jsonc`）—— 解析前先剥离注释，写入时块外注释属于已知限制。
    Jsonc,
    /// TOML（`config.toml`）—— 用标记块圈定托管段，不做整文件解析。
    Toml,
}

impl WiringFormat {
    /// 协议线字符串（前端 / 报告原样回传，发布后不得改名）。
    pub fn as_str(self) -> &'static str {
        match self {
            WiringFormat::Json => "json",
            WiringFormat::Jsonc => "jsonc",
            WiringFormat::Toml => "toml",
        }
    }
}

/// 一个「可被本工具一键接入」的 Agent 客户端目标。
pub struct AgentTargetSpec {
    /// 稳定标识（命令参数 / 状态目录名 / 错误参数）。**发布后不得改名**。
    pub id: &'static str,
    /// 品牌展示名（英文品牌名，不翻译；前端可再叠 i18n 标签）。
    pub name: &'static str,
    pub format: WiringFormat,
    /// 相对用户主目录的路径段。
    pub path_rel: &'static [&'static str],
    /// 托管块在文件里的顶层键名（JSON / JSONC）或 provider 块名（TOML 仅作展示）。
    pub managed_block: &'static str,
    /// 进程映像名（Windows 带 `.exe`；macOS/Linux 去后缀）。apply 前守卫据此判客户端是否在跑；
    /// 空串表示本目标暂不做进程守卫。
    pub process_image: &'static str,
}

/// 首批 4 个接入目标（冻结接口：id 不得改名）。
pub const TARGETS: &[AgentTargetSpec] = &[
    AgentTargetSpec {
        id: "claude-code",
        name: "Claude Code",
        format: WiringFormat::Json,
        path_rel: &[".claude", "settings.json"],
        managed_block: "env",
        process_image: "claude.exe",
    },
    AgentTargetSpec {
        id: "codex",
        name: "Codex",
        format: WiringFormat::Toml,
        path_rel: &[".codex", "config.toml"],
        managed_block: "model_providers.buddy-switch",
        process_image: "codex.exe",
    },
    AgentTargetSpec {
        id: "opencode",
        name: "opencode",
        format: WiringFormat::Jsonc,
        path_rel: &[".config", "opencode", "opencode.jsonc"],
        managed_block: "provider",
        process_image: "opencode.exe",
    },
    AgentTargetSpec {
        id: "dsh",
        name: "DeepSeek Harness",
        format: WiringFormat::Json,
        path_rel: &[".dsh", "profiles.json"],
        managed_block: "profiles",
        process_image: "dsh.exe",
    },
];

/// 按 id 取目标规格；未知 id 返回带码错误。
pub fn spec_by_id(id: &str) -> Result<&'static AgentTargetSpec, String> {
    TARGETS.iter().find(|spec| spec.id == id).ok_or_else(|| {
        AppError::new(
            ErrorCode::AgentWiringTargetUnknown,
            format!("未知的接入目标：{id}"),
        )
        .with("target", id)
        .to_wire()
    })
}

#[cfg(test)]
thread_local! {
    /// 测试接缝：`Some(v)` 覆盖「进程是否在跑」探测；`None` 走真实探测。
    /// 仅测试编译下存在，生产路径不读取该开关。
    static GUARD_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_client_running_override(v: Option<bool>) {
    GUARD_OVERRIDE.with(|o| o.set(v));
}

/// apply 前守卫：目标客户端进程是否在运行（映像名空串 ⇒ 不做进程守卫）。
///
/// 口径与 `process::is_image_running` 同源：探测失败保守视为在跑（fail-closed）。
fn client_running(spec: &AgentTargetSpec) -> bool {
    #[cfg(test)]
    if let Some(v) = GUARD_OVERRIDE.with(|o| o.get()) {
        return v;
    }
    !spec.process_image.is_empty() && process::is_image_running(spec.process_image)
}

/// 写入前拦截：客户端仍在运行 ⇒ 带 `client_running` 码中止，0 写入。
fn guard_client_not_running(spec: &AgentTargetSpec) -> Result<(), String> {
    if client_running(spec) {
        return Err(AppError::new(
            ErrorCode::AgentWiringClientRunning,
            format!("客户端 {} 仍在运行，请先退出后再接入", spec.name),
        )
        .with("target", spec.id)
        .with("process", spec.process_image)
        .to_wire());
    }
    Ok(())
}

/// 接入所需的期望值（端点 / Key / 模型）。
#[derive(Debug, Clone)]
pub struct WiringDesired {
    /// OpenAI 兼容 base（**含 `/v1`**）。
    pub base_url: String,
    /// 网关根地址（去掉 `/v1`）—— Anthropic 系客户端自己拼端点。
    pub root_url: String,
    /// 本网关 Key（`sk-uni-…`）。
    pub key: String,
    /// 示例 / 默认模型名。
    pub model: String,
}

// ---------------------------------------------------------------------------
// 路径与状态目录
// ---------------------------------------------------------------------------

/// 解析目标配置文件的绝对路径。`base` 为用户主目录覆写（测试隔离用）；`None` 回落真实 home。
fn config_path(spec: &AgentTargetSpec, base: Option<&Path>) -> PathBuf {
    let home = base.map(PathBuf::from).unwrap_or_else(home_dir);
    home.join(PathBuf::from_iter(spec.path_rel.iter().copied()))
}

/// 本工具自己的接线状态目录（指纹 / 备份），与客户端配置文件分开。
fn state_dir(spec: &AgentTargetSpec, base: Option<&Path>) -> PathBuf {
    let home = base.map(PathBuf::from).unwrap_or_else(home_dir);
    home.join(".buddy-switch")
        .join("agent-wiring")
        .join(spec.id)
}

fn backups_dir(spec: &AgentTargetSpec, base: Option<&Path>) -> PathBuf {
    state_dir(spec, base).join("backups")
}

fn state_record_path(spec: &AgentTargetSpec, base: Option<&Path>) -> PathBuf {
    state_dir(spec, base).join("state.json")
}

// ---------------------------------------------------------------------------
// 托管块取值 / 指纹
// ---------------------------------------------------------------------------

/// 各目标托管块的期望值（canonical JSON，用于指纹与回读校验）。
fn managed_value(spec: &AgentTargetSpec, desired: &WiringDesired) -> Value {
    match spec.id {
        "claude-code" => json!({
            "ANTHROPIC_BASE_URL": desired.root_url,
            "ANTHROPIC_AUTH_TOKEN": desired.key,
            "ANTHROPIC_MODEL": desired.model,
        }),
        "codex" => json!({
            "base_url": desired.base_url,
            "env_key": "BUDDY_SWITCH_KEY",
            "wire_api": "chat",
        }),
        "opencode" => json!({
            "buddy-switch": {
                "baseURL": desired.base_url,
                "apiKey": desired.key,
                "model": desired.model,
            }
        }),
        "dsh" => json!({
            "buddy-switch": {
                "base_url": desired.base_url,
                "api_key": desired.key,
                "model": desired.model,
            }
        }),
        _ => Value::Object(Map::new()),
    }
}

/// 托管块内容的 canonical 指纹（SHA-256 hex）。
fn fingerprint_of(value: &Value) -> String {
    let canonical = serde_json::to_string(value).unwrap_or_default();
    let digest = Sha256::digest(canonical.as_bytes());
    hex_encode(&digest)
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 深合并：把 `overrides` 合进 `base`（嵌套对象递归；其余类型直接覆盖）。
fn deep_merge(base: &mut Value, overrides: &Value) {
    match (base, overrides) {
        (Value::Object(base_map), Value::Object(over_map)) => {
            for (key, value) in over_map {
                match base_map.get_mut(key) {
                    Some(existing) => deep_merge(existing, value),
                    None => {
                        base_map.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (slot, value) => {
            *slot = value.clone();
        }
    }
}

/// 子集匹配：`desired` 的每个字段都在 `current` 中存在且等值即通过；
/// 托管块内允许保留本工具写入前的既有字段（块外键值不参与比对）。
fn desired_subset_matches(current: &Value, desired: &Value) -> bool {
    match (current.as_object(), desired.as_object()) {
        (Some(cur), Some(des)) => des.iter().all(|(key, value)| cur.get(key) == Some(value)),
        _ => current == desired,
    }
}

/// 从当前文件文本里取出托管块的**结构化值**（指纹 / 漂移比对统一走这一口径）。
///
/// - JSON / JSONC：解析后取托管块键；
/// - TOML：解析标记块内 `key = "value"` 行，还原成与 `managed_value` 同形的对象。
fn block_value_from_text(spec: &AgentTargetSpec, text: &str) -> Option<Value> {
    match spec.format {
        WiringFormat::Json | WiringFormat::Jsonc => {
            let cleaned = strip_jsonc_comments(text);
            let value: Value = serde_json::from_str(&cleaned).ok()?;
            Some(
                value
                    .get(spec.managed_block)
                    .cloned()
                    .unwrap_or(Value::Null),
            )
        }
        WiringFormat::Toml => {
            let span = extract_toml_block(text)?;
            let mut map = Map::new();
            for line in span.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                    continue;
                }
                let Some(eq) = line.find('=') else {
                    continue;
                };
                let key = line[..eq].trim().to_string();
                let raw = line[eq + 1..].trim().trim_matches('"').to_string();
                map.insert(key, json!(raw));
            }
            Some(Value::Object(map))
        }
    }
}

/// 从剥离注释后的 JSON / JSONC 文本取值；解析失败返回带码错误（0 写入）。
fn parse_json_text(spec: &AgentTargetSpec, text: &str, path: &Path) -> Result<Value, String> {
    let cleaned = strip_jsonc_comments(text);
    serde_json::from_str(&cleaned).map_err(|reason| {
        AppError::new(
            ErrorCode::AgentWiringParseFailed,
            format!(
                "接入目标 {} 的配置文件解析失败（{}）：{reason}；未写入任何内容",
                spec.name,
                path.display()
            ),
        )
        .with("path", path.to_string_lossy().to_string())
        .to_wire()
    })
}

/// 剥离 JSONC 注释（`// …` 行注释与 `/* … */` 块注释），字符串字面量内部不动。
///
/// 纯状态机扫描；只用于**解析预检**，不回写原文本 —— 块外注释的保留属已知限制（模块头）。
fn strip_jsonc_comments(text: &str) -> String {
    let bytes = text.chars().collect::<Vec<_>>();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;
    while i < bytes.len() {
        let ch = bytes[i];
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
        match ch {
            '"' => {
                in_string = true;
                out.push(ch);
                i += 1;
            }
            '/' if i + 1 < bytes.len() && bytes[i + 1] == '/' => {
                // 行注释：吃到行尾（不含换行）。
                while i < bytes.len() && bytes[i] != '\n' {
                    i += 1;
                }
            }
            '/' if i + 1 < bytes.len() && bytes[i + 1] == '*' => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == '*' && bytes[i + 1] == '/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            _ => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// TOML 标记块
// ---------------------------------------------------------------------------

const TOML_BEGIN: &str = "# >>> buddy-switch managed: begin";
const TOML_END: &str = "# <<< buddy-switch managed: end";

/// 渲染 Codex TOML 托管标记块（从托管块取值渲染；值缺回落空串）。
fn render_toml_block_from_value(block: &Value) -> String {
    let get = |key: &str| block.get(key).and_then(Value::as_str).unwrap_or_default();
    let mut out = String::new();
    out.push_str(TOML_BEGIN);
    out.push('\n');
    out.push_str("[model_providers.buddy-switch]\n");
    out.push_str(&format!("base_url = \"{}\"\n", get("base_url")));
    out.push_str("env_key  = \"BUDDY_SWITCH_KEY\"\n");
    out.push_str(&format!("wire_api = \"{}\"\n", get("wire_api")));
    out.push_str(TOML_END);
    out.push('\n');
    out
}

/// 取出现有 TOML 文件里的托管标记块文本（无块返回 `None`）。
fn extract_toml_block(text: &str) -> Option<&str> {
    let begin = text.find(TOML_BEGIN)?;
    let end = text.find(TOML_END)?;
    if end < begin {
        return None;
    }
    Some(&text[begin..=end + TOML_END.len()])
}

// ---------------------------------------------------------------------------
// 读取 / 状态记录
// ---------------------------------------------------------------------------

struct ExistingFile {
    text: String,
    existed: bool,
}

fn read_existing(path: &Path) -> std::io::Result<ExistingFile> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(ExistingFile {
            text,
            existed: true,
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(ExistingFile {
            text: String::new(),
            existed: false,
        }),
        Err(error) => Err(error),
    }
}

fn load_state(spec: &AgentTargetSpec, base: Option<&Path>) -> Option<Value> {
    let path = state_record_path(spec, base);
    let text = std::fs::read_to_string(&path).ok()?;
    serde_json::from_str::<Value>(&text).ok()
}

fn save_state(
    spec: &AgentTargetSpec,
    base: Option<&Path>,
    fingerprint: &str,
    managed: &Value,
) -> Result<(), String> {
    let dir = state_dir(spec, base);
    std::fs::create_dir_all(&dir).map_err(|e| {
        AppError::new(
            ErrorCode::AgentWiringWriteFailed,
            format!("创建接线状态目录失败（{}）：{e}", dir.display()),
        )
        .with("path", dir.to_string_lossy().to_string())
        .to_wire()
    })?;
    let record = json!({
        "target": spec.id,
        "fingerprint": fingerprint,
        "appliedAt": utc_iso(),
        "managed": managed,
    });
    atomic_write(&state_record_path(spec, base), &record.to_string())
        .map_err(|e| write_failed(&state_record_path(spec, base), &e.to_string()))
}

fn clear_state(spec: &AgentTargetSpec, base: Option<&Path>) {
    let _ = std::fs::remove_file(state_record_path(spec, base));
}

fn write_failed(path: &Path, reason: &str) -> String {
    AppError::new(
        ErrorCode::AgentWiringWriteFailed,
        format!("接入配置写入失败（{}）：{reason}", path.display()),
    )
    .with("path", path.to_string_lossy().to_string())
    .to_wire()
}

/// 确保配置文件所在目录存在（新建配置文件时父目录可能还没建）。
fn ensure_parent(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| write_failed(path, &e.to_string()))?;
    }
    Ok(())
}

/// 凭据红线自检：产出文本命中任一凭据键即视为泄露（写入前去抖一遍）。
fn assert_no_credential_key(text: &str) -> Result<(), String> {
    match contains_credential_key(text) {
        Some(leaked) => Err(format!("接线文本命中凭据键 {leaked}，已中止写入")),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// 计划（dry-run 差异预览）
// ---------------------------------------------------------------------------

/// 单条托管字段的差异态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryState {
    Same,
    Changed,
    Added,
    Removed,
}

impl EntryState {
    fn as_str(self) -> &'static str {
        match self {
            EntryState::Same => "same",
            EntryState::Changed => "changed",
            EntryState::Added => "added",
            EntryState::Removed => "removed",
        }
    }
}

fn diff_entries(current: &Value, desired: &Value) -> Vec<Value> {
    let mut entries = Vec::new();
    let desired_map = desired.as_object();
    let current_map = current.as_object();
    let keys: Vec<String> = desired_map
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    for key in keys {
        let desired_value = desired_map.and_then(|m| m.get(&key));
        let current_value = current_map.and_then(|m| m.get(&key));
        let state = match (current_value, desired_value) {
            (None, Some(_)) => EntryState::Added,
            (Some(cur), Some(des)) if cur != des => EntryState::Changed,
            (Some(_), Some(_)) => EntryState::Same,
            (Some(_), None) => EntryState::Removed,
            (None, None) => continue,
        };
        entries.push(json!({
            "key": key,
            "current": current_value.cloned().unwrap_or(Value::Null),
            "desired": desired_value.cloned().unwrap_or(Value::Null),
            "state": state.as_str(),
        }));
    }
    entries
}

/// 只读预检：算出「接入后会改哪些字段」，**不写任何文件**。
pub fn plan(
    target_id: &str,
    desired: &WiringDesired,
    base: Option<&Path>,
) -> Result<Value, String> {
    let spec = spec_by_id(target_id)?;
    let path = config_path(spec, base);
    let existing = read_existing(&path).map_err(|e| write_failed(&path, &e.to_string()))?;

    let desired_block = managed_value(spec, desired);
    let (current_block, parse_ok, exists) = if existing.existed {
        match spec.format {
            WiringFormat::Toml => {
                let block = block_value_from_text(spec, &existing.text).unwrap_or(Value::Null);
                // TOML 不整文件解析：能取到块即视为块在位。
                (block, true, true)
            }
            _ => {
                let value = parse_json_text(spec, &existing.text, &path)?;
                let block = value
                    .get(spec.managed_block)
                    .cloned()
                    .unwrap_or(Value::Null);
                (block, true, true)
            }
        }
    } else {
        (Value::Null, true, false)
    };

    let entries = diff_entries(&current_block, &desired_block);
    let changed = entries.iter().any(|e| {
        e.get("state")
            .and_then(Value::as_str)
            .map(|s| s != "same")
            .unwrap_or(false)
    });

    Ok(json!({
        "target": spec.id,
        "name": spec.name,
        "format": spec.format.as_str(),
        "managedBlock": spec.managed_block,
        "path": path.to_string_lossy(),
        "exists": exists,
        "parseOk": parse_ok,
        "entries": entries,
        "changed": changed,
        "fingerprint": fingerprint_of(&desired_block),
    }))
}

// ---------------------------------------------------------------------------
// 接入（备份 → 写入 → 回读校验 → 失败回滚）
// ---------------------------------------------------------------------------

/// 执行接入：只写本工具托管块；写前备份，写后回读校验，失败回滚原字节。
pub fn apply(
    target_id: &str,
    desired: &WiringDesired,
    base: Option<&Path>,
) -> Result<Value, String> {
    let spec = spec_by_id(target_id)?;
    let path = config_path(spec, base);
    let existing = read_existing(&path).map_err(|e| write_failed(&path, &e.to_string()))?;

    // 预检：JSON / JSONC 现有文件解析失败 ⇒ 0 写入。
    if existing.existed && matches!(spec.format, WiringFormat::Json | WiringFormat::Jsonc) {
        parse_json_text(spec, &existing.text, &path)?;
    }
    // 运行中守卫：客户端仍在跑 ⇒ 中止，0 写入（与 ws-b 活跃进程检测同源）。
    guard_client_not_running(spec)?;
    ensure_parent(&path)?;

    let desired_block = managed_value(spec, desired);
    let rendered = render_merged(spec, &existing.text, &desired_block)?;

    // 回读校验：渲染结果必须能解析，且托管块 == 期望值。
    validate_rendered(spec, &path, &rendered, &desired_block)?;
    assert_no_credential_key(&rendered)?;

    // 备份（仅当原文件存在且本次确实要改写）。
    let backup_id = if existing.existed {
        Some(write_backup(spec, base, &existing.text)?)
    } else {
        None
    };

    // 写入；失败回滚到原字节。
    if let Err(error) = atomic_write(&path, &rendered) {
        rollback(&path, &existing);
        return Err(write_failed(&path, &error.to_string()));
    }

    // 再次自读校验；不过则回滚。
    match std::fs::read_to_string(&path) {
        Ok(read_back) => {
            if let Err(reason) =
                validate_rendered(spec, Path::new(&path), &read_back, &desired_block)
            {
                rollback(&path, &existing);
                return Err(reason);
            }
        }
        Err(error) => {
            rollback(&path, &existing);
            return Err(write_failed(&path, &error.to_string()));
        }
    }

    let fingerprint = fingerprint_of(&desired_block);
    if let Err(reason) = save_state(spec, base, &fingerprint, &desired_block) {
        rollback(&path, &existing);
        return Err(reason);
    }

    runtime_log::info(
        "agent-wiring",
        format!("apply 接入成功 target={}", spec.id),
    );

    Ok(json!({
        "target": spec.id,
        "name": spec.name,
        "path": path.to_string_lossy(),
        "changed": true,
        "backupId": backup_id,
        "fingerprint": fingerprint,
        "managedBlock": spec.managed_block,
    }))
}

/// 按目标格式把托管块合并进现有文本，返回渲染后的整文件文本。
fn render_merged(
    spec: &AgentTargetSpec,
    existing_text: &str,
    desired_block: &Value,
) -> Result<String, String> {
    match spec.format {
        WiringFormat::Toml => {
            let block = render_toml_block_from_value(desired_block);
            let merged = match extract_toml_block(existing_text) {
                Some(span) => existing_text.replace(span, block.trim_end_matches('\n')),
                None => {
                    let mut base = existing_text.to_string();
                    if !base.is_empty() && !base.ends_with('\n') {
                        base.push('\n');
                    }
                    base.push_str(&block);
                    base
                }
            };
            Ok(merged)
        }
        WiringFormat::Json | WiringFormat::Jsonc => {
            let render_rel = spec.path_rel.join("/");
            let render_path = Path::new(&render_rel);
            let mut value: Value = if existing_text.trim().is_empty() {
                json!({})
            } else {
                // 预检已在 apply 前解析过；这里二次解析失败按 parse-failed 上抛，
                // 不再兜底成空对象（避免静默丢掉块外既有键值）。
                parse_json_text(spec, existing_text, render_path)?
            };
            if let Some(obj) = value.as_object_mut() {
                let mut block = obj
                    .get(spec.managed_block)
                    .cloned()
                    .unwrap_or(Value::Object(Map::new()));
                // 深合并：块内既有字段（含嵌套）保留，只覆盖 / 新增本工具托管字段。
                deep_merge(&mut block, desired_block);
                obj.insert(spec.managed_block.to_string(), block);
            } else {
                value = json!({ spec.managed_block: desired_block.clone() });
            }
            let rendered = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into());
            Ok(format!("{rendered}\n"))
        }
    }
}

/// 回读校验：解析渲染结果并核对本工具托管的字段 == 期望值（既有字段允许保留）。
fn validate_rendered(
    spec: &AgentTargetSpec,
    path: &Path,
    text: &str,
    desired_block: &Value,
) -> Result<(), String> {
    let current = match spec.format {
        WiringFormat::Toml => block_value_from_text(spec, text)
            .ok_or_else(|| write_failed(path, "回读校验失败：未找到托管标记块"))?,
        WiringFormat::Json | WiringFormat::Jsonc => {
            let value = parse_json_text(spec, text, path)?;
            value
                .get(spec.managed_block)
                .cloned()
                .unwrap_or(Value::Null)
        }
    };
    if !desired_subset_matches(&current, desired_block) {
        return Err(write_failed(
            path,
            "回读校验失败：托管块与期望值不符，已回滚",
        ));
    }
    Ok(())
}

/// 把原字节写回（或原文件不存在则删除新文件）。
fn rollback(path: &Path, existing: &ExistingFile) {
    if existing.existed {
        let _ = atomic_write(path, &existing.text);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

fn write_backup(
    spec: &AgentTargetSpec,
    base: Option<&Path>,
    original: &str,
) -> Result<String, String> {
    let dir = backups_dir(spec, base).join(utc_iso());
    std::fs::create_dir_all(&dir).map_err(|e| write_failed(&dir, &e.to_string()))?;
    let file_name = spec.path_rel.last().map_or("config", |v| *v);
    let backup_path = dir.join(file_name);
    atomic_write(&backup_path, original).map_err(|e| write_failed(&backup_path, &e.to_string()))?;
    Ok(dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default())
}

// ---------------------------------------------------------------------------
// 漂移检测（D2）
// ---------------------------------------------------------------------------

/// 当前接线状态：`wired` / `drifted` / `not-wired` / `parse-failed`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyStatus {
    Wired,
    Drifted,
    NotWired,
    ParseFailed,
}

impl VerifyStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            VerifyStatus::Wired => "wired",
            VerifyStatus::Drifted => "drifted",
            VerifyStatus::NotWired => "not-wired",
            VerifyStatus::ParseFailed => "parse-failed",
        }
    }
}

/// 只读比对：当前文件托管块指纹 vs 状态记录里的写入指纹。
pub fn verify(target_id: &str, base: Option<&Path>) -> Result<Value, String> {
    let spec = spec_by_id(target_id)?;
    let path = config_path(spec, base);
    let existing = read_existing(&path).map_err(|e| write_failed(&path, &e.to_string()))?;
    let state = load_state(spec, base);

    let mut current_block: Option<Value> = None;
    let mut parse_failed = false;
    if existing.existed {
        match spec.format {
            WiringFormat::Toml => {
                current_block = block_value_from_text(spec, &existing.text);
            }
            WiringFormat::Json | WiringFormat::Jsonc => {
                match parse_json_text(spec, &existing.text, &path) {
                    Ok(value) => {
                        current_block = Some(
                            value
                                .get(spec.managed_block)
                                .cloned()
                                .unwrap_or(Value::Null),
                        );
                    }
                    Err(_) => parse_failed = true,
                }
            }
        }
    }

    let stored_fingerprint = state
        .as_ref()
        .and_then(|s| s.get("fingerprint"))
        .and_then(Value::as_str)
        .map(|s| s.to_string());
    let applied_at = state.as_ref().and_then(|s| s.get("appliedAt")).cloned();

    let status = if !existing.existed {
        VerifyStatus::NotWired
    } else if parse_failed {
        VerifyStatus::ParseFailed
    } else {
        match (&current_block, &stored_fingerprint) {
            (Some(_), None) => {
                // 文件里有块但本工具没有状态记录：按「未受管」处理，不算漂移。
                VerifyStatus::NotWired
            }
            (Some(block), Some(stored)) => {
                let current_fp = fingerprint_of(block);
                if current_fp.as_str() == stored.as_str() {
                    VerifyStatus::Wired
                } else {
                    VerifyStatus::Drifted
                }
            }
            (None, Some(_)) => {
                // 托管块被剔除但状态记录残留：判漂移，提示重新接入或还原。
                VerifyStatus::Drifted
            }
            (None, None) => VerifyStatus::NotWired,
        }
    };

    let drift_entries = match (&status, state, current_block.clone()) {
        (VerifyStatus::Drifted, Some(state), Some(current)) => {
            let managed = state.get("managed").cloned().unwrap_or(Value::Null);
            diff_entries(&current, &managed)
        }
        _ => Vec::new(),
    };

    Ok(json!({
        "target": spec.id,
        "name": spec.name,
        "format": spec.format.as_str(),
        "path": path.to_string_lossy(),
        "status": status.as_str(),
        "fingerprint": stored_fingerprint,
        "appliedAt": applied_at,
        "driftEntries": drift_entries,
    }))
}

/// 一键还原：剔除本工具托管块，回退到接入前状态；清理状态记录。
pub fn restore(target_id: &str, base: Option<&Path>) -> Result<Value, String> {
    let spec = spec_by_id(target_id)?;
    let path = config_path(spec, base);
    let existing = read_existing(&path).map_err(|e| write_failed(&path, &e.to_string()))?;

    if !existing.existed {
        // 本来就没有文件：清掉残留状态记录即可，不算错误。
        clear_state(spec, base);
        return Ok(json!({
            "target": spec.id,
            "restored": true,
            "hadFile": false,
            "path": path.to_string_lossy(),
        }));
    }

    // 预检解析（JSON / JSONC）。
    if matches!(spec.format, WiringFormat::Json | WiringFormat::Jsonc) {
        parse_json_text(spec, &existing.text, &path)?;
    }

    // 还原前校验：仅受管态（wired / drifted）允许还原；未接入 / 解析失败明确拒绝。
    let current = verify(target_id, base)?;
    let status = current
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("not-wired");
    match status {
        "wired" | "drifted" => {}
        "parse-failed" => {
            return Err(AppError::new(
                ErrorCode::AgentWiringParseFailed,
                format!("配置文件解析失败，无法还原：{}", path.display()),
            )
            .with("path", path.to_string_lossy())
            .to_wire());
        }
        _ => {
            return Err(AppError::new(
                ErrorCode::AgentWiringNotWired,
                format!("目标 {} 尚未接入，无需还原", spec.name),
            )
            .with("target", spec.id)
            .to_wire());
        }
    }

    let removed = match spec.format {
        WiringFormat::Toml => match extract_toml_block(&existing.text) {
            Some(span) => existing.text.replace(span, ""),
            None => existing.text.clone(),
        },
        WiringFormat::Json | WiringFormat::Jsonc => {
            let mut value = parse_json_text(spec, &existing.text, &path)?;
            if let Some(obj) = value.as_object_mut() {
                obj.remove(spec.managed_block);
            }
            let rendered = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into());
            format!("{rendered}\n")
        }
    };

    // 备份当前文件再还原。
    let backup_id = write_backup(spec, base, &existing.text)?;
    if let Err(error) = atomic_write(&path, &removed) {
        rollback(&path, &existing);
        return Err(write_failed(&path, &error.to_string()));
    }
    clear_state(spec, base);

    runtime_log::info(
        "agent-wiring",
        format!("restore 还原完成 target={}", spec.id),
    );

    Ok(json!({
        "target": spec.id,
        "restored": true,
        "hadFile": true,
        "backupId": backup_id,
        "path": path.to_string_lossy(),
    }))
}

// ---------------------------------------------------------------------------
// D4 · 一键测通（四类错误分类）
// ---------------------------------------------------------------------------

/// 测通结论分类（与前端四类错误展示一一对应；发布后不得改名）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeClass {
    /// 极小补全成功。
    Ok,
    /// 鉴权失败（401 / 403）。
    AuthFailed,
    /// 配额 / 额度受限（402 / 429）。
    QuotaExceeded,
    /// 模型不存在（404 / body 提示 model not found）。
    ModelNotFound,
    /// 网关不可达 / 传输失败 / 5xx。
    Unreachable,
}

impl ProbeClass {
    pub fn as_str(self) -> &'static str {
        match self {
            ProbeClass::Ok => "ok",
            ProbeClass::AuthFailed => "auth_failed",
            ProbeClass::QuotaExceeded => "quota_exceeded",
            ProbeClass::ModelNotFound => "model_not_found",
            ProbeClass::Unreachable => "unreachable",
        }
    }
}

/// 纯分类器：按 HTTP 状态码 + 响应体文案归类。`status = None` 表示传输层失败。
pub fn classify_probe(status: Option<u16>, body: &str) -> ProbeClass {
    let Some(code) = status else {
        return ProbeClass::Unreachable;
    };
    match code {
        200 => ProbeClass::Ok,
        401 | 403 => ProbeClass::AuthFailed,
        402 | 429 => ProbeClass::QuotaExceeded,
        404 => ProbeClass::ModelNotFound,
        _ => {
            let lower = body.to_lowercase();
            if lower.contains("model")
                && (lower.contains("not found") || lower.contains("not exist"))
            {
                ProbeClass::ModelNotFound
            } else if code >= 500 {
                ProbeClass::Unreachable
            } else {
                ProbeClass::Unreachable
            }
        }
    }
}

/// 一次极小补全探测结果（`status = None` 表示传输层不可达）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProbeOutcome {
    pub class: String,
    pub status: Option<u16>,
    pub message: String,
    pub latency_ms: u64,
}

/// 发一次极小补全（`max_tokens: 1`）到本网关，避免只看模型目录的假阳性。
///
/// 传输层错误归入 [`ProbeClass::Unreachable`]；HTTP 状态 + body 走 [`classify_probe`]。
pub async fn run_probe(root_url: &str, key: &str, model: &str) -> ProbeOutcome {
    let started = std::time::Instant::now();
    let url = format!("{}/v1/chat/completions", root_url.trim_end_matches('/'));
    let body = json!({
        "model": model,
        "messages": [{ "role": "user", "content": "ping" }],
        "max_tokens": 1,
    });

    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            return ProbeOutcome {
                class: ProbeClass::Unreachable.as_str().to_string(),
                status: None,
                message: format!("构建请求客户端失败：{error}"),
                latency_ms: 0,
            };
        }
    };

    let response = client.post(&url).bearer_auth(key).json(&body).send().await;

    match response {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            let class = classify_probe(Some(status), &text);
            ProbeOutcome {
                class: class.as_str().to_string(),
                status: Some(status),
                message: truncate_for_message(&text),
                latency_ms: started.elapsed().as_millis() as u64,
            }
        }
        Err(error) => ProbeOutcome {
            class: ProbeClass::Unreachable.as_str().to_string(),
            status: None,
            message: format!("网关不可达：{error}"),
            latency_ms: started.elapsed().as_millis() as u64,
        },
    }
}

fn truncate_for_message(text: &str) -> String {
    const MAX: usize = 300;
    if text.len() <= MAX {
        text.to_string()
    } else {
        text.chars().take(MAX).collect::<String>()
    }
}

/// 列出全部目标及其当前状态（UI 接入面板的数据源）。
pub fn list_targets(base: Option<&Path>) -> Result<Value, String> {
    let mut targets = Vec::with_capacity(TARGETS.len());
    for spec in TARGETS {
        let report = verify(spec.id, base)?;
        targets.push(report);
    }
    Ok(json!({ "targets": targets }))
}

// ---------------------------------------------------------------------------
// 单测
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn desired() -> WiringDesired {
        WiringDesired {
            base_url: "http://127.0.0.1:57892/v1".to_string(),
            root_url: "http://127.0.0.1:57892".to_string(),
            key: "sk-uni-test-key".to_string(),
            model: "wb-test-model".to_string(),
        }
    }

    /// 隔离临时 home（直接传路径，不改进程级环境变量，避免 lib 测试并行竞态）。
    fn temp_home() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "agent-wiring-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cleanup(dir: &Path) {
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 4 种格式各一条「写入 → 回读 → 还原」往返。
    #[test]
    fn round_trip_all_targets() {
        set_client_running_override(Some(false));
        for spec in TARGETS {
            let home = temp_home();
            let base = Some(home.as_path());
            let d = desired();

            // 接入前：not-wired。
            let before = verify(spec.id, base).unwrap();
            assert_eq!(
                before["status"],
                json!("not-wired"),
                "{} 接入前应为 not-wired",
                spec.id
            );

            // 写入。
            let applied = apply(spec.id, &d, base).unwrap();
            assert_eq!(applied["changed"], json!(true));

            // 回读：wired，托管块到位。
            let after = verify(spec.id, base).unwrap();
            assert_eq!(
                after["status"],
                json!("wired"),
                "{} 接入后应为 wired",
                spec.id
            );

            let path = config_path(spec, base);
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(
                contains_credential_key(&text).is_none(),
                "{} 写入文本命中凭据键",
                spec.id
            );

            // 还原。
            let restored = restore(spec.id, base).unwrap();
            assert_eq!(restored["restored"], json!(true));
            let after_restore = verify(spec.id, base).unwrap();
            assert_eq!(
                after_restore["status"],
                json!("not-wired"),
                "{} 还原后应为 not-wired",
                spec.id
            );

            cleanup(&home);
        }
        set_client_running_override(None);
    }

    /// 既有块外键值在接入后保留。
    #[test]
    fn preserves_foreign_keys_after_apply() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("claude-code").unwrap();
        let path = config_path(spec, base);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            json!({ "theme": "dark", "env": { "OTHER_KEEP": "yes" } }).to_string(),
        )
        .unwrap();

        apply(spec.id, &desired(), base).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["theme"], json!("dark"), "块外键 theme 必须保留");
        assert_eq!(
            value["env"]["OTHER_KEEP"],
            json!("yes"),
            "块内既有字段必须保留"
        );
        assert_eq!(value["env"]["ANTHROPIC_MODEL"], json!("wb-test-model"));
        cleanup(&home);
        set_client_running_override(None);
    }

    /// 解析失败 ⇒ 0 写入（原文件字节不变）。
    #[test]
    fn parse_failure_writes_nothing() {
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("claude-code").unwrap();
        let path = config_path(spec, base);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let corrupt = "{ \"env\": { \"ANTHROPIC_BASE_URL\": \"oops\" ";
        std::fs::write(&path, corrupt).unwrap();

        let result = apply(spec.id, &desired(), base);
        assert!(result.is_err(), "损坏文件必须拒绝写入");
        let still = std::fs::read_to_string(&path).unwrap();
        assert_eq!(still, corrupt, "预检失败时原文件字节必须不变");
        cleanup(&home);
    }

    /// 漂移场景：接入后手动改掉托管块 ⇒ verify 报 drifted。
    #[test]
    fn drift_is_detected_after_manual_edit() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("claude-code").unwrap();
        apply(spec.id, &desired(), base).unwrap();

        let path = config_path(spec, base);
        let mut value: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        value["env"]["ANTHROPIC_AUTH_TOKEN"] = json!("someone-else-key");
        std::fs::write(&path, value.to_string()).unwrap();

        let report = verify(spec.id, base).unwrap();
        assert_eq!(report["status"], json!("drifted"));
        assert!(
            report["driftEntries"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["key"] == json!("ANTHROPIC_AUTH_TOKEN")),
            "漂移条目应指出被改的字段"
        );
        cleanup(&home);
        set_client_running_override(None);
    }

    /// 测通分类：四类错误 + 成功。
    #[test]
    fn probe_classifier_covers_four_errors() {
        assert_eq!(classify_probe(Some(200), "{}"), ProbeClass::Ok);
        assert_eq!(
            classify_probe(Some(401), "unauthorized"),
            ProbeClass::AuthFailed
        );
        assert_eq!(
            classify_probe(Some(403), "forbidden"),
            ProbeClass::AuthFailed
        );
        assert_eq!(
            classify_probe(Some(402), "payment required"),
            ProbeClass::QuotaExceeded
        );
        assert_eq!(
            classify_probe(Some(429), "rate limited"),
            ProbeClass::QuotaExceeded
        );
        assert_eq!(
            classify_probe(Some(404), "not found"),
            ProbeClass::ModelNotFound
        );
        assert_eq!(
            classify_probe(Some(200), "model foo not found"),
            ProbeClass::Ok,
            "200 一律算成功，body 文案不改判"
        );
        assert_eq!(classify_probe(None, ""), ProbeClass::Unreachable);
        assert_eq!(
            classify_probe(Some(503), "upstream"),
            ProbeClass::Unreachable
        );
        assert_eq!(
            classify_probe(Some(400), "model not found in catalog"),
            ProbeClass::ModelNotFound
        );
    }

    /// 未知目标 ⇒ 带码错误。
    #[test]
    fn unknown_target_rejected() {
        let home = temp_home();
        let result = apply("does-not-exist", &desired(), Some(home.as_path()));
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("agent.wiring.target_unknown"));
        cleanup(&home);
    }

    /// JSONC 注释在解析预检时被剥离，不影响合并。
    #[test]
    fn jsonc_comments_are_stripped_for_parsing() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("opencode").unwrap();
        let path = config_path(spec, base);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "// 顶层注释\n{ /* 块注释 */ \"note\": \"keep-me\" }").unwrap();

        apply(spec.id, &desired(), base).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let value: Value = serde_json::from_str(&strip_jsonc_comments(&text)).unwrap();
        assert_eq!(value["note"], json!("keep-me"));
        assert!(value["provider"].get("buddy-switch").is_some());
        cleanup(&home);
        set_client_running_override(None);
    }

    /// 未接入目标拒绝还原（不把空操作当成成功）。
    #[test]
    fn restore_rejects_not_wired() {
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("claude-code").unwrap();
        let path = config_path(spec, base);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // 只有块外既有键值，没有本工具托管块 / 状态记录。
        std::fs::write(&path, json!({ "theme": "dark" }).to_string()).unwrap();

        let result = restore(spec.id, base);
        assert!(result.is_err(), "未接入目标必须拒绝还原");
        assert!(
            result.unwrap_err().contains("agent.wiring.not_wired"),
            "错误码应为 not_wired"
        );
        cleanup(&home);
    }

    /// 配置解析失败时还原明确报错，不兜底清空。
    #[test]
    fn restore_rejects_parse_failed() {
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("claude-code").unwrap();
        let path = config_path(spec, base);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let corrupt = "{ \"env\": { \"ANTHROPIC_BASE_URL\": \"oops\" ";
        std::fs::write(&path, corrupt).unwrap();

        let result = restore(spec.id, base);
        assert!(result.is_err());
        assert!(
            result.unwrap_err().contains("agent.wiring.parse_failed"),
            "错误码应为 parse_failed"
        );
        cleanup(&home);
    }

    /// 守卫在客户端运行中时中止写入（错误码 client_running）。
    #[test]
    fn guard_rejects_when_client_running() {
        set_client_running_override(Some(true));
        let home = temp_home();
        let base = Some(home.as_path());
        let result = apply("codex", &desired(), base);
        assert!(result.is_err(), "客户端运行中必须拒绝接入");
        let err = result.unwrap_err();
        assert!(err.contains("agent.wiring.client_running"));
        assert!(err.contains("codex.exe"));
        set_client_running_override(None);
        cleanup(&home);
    }

    /// 每个目标都声明了进程映像名（守卫可判定）。
    #[test]
    fn process_image_declared_for_targets() {
        let expected = [
            ("claude-code", "claude.exe"),
            ("codex", "codex.exe"),
            ("opencode", "opencode.exe"),
            ("dsh", "dsh.exe"),
        ];
        for (id, image) in expected {
            let spec = spec_by_id(id).unwrap();
            assert_eq!(spec.process_image, image, "{} 进程映像名", id);
            assert!(!spec.process_image.is_empty());
        }
    }
}
