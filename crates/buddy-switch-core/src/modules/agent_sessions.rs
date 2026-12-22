//! §B 会话页「Agent 会话」tab 后端：本机 Claude Code / Codex / Gemini(Antigravity) 会话的扫描、消息读取与删除。
//!
//! ## 契约（宿主两侧已接好，见 `src/lib/api/agent-sessions.ts`）
//! - [`list`]：`{}` → `{ sessions: AgentSessionMeta[], providers: { providerId, label, count }[] }`
//! - [`messages`]：`{ providerId, sourcePath }` → `{ messages: AgentSessionMessage[], meta? }`
//! - [`delete`]：`{ providerId, sessionId, sourcePath }` → `{ success, error? }`（失败不 panic）
//!
//! ## 设计要点
//! - **表驱动 provider 注册表**（[`ProviderSpec`]）：新增 provider 只需在 `providers()` 登记
//!   一个 `agent_sessions_*.rs` 子模块（`#[path = ...] mod` 挂入，`modules/mod.rs` 不可改）。
//! - **只读扫描 + 安全删除**：所有 `sourcePath` 在读取 / 删除前都经
//!   [`resolve_within_roots`] 做 canonicalize + 扫描根前缀校验，拒绝 `..`、符号链接逃逸与
//!   非 `.jsonl` 文件；删除会话文件本身后，Claude 会话同目录下的 `<stem>/` 附属目录
//!   （tool-results 等落盘文件，见 [`cleanup_claude_sidecar`]）一并清理，同样做扫描根内校验。
//! - **容错**：坏行跳过、目录不存在返回空清单、单文件解析失败不影响其它文件。
//! - 入参 / 出参均为 `serde_json::Value`，与宿主命令签名一致。

use std::collections::{HashMap, VecDeque};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::UNIX_EPOCH;

use serde_json::{json, Value};

use super::config::home_dir;
use super::region::Region;
use super::session;

#[path = "agent_sessions_claude.rs"]
mod claude;
#[path = "agent_sessions_codex.rs"]
mod codex;
#[path = "agent_sessions_gemini.rs"]
mod gemini;
#[path = "agent_sessions_opencode.rs"]
mod opencode;
#[path = "agent_sessions_extra_common.rs"]
mod extra_common;
#[path = "agent_sessions_kimi.rs"]
mod kimi;
#[path = "agent_sessions_zcode.rs"]
mod zcode;
#[path = "agent_sessions_codebuddy.rs"]
mod codebuddy;
#[path = "agent_sessions_copilot.rs"]
mod copilot;
#[path = "agent_sessions_pi.rs"]
mod pi;
#[path = "agent_sessions_grokbuild.rs"]
mod grokbuild;
#[path = "agent_sessions_mcode.rs"]
mod mcode;
#[path = "agent_sessions_agy.rs"]
mod agy;
#[path = "agent_sessions_dsh.rs"]
mod dsh;

/// 一个本地 Agent provider 的表驱动描述。
// 多个扫描器字段是函数指针 + Result 元组嵌套，类型较深；局部放行 type_complexity，
// 抽 type 别名不会改变表驱动注册语义。
#[allow(clippy::type_complexity)]
pub(crate) struct ProviderSpec {
    pub id: &'static str,
    pub label: &'static str,
    /// 该 provider 在用户主目录下的扫描根（可多个，如 codex 的 sessions + archived_sessions）。
    pub roots: fn(home: &Path) -> Vec<PathBuf>,
    /// 解析单个会话文件为列表 meta；非会话 / 不可解析文件返回 `None`。
    /// 与 [`Self::scan_sqlite`] 二选一：jsonl 类 provider 用本字段。
    pub scan_file: Option<fn(path: &Path) -> Option<Value>>,
    /// 读取会话消息：返回 `(messages, 顶层 meta)`。jsonl 类 provider 用本字段。
    pub parse_messages: Option<fn(path: &Path) -> Result<(Vec<Value>, Option<Value>), String>>,
    /// 可选 SQLite 会话库扫描器（如 OpenCode `opencode.db`）；提供后 list 走该分支，
    /// 不再按 `.jsonl` 文件枚举（`roots` 仍用于路径安全校验）。
    pub scan_sqlite: Option<fn(home: &Path) -> Vec<Value>>,
    /// 可选 SQLite 消息读取：入参为 `(db_path, session_id)`。
    pub parse_sqlite_messages:
        Option<fn(db_path: &Path, session_id: &str) -> Result<(Vec<Value>, Option<Value>), String>>,
    /// 可选删除处理器（SQLite 整库共享时通常安全拒绝）；返回值直接作为 delete 结果。
    pub delete_handler: Option<fn(payload: &Value, home: &Path) -> Result<Value, String>>,
    /// 列表索引缓存的额外依赖文件（如 Gemini 精简份依赖同目录完整份是否存在）。
    /// 依赖文件的 mtime/size 并入缓存指纹，依赖增删改也会使该条索引失效。
    pub list_cache_deps: Option<fn(path: &Path) -> Vec<PathBuf>>,
}

/// 已登记的 provider 注册表（顺序即前端 chip 顺序）。
fn providers() -> Vec<ProviderSpec> {
    vec![
        ProviderSpec {
            id: claude::PROVIDER_ID,
            label: claude::LABEL,
            roots: claude::roots,
            scan_file: Some(claude::scan_file),
            parse_messages: Some(claude::parse_messages),
            scan_sqlite: None,
            parse_sqlite_messages: None,
            delete_handler: None,
            list_cache_deps: None,
        },
        ProviderSpec {
            id: codex::PROVIDER_ID,
            label: codex::LABEL,
            roots: codex::roots,
            scan_file: Some(codex::scan_file),
            parse_messages: Some(codex::parse_messages),
            scan_sqlite: None,
            parse_sqlite_messages: None,
            delete_handler: None,
            list_cache_deps: None,
        },
        ProviderSpec {
            id: gemini::PROVIDER_ID,
            label: gemini::LABEL,
            roots: gemini::roots,
            scan_file: Some(gemini::scan_file),
            parse_messages: Some(gemini::parse_messages),
            scan_sqlite: None,
            parse_sqlite_messages: None,
            delete_handler: None,
            list_cache_deps: Some(gemini::list_cache_deps),
        },
        ProviderSpec {
            id: opencode::PROVIDER_ID,
            label: opencode::LABEL,
            roots: opencode::roots,
            scan_file: None,
            parse_messages: None,
            scan_sqlite: Some(opencode::scan_sqlite),
            parse_sqlite_messages: Some(opencode::parse_sqlite_messages),
            delete_handler: Some(opencode::delete_handler),
            list_cache_deps: None,
        },
        ProviderSpec {
            id: kimi::PROVIDER_ID,
            label: kimi::LABEL,
            roots: kimi::roots,
            scan_file: Some(kimi::scan_file),
            parse_messages: Some(kimi::parse_messages),
            scan_sqlite: None,
            parse_sqlite_messages: None,
            delete_handler: Some(kimi::delete_handler),
            list_cache_deps: None,
        },
        ProviderSpec {
            id: zcode::PROVIDER_ID,
            label: zcode::LABEL,
            roots: zcode::roots,
            scan_file: None,
            parse_messages: None,
            scan_sqlite: Some(zcode::scan_sqlite),
            parse_sqlite_messages: Some(zcode::parse_sqlite_messages),
            delete_handler: Some(zcode::delete_handler),
            list_cache_deps: None,
        },
        ProviderSpec {
            id: codebuddy::PROVIDER_ID,
            label: codebuddy::LABEL,
            roots: codebuddy::roots,
            scan_file: Some(codebuddy::scan_file),
            parse_messages: Some(codebuddy::parse_messages),
            scan_sqlite: None,
            parse_sqlite_messages: None,
            delete_handler: Some(codebuddy::delete_handler),
            list_cache_deps: None,
        },
        ProviderSpec {
            id: copilot::PROVIDER_ID,
            label: copilot::LABEL,
            roots: copilot::roots,
            scan_file: Some(copilot::scan_file),
            parse_messages: Some(copilot::parse_messages),
            scan_sqlite: None,
            parse_sqlite_messages: None,
            delete_handler: Some(copilot::delete_handler),
            list_cache_deps: None,
        },
        ProviderSpec {
            id: pi::PROVIDER_ID,
            label: pi::LABEL,
            roots: pi::roots_pi,
            scan_file: Some(pi::scan_file_pi),
            parse_messages: Some(pi::parse_messages_pi),
            scan_sqlite: None,
            parse_sqlite_messages: None,
            delete_handler: None,
            list_cache_deps: None,
        },
        ProviderSpec {
            id: pi::OMP_PROVIDER_ID,
            label: pi::OMP_LABEL,
            roots: pi::roots_omp,
            scan_file: Some(pi::scan_file_omp),
            parse_messages: Some(pi::parse_messages_omp),
            scan_sqlite: None,
            parse_sqlite_messages: None,
            delete_handler: None,
            list_cache_deps: None,
        },
        ProviderSpec {
            id: grokbuild::PROVIDER_ID,
            label: grokbuild::LABEL,
            roots: grokbuild::roots,
            scan_file: Some(grokbuild::scan_file),
            parse_messages: Some(grokbuild::parse_messages),
            scan_sqlite: None,
            parse_sqlite_messages: None,
            delete_handler: Some(grokbuild::delete_handler),
            list_cache_deps: None,
        },
        ProviderSpec {
            id: mcode::PROVIDER_ID,
            label: mcode::LABEL,
            roots: mcode::roots,
            scan_file: None,
            parse_messages: None,
            scan_sqlite: Some(mcode::scan_sqlite),
            parse_sqlite_messages: Some(mcode::parse_sqlite_messages),
            delete_handler: Some(mcode::delete_handler),
            list_cache_deps: None,
        },
        ProviderSpec {
            id: agy::PROVIDER_ID,
            label: agy::LABEL,
            roots: agy::roots,
            scan_file: Some(agy::scan_file),
            parse_messages: Some(agy::parse_messages),
            scan_sqlite: None,
            parse_sqlite_messages: None,
            delete_handler: Some(agy::delete_handler),
            list_cache_deps: Some(agy::list_cache_deps),
        },
        ProviderSpec {
            id: dsh::PROVIDER_ID,
            label: dsh::LABEL,
            roots: dsh::roots,
            scan_file: Some(dsh::scan_file),
            parse_messages: Some(dsh::parse_messages),
            scan_sqlite: None,
            parse_sqlite_messages: None,
            delete_handler: Some(dsh::delete_handler),
            list_cache_deps: None,
        },
    ]
}

fn provider_by_id(id: &str) -> Option<ProviderSpec> {
    providers().into_iter().find(|p| p.id == id)
}

/// 解析毫秒时间戳：整数（毫秒 > 1e12，否则按秒 ×1000）或 RFC3339 字符串；失败返回 `None`。
pub(crate) fn parse_ts(value: &Value) -> Option<i64> {
    if let Some(n) = value.as_i64() {
        return Some(if n > 1_000_000_000_000 { n } else { n * 1000 });
    }
    if let Some(n) = value.as_f64() {
        let n = n as i64;
        return Some(if n > 1_000_000_000_000 { n } else { n * 1000 });
    }
    let raw = value.as_str()?;
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.timestamp_millis())
}

/// 从 `message.content`（字符串，或 `[{type:"text"/"input_text"/"output_text", text}]` 数组）
/// 抽取纯文本投影；工具调用块只保留其文本载荷，不拼 `[Tool: ...]` 标记（摘要场景不需要）。
pub(crate) fn extract_plain_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                let ty = item.get("type").and_then(Value::as_str).unwrap_or("");
                if matches!(ty, "text" | "input_text" | "output_text") {
                    item.get("text").and_then(Value::as_str).map(str::to_string)
                } else if ty == "tool_result" {
                    // tool_result 的 content 可能是字符串或块数组
                    item.get("content").map(extract_plain_text)
                } else {
                    None
                }
            })
            .filter(|t| !t.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(map) => map
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// 按字符数截断（避免按字节切断中文），超长追加 `...`。
pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut result = trimmed.chars().take(max_chars).collect::<String>();
    result.push_str("...");
    result
}

// ── 续跑命令（只读计划，不执行）────────────────────────────────────────────

/// 会话标识是否可安全拼进命令行：空白 / 含空白或 shell 元字符一律不伪造命令。
fn resume_safe_id(id: &str) -> bool {
    let id = id.trim();
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Windows PowerShell 单引号串转义：`'` 写作 `''`；目录里的反斜杠原样保留。
fn ps_quote_dir(path: &Path) -> String {
    path.to_string_lossy().replace('\'', "''")
}

/// POSIX shell 单引号转义：`'` 写成 `'\''`。
#[cfg(not(windows))]
fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// OMP 活跃 profile（对齐参考 `omp_config::get_omp_active_profile` / `normalize_profile`
/// 最小子集）：`OMP_PROFILE` / `PI_PROFILE`，空 / `default` 视为未指定；非法名（越界字符、
/// 超长、Windows 保留设备名、尾点）返回 `None`。
fn omp_active_profile() -> Option<String> {
    let raw = env::var("OMP_PROFILE")
        .or_else(|_| env::var("PI_PROFILE"))
        .ok();
    omp_active_profile_from(raw.as_deref())
}

/// 纯函数形态，便于单测不碰进程环境。
fn omp_active_profile_from(raw: Option<&str>) -> Option<String> {
    let raw = raw.unwrap_or("").trim();
    if raw.is_empty() || raw == "default" {
        return None;
    }
    // 对齐 omp_config.rs:60-68：CON/PRN/AUX/NUL 与 COMx/LPTx（x 为数字）为保留设备名。
    let reserved = raw.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let reserved_device = matches!(reserved.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (reserved.len() == 4
            && (reserved.starts_with("COM") || reserved.starts_with("LPT"))
            && reserved.as_bytes()[3].is_ascii_digit());
    let valid = raw.len() <= 64
        && !reserved_device
        && !raw.ends_with('.')
        && raw
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && raw
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'));
    valid.then(|| raw.to_string())
}

/// 对齐参考 `omp_config::native_agent_dir`（不含 `PI_CODING_AGENT_DIR` 覆盖）：
/// `<home>/<PI_CONFIG_DIR 或 .omp>/profiles/<p>/agent`；无 profile 时 `<home>/<base>/agent`。
fn omp_native_agent_dir(home: &Path) -> PathBuf {
    let profile = omp_active_profile();
    let config_dir = env::var("PI_CONFIG_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| ".omp".to_string());
    let base = home.join(config_dir.trim_start_matches(['/', '\\']));
    match profile {
        Some(p) => base.join("profiles").join(p).join("agent"),
        None => base.join("agent"),
    }
}

/// 实际 agent 目录：`PI_CODING_AGENT_DIR` 显式覆盖优先（相对路径按当前工作目录解析，
/// 对齐参考 `native_agent_dir`），否则走 native 派生。
fn omp_agent_dir(home: &Path) -> PathBuf {
    if let Some(v) = env::var_os("PI_CODING_AGENT_DIR").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(v);
        if p.is_absolute() {
            return p;
        }
        if let Ok(cwd) = env::current_dir() {
            return cwd.join(p);
        }
        return p;
    }
    omp_native_agent_dir(home)
}

/// OMP 会话扫描根（对齐参考 `session_manager/providers/omp.rs::resolve_session_root`）：
/// - `PI_CODING_AGENT_SESSION_DIR` 为绝对路径时直接作为根（Flat 布局）；
/// - 相对路径需要项目上下文，全局扫描不臆造根（返回空，对应参考 RequiresProjectContext）；
/// - 否则 `<agent_dir>/sessions`（Windows 口径 `get_omp_data_dir == agent_dir`，
///   见 omp_config.rs:156-157）。
fn omp_session_roots(home: &Path) -> Vec<PathBuf> {
    let session_dir = env::var_os("PI_CODING_AGENT_SESSION_DIR");
    let session_dir = session_dir.as_deref().map(Path::new);
    omp_session_roots_for(session_dir, &omp_agent_dir(home))
}

/// 纯函数形态：`session_dir` 为环境变量原值，`agent_dir` 为已解析的 agent 目录。
fn omp_session_roots_for(session_dir: Option<&Path>, agent_dir: &Path) -> Vec<PathBuf> {
    if let Some(v) = session_dir {
        if !v.as_os_str().is_empty() {
            if v.is_absolute() {
                return vec![v.to_path_buf()];
            }
            return Vec::new();
        }
    }
    vec![agent_dir.join("sessions")]
}

/// OMP 续跑命令前缀：按参考 `omp_config` 派生 profile / agent 目录，并清掉继承来的
/// GUI 配置 / 会话 / XDG 目录（透传当前环境值，缺省即空）。只做命令计划，不 spawn。
fn omp_resume_command(source: &str, home: &Path) -> Option<String> {
    let profile = omp_active_profile();
    let agent_dir = omp_agent_dir(home);
    // 对齐参考 omp.rs:64-68：显式自定义 agent 目录与 native profile 目录不一致时，
    // 命令内 profile 归为 default（自定义目录本身已隐含 profile）。
    let native_dir = omp_native_agent_dir(home);
    let profile_value = if agent_dir == native_dir {
        profile.unwrap_or_else(|| "default".to_string())
    } else {
        "default".to_string()
    };
    let mut assigns: Vec<(String, String)> = Vec::new();
    assigns.push(("OMP_PROFILE".into(), profile_value.clone()));
    assigns.push(("PI_PROFILE".into(), profile_value));
    assigns.push((
        "PI_CODING_AGENT_DIR".into(),
        agent_dir.to_string_lossy().into(),
    ));
    for name in [
        "PI_CONFIG_DIR",
        "PI_CODING_AGENT_SESSION_DIR",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
    ] {
        assigns.push((name.into(), env::var(name).unwrap_or_default()));
    }
    #[cfg(windows)]
    {
        let prefix = assigns
            .iter()
            .map(|(k, v)| format!("$env:{k} = '{}'", v.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join("; ");
        Some(format!(
            "{prefix}; omp --resume '{}'",
            source.replace('\'', "''")
        ))
    }
    #[cfg(not(windows))]
    {
        let prefix = assigns
            .iter()
            .map(|(k, v)| format!("{k}={}", sh_quote(v)))
            .collect::<Vec<_>>()
            .join(" ");
        Some(format!("{prefix} omp --resume {}", sh_quote(source)))
    }
}

/// 续跑命令前补进入项目目录的前缀（对齐参考 `buildCdResumeCommand`）：
/// Windows PowerShell 用 `Set-Location '<dir>'`，POSIX 用 `cd '<dir>' &&`；目录为空则原样返回。
fn with_cwd_prefix(command: &str, project_dir: Option<&str>) -> String {
    let Some(dir) = project_dir.map(str::trim).filter(|d| !d.is_empty()) else {
        return command.to_string();
    };
    #[cfg(windows)]
    {
        format!("Set-Location '{}'; {command}", dir.replace('\'', "''"))
    }
    #[cfg(not(windows))]
    {
        format!("cd '{}' && {command}", dir.replace('\'', "'\\''"))
    }
}

/// 按 provider 真实 CLI 契约拼装续跑 / 恢复命令（对齐 cc-switch 2026-12 口径）。
///
/// 返回的是**命令计划**：本函数不 spawn、不写回会话文件；执行入口沿用宿主既有
/// 终端 / 剪贴板方式。无稳定 CLI 契约的 provider、标识非法 / 空白时返回 `None`，
/// 前端据此隐藏续跑入口，不臆造命令。
///
/// `home` 为仓库扫描基准目录；KIMI_CODE_HOME / MINIMAX_DATA_DIR 等环境变量前缀按
/// 参考实现派生到对应 provider 数据目录。
pub(crate) fn resume_command(
    provider_id: &str,
    session_id: &str,
    source_path: &str,
    home: &Path,
) -> Option<String> {
    let id = session_id.trim();
    let source = source_path.trim();
    match provider_id {
        "claude" if resume_safe_id(id) => Some(format!("claude --resume {id}")),
        "codex" if resume_safe_id(id) => Some(format!("codex resume {id}")),
        "gemini" if resume_safe_id(id) => Some(format!("gemini --resume {id}")),
        "opencode" if resume_safe_id(id) => Some(format!("opencode -s {id}")),
        "kimi" if resume_safe_id(id) => {
            let dir = ps_quote_dir(&home.join(".kimi-code"));
            #[cfg(windows)]
            {
                Some(format!("$env:KIMI_CODE_HOME = '{dir}'; kimi --session {id}"))
            }
            #[cfg(not(windows))]
            {
                Some(format!("env KIMI_CODE_HOME={dir} kimi --session {id}"))
            }
        }
        "codebuddy" if resume_safe_id(id) => Some(format!("codebuddy --resume {id}")),
        "copilot" if resume_safe_id(id) => Some(format!("copilot --resume={id}")),
        "pi" if !source.is_empty() => Some(format!("pi --session {source}")),
        "omp" if !source.is_empty() => omp_resume_command(source, home),
        "grokbuild" if resume_safe_id(id) => Some(format!("grok --resume {id}")),
        "mcode" if resume_safe_id(id) => {
            let dir = ps_quote_dir(&home.join(".minimax"));
            #[cfg(windows)]
            {
                Some(format!("$env:MINIMAX_DATA_DIR = '{dir}'; mcode --session {id}"))
            }
            #[cfg(not(windows))]
            {
                Some(format!("env MINIMAX_DATA_DIR={dir} mcode --session {id}"))
            }
        }
        // agy：CLI 槽位由扫描器在 meta 标 `slot:"cli"`，在 enrich_resume 内拼
        // `agy --conversation=<id>`；ide/acp/desktop 无 CLI 续跑契约。
        // zcode / dsh：共享库或压缩转录，本轮无稳定 CLI 续跑契约。
        _ => None,
    }
}

/// 给列表 meta 补 `resumeCommand`（仅当扫描器未自带、且 resolver 能给出命令时）。
fn enrich_resume(meta: &mut Value, home: &Path) {
    let provider = meta.get("providerId").and_then(Value::as_str).unwrap_or("");
    let id = meta.get("sessionId").and_then(Value::as_str).unwrap_or("");
    let source = meta.get("sourcePath").and_then(Value::as_str).unwrap_or("");
    let project_dir = meta.get("projectDir").and_then(Value::as_str);
    if meta.get("resumeCommand").is_some() {
        return;
    }
    // agy：仅 CLI 槽位可走 `agy --conversation=<id>`；ide/acp/desktop 无 CLI 续跑契约。
    if provider == "agy" {
        let slot = meta.get("slot").and_then(Value::as_str).unwrap_or("");
        if slot == "cli" && resume_safe_id(id) {
            let resume = with_cwd_prefix(&format!("agy --conversation={id}"), project_dir);
            if let Some(object) = meta.as_object_mut() {
                object.insert("resumeCommand".into(), json!(resume));
            }
        }
        return;
    }
    if let Some(cmd) = resume_command(provider, id, source, home) {
        let cmd = with_cwd_prefix(&cmd, project_dir);
        if let Some(object) = meta.as_object_mut() {
            object.insert("resumeCommand".into(), json!(cmd));
        }
    }
}

// ── 跨账本归并：平台会话 × Agent 会话按项目 / 工作目录分组 ──────────────────

/// 平台（WorkBuddy 客户端）会话行 → 跨账本归并所需的精简形状。
///
/// 平台账本返回 `{id, title, cwd, updatedAt, hasHistory, sizeBytes, isPlayground}`；
/// 归并只需要前五项。读不到 cwd 的行无法归入项目分组，丢弃（统计口径见
/// `merge_project_groups`）。
fn platform_rows_from_ledger(resp: &Value) -> Vec<Value> {
    resp.get("sessions")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|row| {
                    let cwd = row
                        .get("cwd")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if cwd.is_empty() {
                        return None;
                    }
                    Some(json!({
                        "id": row.get("id").cloned().unwrap_or(Value::Null),
                        "title": row.get("title").cloned().unwrap_or(Value::Null),
                        "cwd": cwd,
                        "updatedAt": row.get("updatedAt").and_then(Value::as_i64).unwrap_or(0),
                        "hasHistory": row.get("hasHistory").cloned().unwrap_or(json!(false)),
                    }))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 拉取平台会话账本（当前 region 认证账号）；任何失败都降级为空平台行 + warning，
/// 绝不让平台账本读不动拖垮整份 Agent 会话列表。
///
/// 返回 `(平台行, warning)`；warning 透传给前端区分「未登录 / db 不可读已降级扫描」。
fn platform_ledger_rows(region: Region) -> (Vec<Value>, Option<String>) {
    let Some(uid) = session::current_user_uid_for(region) else {
        return (
            Vec::new(),
            Some("未登录当前版本账号，平台会话未并入跨账本分组".to_string()),
        );
    };
    let resp = session::list_sessions_with_fallback_for(region, &uid);
    let warning = resp
        .get("warning")
        .and_then(Value::as_str)
        .map(str::to_string);
    (platform_rows_from_ledger(&resp), warning)
}

/// 项目路径归并键：小写、反斜杠转正斜杠、去尾部分隔符；空路径返回 `None`。
fn normalize_project_key(raw: &str) -> Option<String> {
    let raw = raw.trim().replace('\\', "/");
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.to_lowercase())
}

/// 归并键 → 组内平台行 / Agent 行的收集桶。
struct ProjectGroup {
    project_dir: String,
    platform: Vec<Value>,
    agents: Vec<Value>,
    last_active_at: i64,
    resumeable: bool,
    providers: Vec<String>,
}

/// 把 WorkBuddy 平台会话（`id/title/cwd/updatedAt/hasHistory`）与本机 Agent 会话
/// （`providerId/sessionId/title/projectDir/lastActiveAt/resumeCommand`）按工作目录归并。
///
/// 归并口径在 core 侧完成，前端只做展示；平台行与 Agent 行分别保留原始字段，
/// 不互相改写。返回 `{ groups: [...] }`，组按 `lastActiveAt` 倒序。
pub fn merge_project_groups(platform: &[Value], agents: &[Value]) -> Value {
    let mut buckets: HashMap<String, ProjectGroup> = HashMap::new();

    for row in platform {
        let dir = row
            .get("cwd")
            .and_then(Value::as_str)
            .or_else(|| row.get("projectDir").and_then(Value::as_str))
            .unwrap_or("");
        let Some(key) = normalize_project_key(dir) else {
            continue;
        };
        let ts = row
            .get("updatedAt")
            .and_then(Value::as_i64)
            .or_else(|| row.get("lastActiveAt").and_then(Value::as_i64))
            .unwrap_or(0);
        let entry = buckets.entry(key.clone()).or_insert_with(|| ProjectGroup {
            project_dir: dir.trim().to_string(),
            platform: Vec::new(),
            agents: Vec::new(),
            last_active_at: 0,
            resumeable: false,
            providers: Vec::new(),
        });
        entry.platform.push(row.clone());
        entry.last_active_at = entry.last_active_at.max(ts);
    }

    for row in agents {
        let dir = row
            .get("projectDir")
            .and_then(Value::as_str)
            .or_else(|| row.get("cwd").and_then(Value::as_str))
            .unwrap_or("");
        let Some(key) = normalize_project_key(dir) else {
            continue;
        };
        let ts = row
            .get("lastActiveAt")
            .and_then(Value::as_i64)
            .or_else(|| row.get("createdAt").and_then(Value::as_i64))
            .unwrap_or(0);
        let resumeable = row.get("resumeCommand").and_then(Value::as_str).is_some();
        let provider = row.get("providerId").and_then(Value::as_str).unwrap_or("");
        let entry = buckets.entry(key.clone()).or_insert_with(|| ProjectGroup {
            project_dir: dir.trim().to_string(),
            platform: Vec::new(),
            agents: Vec::new(),
            last_active_at: 0,
            resumeable: false,
            providers: Vec::new(),
        });
        entry.agents.push(row.clone());
        entry.last_active_at = entry.last_active_at.max(ts);
        entry.resumeable = entry.resumeable || resumeable;
        if !provider.is_empty() && !entry.providers.iter().any(|p| p == provider) {
            entry.providers.push(provider.to_string());
        }
    }

    let mut groups: Vec<ProjectGroup> = buckets.into_values().collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.last_active_at));

    let groups_out: Vec<Value> = groups
        .into_iter()
        .map(|g| {
            let platform_count = g.platform.len() as u32;
            let agent_count = g.agents.len() as u32;
            json!({
                "projectKey": normalize_project_key(&g.project_dir).unwrap_or_default(),
                "projectDir": g.project_dir,
                "platformSessions": g.platform,
                "agentSessions": g.agents,
                "counts": {
                    "platform": platform_count,
                    "agent": agent_count,
                    "total": platform_count + agent_count,
                },
                "lastActiveAt": g.last_active_at,
                "providers": g.providers,
                "continuity": {
                    "resumeable": g.resumeable,
                    "platformOnly": agent_count == 0,
                },
            })
        })
        .collect();

    json!({ "groups": groups_out })
}

// ── 新鲜度指纹（mtime + size）────────────────────────────────────────────

/// 单个会话源文件的新鲜度指纹：修改时间（毫秒）+ 字节长度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileFingerprint {
    pub mtime_ms: i64,
    pub len: u64,
}

impl FileFingerprint {
    fn of_metadata(meta: &fs::Metadata) -> Self {
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        Self {
            mtime_ms,
            len: meta.len(),
        }
    }

    /// 合并另一个文件：mtime 取较新，长度累加（依赖存在性另用 +1 标记区分空文件/缺失）。
    fn merge(&mut self, other: FileFingerprint) {
        self.mtime_ms = self.mtime_ms.max(other.mtime_ms);
        self.len = self.len.wrapping_add(other.len);
    }
}

/// 计算文件指纹；文件不存在 / 无权限时返回 `None`（调用方按“源缺失”跳过）。
pub(crate) fn fingerprint_of(path: &Path) -> Option<FileFingerprint> {
    fs::metadata(path).ok().map(|meta| FileFingerprint::of_metadata(&meta))
}

/// 计算主文件 + 额外依赖文件的合成指纹。依赖缺失不计入；存在但为空时额外 +1，
/// 使“依赖被删除”与“依赖是空文件”指纹不同。
fn fingerprint_with_deps(path: &Path, deps: &[PathBuf]) -> Option<FileFingerprint> {
    let mut fp = fingerprint_of(path)?;
    for dep in deps {
        if let Some(dep_fp) = fingerprint_of(dep) {
            fp.merge(dep_fp);
            fp.len = fp.len.wrapping_add(1);
        }
    }
    Some(fp)
}

/// SQLite 源（如 OpenCode `opencode.db`）的指纹：主库 + `-wal`（WAL 模式新写入先落 wal）。
fn sqlite_fingerprint(db: &Path) -> FileFingerprint {
    let mut fp = fingerprint_of(db).unwrap_or(FileFingerprint {
        mtime_ms: 0,
        len: 0,
    });
    if let Some(name) = db.file_name().and_then(|n| n.to_str()) {
        let wal = db.with_file_name(format!("{name}-wal"));
        if let Some(wal_fp) = fingerprint_of(&wal) {
            fp.merge(wal_fp);
        }
    }
    fp
}

// ── 列表索引缓存：避免每次刷新都全量逐行解析 1.2GB jsonl ──────────────────

struct CachedListEntry {
    fp: FileFingerprint,
    /// `None` = 已确认该文件不是会话（空 / 坏行 / 被跳过），负缓存避免重复全量解析。
    meta: Option<Value>,
}

struct ListIndexCache {
    entries: HashMap<PathBuf, CachedListEntry>,
}

impl ListIndexCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    fn get(&self, path: &Path, fp: FileFingerprint) -> Option<Option<Value>> {
        self.entries
            .get(path)
            .and_then(|entry| (entry.fp == fp).then(|| entry.meta.clone()))
    }

    fn put(&mut self, path: PathBuf, fp: FileFingerprint, meta: Option<Value>) {
        self.entries.insert(path, CachedListEntry { fp, meta });
    }

    /// 删除某 home 下已不在本次扫描集合中的条目（文件被删 / 移动），不影响其它 home。
    fn prune_under(&mut self, home: &Path, keep: &std::collections::HashSet<PathBuf>) {
        self.entries
            .retain(|path, _| !path.starts_with(home) || keep.contains(path));
    }

    fn remove(&mut self, path: &Path) {
        self.entries.remove(path);
    }
}

fn lock_list_cache() -> std::sync::MutexGuard<'static, ListIndexCache> {
    static CACHE: LazyLock<Mutex<ListIndexCache>> =
        LazyLock::new(|| Mutex::new(ListIndexCache::new()));
    CACHE.lock().unwrap_or_else(|poisoned| {
        let mut guard = poisoned.into_inner();
        guard.entries.clear();
        CACHE.clear_poison();
        guard
    })
}

// ── 详情解析缓存：同一会话重复打开 / 刷新时不重复解析大文件 ────────────────

/// 缓存键：(providerId, 规范化 sourcePath, sessionId)。jsonl 类 sessionId 为空。
type DetailCacheKey = (String, String, String);

struct CachedTranscript {
    fp: FileFingerprint,
    messages: Vec<Value>,
    meta: Option<Value>,
    /// 全部消息序列化后的字节估算（LRU 容量控制）。
    approx_bytes: usize,
}

impl CachedTranscript {
    fn new(fp: FileFingerprint, messages: Vec<Value>, meta: Option<Value>) -> Self {
        let approx_bytes = messages
            .iter()
            .map(|m| serde_json::to_vec(m).map(|b| b.len()).unwrap_or(0))
            .sum::<usize>()
            + meta
                .as_ref()
                .and_then(|m| serde_json::to_vec(m).map(|b| b.len()).ok())
                .unwrap_or(0);
        Self {
            fp,
            messages,
            meta,
            approx_bytes,
        }
    }
}

struct TranscriptCache {
    entries: VecDeque<(DetailCacheKey, Arc<CachedTranscript>)>,
    max_entries: usize,
    max_bytes: usize,
}

impl TranscriptCache {
    fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            max_entries,
            max_bytes,
        }
    }

    /// 命中返回缓存并移到队尾（LRU）；指纹不一致返回 `None` 并顺手移除旧项。
    fn get(&mut self, key: &DetailCacheKey, fp: FileFingerprint) -> Option<Arc<CachedTranscript>> {
        let index = self.entries.iter().position(|(k, _)| k == key)?;
        let (cached_key, entry) = self.entries.remove(index)?;
        if entry.fp != fp {
            return None;
        }
        let arc = Arc::clone(&entry);
        self.entries.push_back((cached_key, entry));
        Some(arc)
    }

    fn insert(&mut self, key: DetailCacheKey, entry: Arc<CachedTranscript>) {
        self.entries.retain(|(k, _)| k != &key);
        if entry.approx_bytes > self.max_bytes || self.max_entries == 0 {
            return;
        }
        self.entries.push_back((key, entry));
        let mut total: usize = self.entries.iter().map(|(_, e)| e.approx_bytes).sum();
        while self.entries.len() > self.max_entries || total > self.max_bytes {
            match self.entries.pop_front() {
                Some((_, evicted)) => total -= evicted.approx_bytes,
                None => break,
            }
        }
    }

    fn remove(&mut self, provider: &str, source: &str) {
        self.entries
            .retain(|(k, _)| !(k.0 == provider && k.1 == source));
    }
}

fn lock_detail_cache() -> std::sync::MutexGuard<'static, TranscriptCache> {
    static CACHE: LazyLock<Mutex<TranscriptCache>> = LazyLock::new(|| {
        Mutex::new(TranscriptCache::new(DETAIL_MAX_ENTRIES, DETAIL_MAX_BYTES))
    });
    CACHE.lock().unwrap_or_else(|poisoned| {
        let mut guard = poisoned.into_inner();
        guard.entries.clear();
        CACHE.clear_poison();
        guard
    })
}

/// 详情缓存最多保留的会话数。
const DETAIL_MAX_ENTRIES: usize = 6;
/// 详情缓存序列化字节上限（单会话超限则不缓存，避免 303MB 转录占满内存）。
const DETAIL_MAX_BYTES: usize = 128 * 1024 * 1024;

/// 缓存命中直接返回；未命中在锁外执行 `load`（解析大文件不阻塞其它会话），再写入。
fn detail_cache_get_or_load<F>(
    key: DetailCacheKey,
    fp: FileFingerprint,
    load: F,
) -> Result<Arc<CachedTranscript>, String>
where
    F: FnOnce() -> Result<(Vec<Value>, Option<Value>), String>,
{
    {
        let mut cache = lock_detail_cache();
        if let Some(hit) = cache.get(&key, fp) {
            return Ok(hit);
        }
    }
    let (messages, meta) = load()?;
    let entry = Arc::new(CachedTranscript::new(fp, messages, meta));
    #[cfg(test)]
    {
        let mut misses = DETAIL_PARSE_MISSES.lock().unwrap();
        *misses.entry(key.clone()).or_insert(0) += 1;
    }
    let mut cache = lock_detail_cache();
    cache.insert(key, Arc::clone(&entry));
    Ok(entry)
}

/// 对全量消息做 offset/limit 范围切片；返回 `(本页消息, 总数, 是否还有后续)`。
fn paginate_messages(
    messages: &[Value],
    offset: usize,
    limit: Option<usize>,
) -> (Vec<Value>, usize, bool) {
    let total = messages.len();
    let start = offset.min(total);
    let end = match limit {
        Some(n) => start.saturating_add(n).min(total),
        None => total,
    };
    let page = messages[start..end].to_vec();
    (page, total, end < total)
}

/// 组装详情响应：未分页时保持 `{messages, meta}` 旧形状；分页时附加 `total/hasMore`。
fn build_messages_response(
    entry: &Arc<CachedTranscript>,
    offset: usize,
    limit: Option<usize>,
    paginate: bool,
) -> Value {
    let meta = entry.meta.clone().unwrap_or(Value::Null);
    if !paginate {
        let messages = serde_json::to_value(&entry.messages).unwrap_or_else(|_| json!([]));
        return json!({ "messages": messages, "meta": meta });
    }
    let (page, total, has_more) = paginate_messages(&entry.messages, offset, limit);
    let messages = serde_json::to_value(&page).unwrap_or_else(|_| json!([]));
    json!({
        "messages": messages,
        "meta": meta,
        "total": total,
        "hasMore": has_more,
    })
}

#[cfg(test)]
static LIST_SCAN_MISSES: LazyLock<Mutex<HashMap<PathBuf, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
#[cfg(test)]
static DETAIL_PARSE_MISSES: LazyLock<Mutex<HashMap<DetailCacheKey, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// 递归收集目录下所有 `.jsonl` 普通文件（不跟随符号链接目录，深度上限 16 层防环）。
pub(crate) fn collect_jsonl_files(root: &Path, out: &mut Vec<PathBuf>) {
    collect_jsonl_files_depth(root, out, 0);
}

/// 文件名是否为会话转录：明文 `.jsonl`，或 dsh 的压缩 `.jsonl.zstd` / `.jsonl.zst`。
fn is_transcript_name(name: &str) -> bool {
    name.ends_with(".jsonl") || name.ends_with(".jsonl.zstd") || name.ends_with(".jsonl.zst")
}

fn collect_jsonl_files_depth(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 16 {
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return, // 目录不存在 / 无权限：当作空清单
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(ft) => ft,
            Err(_) => continue,
        };
        if file_type.is_dir() {
            collect_jsonl_files_depth(&path, out, depth + 1);
        } else if file_type.is_file() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if is_transcript_name(name) {
                out.push(path);
            }
        }
    }
}

/// 逐行读取 JSONL：空行 / 坏行跳过，回调收到解析成功的 [`Value`]。
pub(crate) fn for_each_jsonl<F: FnMut(&Value)>(path: &Path, mut f: F) -> std::io::Result<()> {
    let file = fs::File::open(path)?;
    let reader = BufReader::new(file);
    for line in reader.lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
            f(&value);
        }
    }
    Ok(())
}

/// 安全校验：`sourcePath` 必须是该 provider 扫描根内的 `.jsonl` 普通文件。
///
/// canonicalize 后做 [`Path::starts_with`] 组件级前缀校验：拒绝 `..` 越界、符号链接逃逸、
/// 扫描根之外的绝对路径，以及非 `.jsonl` 文件。根目录不存在（未安装该客户端）时直接报错。
pub(crate) fn resolve_within_roots(
    provider_id: &str,
    source_path: &str,
    home: &Path,
) -> Result<PathBuf, String> {
    resolve_within_roots_ex(provider_id, source_path, home, &["jsonl"])
}

/// 同 [`resolve_within_roots`]，但允许指定扩展名白名单（SQLite provider 传 `db/sqlite/sqlite3`）。
pub(crate) fn resolve_within_roots_ex(
    provider_id: &str,
    source_path: &str,
    home: &Path,
    allowed_exts: &[&str],
) -> Result<PathBuf, String> {
    let spec = provider_by_id(provider_id)
        .ok_or_else(|| format!("未知 provider：{provider_id}"))?;
    let roots: Vec<PathBuf> = (spec.roots)(home)
        .into_iter()
        .filter_map(|r| r.canonicalize().ok())
        .collect();
    if roots.is_empty() {
        return Err(format!("{provider_id} 的扫描目录不存在，无法校验会话路径"));
    }
    let target = PathBuf::from(source_path);
    let canonical = target
        .canonicalize()
        .map_err(|e| format!("会话文件不存在或无法访问：{e}"))?;
    if !canonical.is_file() {
        return Err("目标路径不是文件".to_string());
    }
    let ext_ok = canonical
        .extension()
        .and_then(|e| e.to_str())
        .map(|ext| {
            allowed_exts
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
        .unwrap_or(false);
    if !ext_ok {
        return Err(format!(
            "仅允许操作 {} 会话文件",
            allowed_exts.join("/")
        ));
    }
    let inside = roots.iter().any(|root| canonical.starts_with(root));
    if !inside {
        return Err("拒绝访问扫描根目录之外的路径".to_string());
    }
    Ok(canonical)
}

/// 防御性从常见会话 JSON 记录中提取模型名（供 SQLite 扫描器与未注册客户端守卫复用）。
///
/// 依次尝试：`message.model`（Claude 同构）、`api-request.params.model`、
/// 顶层 `model`（字符串或 `{id}` 对象，OpenCode V2 形态）、`modelID`（OpenCode V1 形态）。
/// 全部缺失 / 空白 / 占位符（`<...>`）时返回 `None`，调用方据此输出 `model: null`，不臆造。
pub(crate) fn extract_session_model(value: &Value) -> Option<String> {
    fn clean(raw: &str) -> Option<String> {
        let raw = raw.trim();
        if raw.is_empty() || raw.starts_with('<') {
            None
        } else {
            Some(raw.to_string())
        }
    }
    if let Some(model) = value
        .get("message")
        .and_then(|m| m.get("model"))
        .and_then(Value::as_str)
        .and_then(clean)
    {
        return Some(model);
    }
    if let Some(model) = value
        .get("api-request")
        .and_then(|a| a.get("params"))
        .and_then(|p| p.get("model"))
        .and_then(Value::as_str)
        .and_then(clean)
    {
        return Some(model);
    }
    if let Some(model) = value.get("model") {
        if let Some(name) = model.as_str().and_then(clean) {
            return Some(name);
        }
        if let Some(name) = model.get("id").and_then(Value::as_str).and_then(clean) {
            return Some(name);
        }
    }
    if let Some(model) = value.get("modelID").and_then(Value::as_str).and_then(clean) {
        return Some(model);
    }
    None
}

/// 列表入口（真实 home）。
pub fn list(payload: Value) -> Result<Value, String> {
    let region = payload
        .get("region")
        .and_then(Value::as_str)
        .and_then(Region::parse)
        .unwrap_or(Region::Cn);
    list_with_home(&home_dir(), region)
}

/// 列表核心：显式传入 home，便于单测用临时目录隔离。
///
/// 性能：jsonl 类 provider 的每个文件按 `(mtime, size)` 走进程级索引缓存
/// （[`lock_list_cache`]）。首次扫描全量逐行解析；之后刷新只做 `stat` + 缓存命中，
/// 不再重复解析 ~1.2GB 转录。缓存未命中的解析在锁外执行，不阻塞其它文件 / 会话。
fn list_with_home(home: &Path, region: Region) -> Result<Value, String> {
    let mut sessions: Vec<Value> = Vec::new();
    let mut providers_out: Vec<Value> = Vec::new();
    // 本次扫描实际枚举到的文件，用于清理本 home 下已删除文件的陈旧缓存。
    let mut scanned_paths: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();

    for spec in providers() {
        let mut count = 0usize;
        if let Some(scan_sqlite) = spec.scan_sqlite {
            // SQLite 类 provider（如 OpenCode）：一个库文件内有多条会话，由扫描器一次性返回。
            let metas = scan_sqlite(home)
                .into_iter()
                .map(|mut meta| {
                    enrich_resume(&mut meta, home);
                    meta
                })
                .collect::<Vec<Value>>();
            count = metas.len();
            sessions.extend(metas);
        } else if let Some(scan_file) = spec.scan_file {
            for root in (spec.roots)(home) {
                if !root.is_dir() {
                    continue;
                }
                let mut files = Vec::new();
                collect_jsonl_files(&root, &mut files);
                for file in files {
                    scanned_paths.insert(file.clone());
                    let deps = spec.list_cache_deps.map(|f| f(&file)).unwrap_or_default();
                    let Some(fp) = fingerprint_with_deps(&file, &deps) else {
                        // 枚举后被删除 / 无权限：跳过，不缓存。
                        continue;
                    };
                    let cached = {
                        let cache = lock_list_cache();
                        cache.get(&file, fp)
                    };
                    let meta = match cached {
                        Some(meta) => meta,
                        None => {
                            #[cfg(test)]
                            {
                                let mut misses = LIST_SCAN_MISSES.lock().unwrap();
                                *misses.entry(file.clone()).or_insert(0) += 1;
                            }
                            let own_len = fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
                            let parsed = scan_file(&file);
                            let parsed = match parsed {
                                Some(mut meta) => {
                                    if let Some(object) = meta.as_object_mut() {
                                        // 前端详情区已预留 sizeBytes 展示；顺手带上主文件字节数。
                                        object.insert("sizeBytes".into(), json!(own_len));
                                    }
                                    enrich_resume(&mut meta, home);
                                    Some(meta)
                                }
                                None => None,
                            };
                            let mut cache = lock_list_cache();
                            cache.put(file.clone(), fp, parsed.clone());
                            parsed
                        }
                    };
                    if let Some(meta) = meta {
                        sessions.push(meta);
                        count += 1;
                    }
                }
            }
        }
        // agy 额外索引源：conversation_summaries.db（转录文件缺失时的索引-only 会话）。
        // 与转录行按 sessionId 去重，转录行优先（对齐 cc-switch agy.rs:334-356 的
        // “index-only entry yields to a later root holding the transcript”）。
        if spec.id == agy::PROVIDER_ID {
            let mut known: std::collections::HashSet<String> = sessions
                .iter()
                .filter(|m| m.get("providerId").and_then(Value::as_str) == Some(agy::PROVIDER_ID))
                .filter_map(|m| m.get("sessionId").and_then(Value::as_str).map(str::to_string))
                .collect();
            for mut meta in agy::scan_index(home) {
                let id = meta
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if id.is_empty() || known.contains(&id) {
                    continue;
                }
                enrich_resume(&mut meta, home);
                known.insert(id);
                sessions.push(meta);
                count += 1;
            }
        }
        providers_out.push(json!({
            "providerId": spec.id,
            "label": spec.label,
            "count": count,
        }));
    }

    // 清理本 home 下已删除 / 移走文件的索引条目（按 home 前缀隔离，不影响其它 home）。
    {
        let mut cache = lock_list_cache();
        cache.prune_under(home, &scanned_paths);
    }

    // 按 lastActiveAt 倒序；缺失时回退 createdAt，再缺失排最后。
    sessions.sort_by(|a, b| {
        let ta = a
            .get("lastActiveAt")
            .and_then(Value::as_i64)
            .or_else(|| a.get("createdAt").and_then(Value::as_i64))
            .unwrap_or(0);
        let tb = b
            .get("lastActiveAt")
            .and_then(Value::as_i64)
            .or_else(|| b.get("createdAt").and_then(Value::as_i64))
            .unwrap_or(0);
        tb.cmp(&ta)
    });

    // 跨账本归并：先拉平台（WorkBuddy 客户端）会话账本，再与本机 Agent 会话按项目分组；
    // 平台账本读不动时降级为空平台行 + warning，不影响 Agent 列表本身。
    let (platform_rows, platform_warning) = platform_ledger_rows(region);
    let groups = merge_project_groups(&platform_rows, &sessions);

    let mut response = json!({
        "sessions": sessions,
        "providers": providers_out,
        "projectGroups": groups["groups"],
    });
    if let Some(warning) = platform_warning {
        response["warning"] = json!(warning);
    }
    Ok(response)
}

/// 桌面「在终端中续跑」的命令现算入口（Tauri 命令 `agent_sessions_resume_terminal` 调用）。
///
/// 安全口径：**只收 `providerId` / `sessionId`（可选 `region`）**，不接受前端传入的
/// 命令字符串。core 重新走列表扫描（带 mtime/size 缓存）定位该会话，再用内部
/// [`resume_command`] / agy CLI 槽位 resolver **现算不含 cwd 前缀的基础命令**，
/// 并回传 core 扫描到的 `projectDir` 作为唯一 cwd 来源（宿主侧再做 `is_dir` 校验）。
///
/// 返回 `{ providerId, sessionId, command, cwd }`；会话不存在 / 无稳定 CLI 契约时返回 `Err`。
pub fn resume_terminal_plan(payload: Value) -> Result<Value, String> {
    let provider_id = payload
        .get("providerId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let session_id = payload
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if provider_id.is_empty() || session_id.is_empty() {
        return Err("缺少 providerId / sessionId".to_string());
    }
    let region = payload
        .get("region")
        .and_then(Value::as_str)
        .and_then(Region::parse)
        .unwrap_or(Region::Cn);
    let home = home_dir();
    // 复用带缓存的列表扫描定位会话；平台台账合并结果在此被丢弃（续跑只关心 agent 会话 meta）。
    let list = list_with_home(&home, region)?;
    let sessions = list
        .get("sessions")
        .and_then(Value::as_array)
        .ok_or_else(|| "会话列表响应缺少 sessions".to_string())?;
    let meta = sessions
        .iter()
        .find(|item| {
            item.get("providerId").and_then(Value::as_str) == Some(provider_id.as_str())
                && item.get("sessionId").and_then(Value::as_str) == Some(session_id.as_str())
        })
        .ok_or_else(|| {
            format!("未找到会话 {provider_id}/{session_id}（可能已删除或扫描根已变化）")
        })?;

    let command = recompute_base_resume_command(meta, &home).ok_or_else(|| {
        "该会话没有稳定的 CLI 续跑命令（可能由对应客户端自管）".to_string()
    })?;
    let cwd = meta
        .get("projectDir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
        .map(str::to_string);
    Ok(json!({
        "providerId": provider_id,
        "sessionId": session_id,
        "command": command,
        "cwd": cwd,
    }))
}

/// 按会话 meta 现算**不含 cwd 前缀**的基础续跑命令。
///
/// 与 [`enrich_resume`] 走同一套 resolver，但不做 `with_cwd_prefix`：终端窗口的工作目录
/// 由宿主用独立 cwd（core 回传的 `projectDir`）设置，避免命令里重复 `Set-Location`。
/// agy 仅 CLI 槽位可续跑；其余统一走 [`resume_command`]（claude/codex 扫描器自带命令与
/// resolver 输出一致，这里一律由 resolver 现算，不盲信 meta 中可能陈旧的 `resumeCommand`）。
fn recompute_base_resume_command(meta: &Value, home: &Path) -> Option<String> {
    let provider = meta.get("providerId").and_then(Value::as_str).unwrap_or("");
    let id = meta.get("sessionId").and_then(Value::as_str).unwrap_or("");
    let source = meta.get("sourcePath").and_then(Value::as_str).unwrap_or("");
    if provider == agy::PROVIDER_ID {
        let slot = meta.get("slot").and_then(Value::as_str).unwrap_or("");
        if slot == "cli" && resume_safe_id(id) {
            return Some(format!("agy --conversation={id}"));
        }
        return None;
    }
    resume_command(provider, id, source, home)
}

/// 消息入口（真实 home）。
pub fn messages(payload: Value) -> Result<Value, String> {
    messages_with_home(payload, &home_dir())
}

fn messages_with_home(payload: Value, home: &Path) -> Result<Value, String> {
    let provider_id = payload
        .get("providerId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let source_path = payload
        .get("sourcePath")
        .and_then(Value::as_str)
        .unwrap_or("");
    if source_path.trim().is_empty() {
        return Err("缺少 sourcePath".to_string());
    }
    let spec = provider_by_id(provider_id)
        .ok_or_else(|| format!("未知 provider：{provider_id}"))?;

    // 可选范围读取：offset/limit 对归一化后的消息做切片；缺省 = 全量（旧协议兼容）。
    let session_id = payload
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let offset = payload
        .get("offset")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(0);
    let limit = payload
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    let paginate = offset > 0 || limit.is_some();

    // SQLite 类 provider：sourcePath 是库文件，sessionId 标识库内会话。
    if let Some(parse_sqlite) = spec.parse_sqlite_messages {
        let db_path =
            resolve_within_roots_ex(provider_id, source_path, home, &["db", "sqlite", "sqlite3"])?;
        let fp = sqlite_fingerprint(&db_path);
        let key = (
            provider_id.to_string(),
            db_path.to_string_lossy().into_owned(),
            session_id.clone(),
        );
        let transcript = detail_cache_get_or_load(key, fp, || {
            parse_sqlite(&db_path, &session_id)
        })?;
        return Ok(build_messages_response(
            &transcript,
            offset,
            limit,
            paginate,
        ));
    }

    let canonical = resolve_within_roots_ex(provider_id, source_path, home, &["jsonl", "zstd", "zst"])?;
    let parse_messages = spec
        .parse_messages
        .ok_or_else(|| format!("{provider_id} 不支持 jsonl 消息读取"))?;
    let fp = fingerprint_of(&canonical)
        .ok_or_else(|| "无法读取会话文件元信息（文件可能已被删除）".to_string())?;
    let key = (
        provider_id.to_string(),
        canonical.to_string_lossy().into_owned(),
        String::new(),
    );
    let transcript = detail_cache_get_or_load(key, fp, || parse_messages(&canonical))?;
    Ok(build_messages_response(
        &transcript,
        offset,
        limit,
        paginate,
    ))
}

/// 删除入口（真实 home）。失败也返回 `{ success: false, error }`，不向宿主抛 Err。
pub fn delete(payload: Value) -> Result<Value, String> {
    delete_with_home(payload, &home_dir())
}

fn delete_with_home(payload: Value, home: &Path) -> Result<Value, String> {
    let provider_id = payload
        .get("providerId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let source_path = payload
        .get("sourcePath")
        .and_then(Value::as_str)
        .unwrap_or("");
    if source_path.trim().is_empty() {
        return Ok(json!({ "success": false, "error": "缺少 sourcePath" }));
    }
    let spec = provider_by_id(provider_id)
        .ok_or_else(|| format!("未知 provider：{provider_id}"))?;
    // SQLite 类 provider（如 OpenCode 共享库）：交给专用处理器，通常安全拒绝、不删文件。
    if let Some(delete_handler) = spec.delete_handler {
        return delete_handler(&payload, home);
    }
    let canonical = match resolve_within_roots(provider_id, source_path, home) {
        Ok(path) => path,
        Err(error) => return Ok(json!({ "success": false, "error": error })),
    };
    match fs::remove_file(&canonical) {
        Ok(()) => {
            // 失效该会话的列表索引与详情解析缓存，避免删除后仍被缓存命中。
            lock_list_cache().remove(&canonical);
            lock_detail_cache().remove(provider_id, &canonical.to_string_lossy());
            // Claude 会话的附属目录 `<stem>/`（tool-results 等落盘文件）随主文件一并清理。
            if provider_id == claude::PROVIDER_ID {
                if let Err(error) = cleanup_claude_sidecar(&canonical, home) {
                    return Ok(json!({
                        "success": false,
                        "error": format!("主文件已删除，但附属目录清理失败：{error}"),
                    }));
                }
            }
            Ok(json!({ "success": true }))
        }
        Err(error) => Ok(json!({ "success": false, "error": format!("删除失败：{error}") })),
    }
}

/// 清理 Claude 会话同目录下的 `<stem>/` 附属目录（`<sessionId>/`，存放 tool-results 等）。
///
/// 安全口径与主文件一致：附属目录 canonicalize 后必须是 claude 扫描根**之内**的目录，
/// 且不等于扫描根本身（防止符号链接把清理带到根外）。目录不存在视为已清理。
fn cleanup_claude_sidecar(canonical: &Path, home: &Path) -> Result<(), String> {
    let Some(parent) = canonical.parent() else {
        return Ok(());
    };
    let Some(stem) = canonical.file_stem() else {
        return Ok(());
    };
    let sidecar = parent.join(stem);
    // symlink_metadata：悬空符号链接也能被发现（exists() 会返回 false）。
    if fs::symlink_metadata(&sidecar).is_err() {
        return Ok(());
    }
    let roots: Vec<PathBuf> = claude::roots(home)
        .into_iter()
        .filter_map(|root| root.canonicalize().ok())
        .collect();
    let resolved = sidecar
        .canonicalize()
        .map_err(|e| format!("附属目录无法访问：{e}"))?;
    if !resolved.is_dir() {
        // 非目录（例如同名普通文件 / 指向文件的链接）：不属于附属目录，跳过。
        return Ok(());
    }
    let inside = roots
        .iter()
        .any(|root| resolved.starts_with(root) && resolved.as_path() != root.as_path());
    if !inside {
        return Err("拒绝清理扫描根目录之外或扫描根本身的附属目录".to_string());
    }
    fs::remove_dir_all(&resolved).map_err(|e| format!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;
    use tempfile::tempdir;

    #[test]
    fn resolve_rejects_traversal_outside_roots_and_non_jsonl() {
        let dir = tempdir().unwrap();
        let home = dir.path();
        let claude_root = home.join(".claude").join("projects");
        fs::create_dir_all(&claude_root).unwrap();
        let inside = claude_root.join("sess.jsonl");
        fs::write(&inside, "").unwrap();

        // 扫描根内的 .jsonl 放行
        assert!(resolve_within_roots("claude", inside.to_str().unwrap(), home).is_ok());

        // 根外的 .jsonl（含 ../ 规范化后越界）拒绝
        let outside = home.join("outside.jsonl");
        fs::write(&outside, "").unwrap();
        assert!(resolve_within_roots("claude", outside.to_str().unwrap(), home).is_err());
        let traversal = claude_root.join("..").join("..").join("outside.jsonl");
        assert!(resolve_within_roots("claude", traversal.to_str().unwrap(), home).is_err());

        // 不存在的路径拒绝
        let missing = home.join("nope.jsonl");
        assert!(resolve_within_roots("claude", missing.to_str().unwrap(), home).is_err());

        // 未知 provider 拒绝
        assert!(resolve_within_roots("nope", inside.to_str().unwrap(), home).is_err());

        // 非 .jsonl 拒绝
        let txt = claude_root.join("a.txt");
        fs::write(&txt, "").unwrap();
        assert!(resolve_within_roots("claude", txt.to_str().unwrap(), home).is_err());
    }

    #[test]
    fn delete_removes_only_files_inside_roots() {
        let dir = tempdir().unwrap();
        let home = dir.path();
        let codex_root = home.join(".codex").join("sessions");
        fs::create_dir_all(&codex_root).unwrap();
        let inside = codex_root.join("rollout-x.jsonl");
        fs::write(&inside, "{}").unwrap();

        let result = delete_with_home(
            json!({ "providerId": "codex", "sessionId": "x", "sourcePath": inside.to_str().unwrap() }),
            home,
        )
        .unwrap();
        assert_eq!(result["success"], true);
        assert!(!inside.exists());

        // 越界删除被拒且文件保留
        let outside = home.join("keep.jsonl");
        fs::write(&outside, "{}").unwrap();
        let result = delete_with_home(
            json!({ "providerId": "codex", "sessionId": "x", "sourcePath": outside.to_str().unwrap() }),
            home,
        )
        .unwrap();
        assert_eq!(result["success"], false);
        assert!(outside.exists());
    }

    #[test]
    fn list_returns_empty_sessions_but_all_providers_when_roots_missing() {
        let dir = tempdir().unwrap();
        let value = list_with_home(dir.path(), Region::Cn).unwrap();
        assert_eq!(value["sessions"].as_array().unwrap().len(), 0);
        let providers = value["providers"].as_array().unwrap();
        let ids: Vec<&str> = providers
            .iter()
            .map(|p| p["providerId"].as_str().unwrap())
            .collect();
        assert!(ids.contains(&"claude"));
        assert!(ids.contains(&"codex"));
        assert!(ids.contains(&"gemini"));
        assert!(ids.contains(&"opencode"));
        assert!(providers.iter().all(|p| p["count"].as_u64() == Some(0)));
    }

    #[test]
    fn parse_ts_supports_ms_seconds_and_rfc3339() {
        assert_eq!(parse_ts(&json!(1_771_061_953_033_i64)), Some(1_771_061_953_033));
        assert_eq!(parse_ts(&json!(1_771_061_953_i64)), Some(1_771_061_953_000));
        assert_eq!(parse_ts(&json!("1970-01-01T00:00:01Z")), Some(1_000));
        assert_eq!(parse_ts(&json!("not-a-date")), None);
    }

    #[test]
    fn truncate_chars_counts_unicode() {
        assert_eq!(truncate_chars("abc", 10), "abc");
        assert_eq!(truncate_chars("中文字符串", 3), "中文字...");
        assert_eq!(truncate_chars("   ", 10), "");
    }

    #[test]
    fn delete_claude_removes_main_file_and_sidecar_directory() {
        let dir = tempdir().unwrap();
        let home = dir.path();
        let project = home.join(".claude").join("projects").join("proj-a");
        fs::create_dir_all(project.join("sess-1").join("tool-results")).unwrap();
        let main = project.join("sess-1.jsonl");
        fs::write(&main, "{}").unwrap();
        fs::write(project.join("sess-1").join("tool-results").join("r1.txt"), "x").unwrap();

        // 相邻的同名兄弟会话文件（无附属目录）不受影响。
        let sibling = project.join("sess-2.jsonl");
        fs::write(&sibling, "{}").unwrap();
        let sibling_sidecar = project.join("sess-2");
        fs::create_dir_all(&sibling_sidecar).unwrap();

        let result = delete_with_home(
            json!({ "providerId": "claude", "sessionId": "sess-1", "sourcePath": main.to_str().unwrap() }),
            home,
        )
        .unwrap();
        assert_eq!(result["success"], true);
        assert!(!main.exists());
        assert!(!project.join("sess-1").exists());
        // 其它会话及其附属目录完好。
        assert!(sibling.exists());
        assert!(sibling_sidecar.exists());
    }

    #[test]
    fn delete_claude_rejects_sidecar_escaping_scan_root() {
        let dir = tempdir().unwrap();
        let home = dir.path();
        let project = home.join(".claude").join("projects").join("proj-b");
        fs::create_dir_all(&project).unwrap();
        // 扫描根之外的目录：构造一个与 <stem> 同名的目录在根外，并用符号链接把附属目录指过去。
        let outside = home.join("outside-dir");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep.txt"), "keep").unwrap();
        let main = project.join("sess-3.jsonl");
        fs::write(&main, "{}").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, project.join("sess-3")).unwrap();
            let result = delete_with_home(
                json!({ "providerId": "claude", "sessionId": "sess-3", "sourcePath": main.to_str().unwrap() }),
                home,
            )
            .unwrap();
            assert_eq!(result["success"], false);
            assert!(!main.exists());
            // 根外目录没被清理。
            assert!(outside.join("keep.txt").exists());
        }
        #[cfg(not(unix))]
        {
            // Windows 下不依赖符号链接权限：仅验证无附属目录时删除主文件成功。
            let result = delete_with_home(
                json!({ "providerId": "claude", "sessionId": "sess-3", "sourcePath": main.to_str().unwrap() }),
                home,
            )
            .unwrap();
            assert_eq!(result["success"], true);
            assert!(!main.exists());
        }
    }

    #[test]
    fn providers_registry_exact_ids_locks_verified_clients() {
        let ids: Vec<String> = providers()
            .into_iter()
            .map(|p| p.id.to_string())
            .collect();
        // 已注册 provider 清单锁定顺序；新增 provider 需同步本断言与会话域前端 label 表。
        assert_eq!(
            ids,
            vec![
                "claude", "codex", "gemini", "opencode", "kimi", "zcode", "codebuddy",
                "copilot", "pi", "omp", "grokbuild", "mcode", "agy", "dsh",
            ]
        );
    }

    #[test]
    fn codebuddy_empty_projects_jsonl_and_candidate_shape_guard() {
        let dir = tempdir().unwrap();
        let home = dir.path();
        // 真机采样：~/.codebuddy/projects/**/*.jsonl 唯一文件为 0 字节。
        let cb = home.join(".codebuddy").join("projects").join("d-_01_ChatGPT");
        fs::create_dir_all(&cb).unwrap();
        let empty = cb.join("01a18188.jsonl");
        fs::write(&empty, "").unwrap();
        let mut records = 0usize;
        for_each_jsonl(&empty, |_| records += 1).unwrap();
        assert_eq!(records, 0);

        // 任务点名的候选结构（Claude 同构）在缺 model 时必须给 None（null 守卫），不臆造。
        let user_only = json!({"type":"user","message":{"role":"user","content":"hi"}});
        assert_eq!(extract_session_model(&user_only), None);
        let api_no_model = json!({"type":"api-request","api-request":{"params":{}}});
        assert_eq!(extract_session_model(&api_no_model), None);
        // 一旦真机出现 message.model，守卫函数能正确提取（为未来注册预留，不代表已注册）。
        let with_model = json!({"type":"assistant","message":{"model":"codebuddy-model-x"}});
        assert_eq!(
            extract_session_model(&with_model).as_deref(),
            Some("codebuddy-model-x")
        );
    }

    #[test]
    fn trae_inbox_event_envelope_has_no_session_model() {
        // 真机采样：Trae CN ModularData/ai-agent/inbox/<id>/next/messages.jsonl 是事件信封，
        // 仅含 message_id/source_event_id/digest/created_at_ms，无 model 字段。
        let envelope = json!({
            "schema_version": 1,
            "message_id": "02db29f44ef990ba80fe196a",
            "source_kind": "local_session",
            "source_chat_session_id": "6b0ea2b545f727bc66e9d8ca",
            "priority": "next",
            "created_at_ms": 1796185547272_i64,
            "digest": "bc4ddc21743b4224dad4a31acdd193fb4b45a8c3391f815ef41f6e66d7ecfdb6"
        });
        assert_eq!(extract_session_model(&envelope), None);
    }

    #[test]
    fn opencode_sqlite_provider_registered_and_empty_home_count_zero() {
        let dir = tempdir().unwrap();
        let value = list_with_home(dir.path(), Region::Cn).unwrap();
        let providers = value["providers"].as_array().unwrap();
        let opencode = providers
            .iter()
            .find(|p| p["providerId"] == "opencode")
            .unwrap();
        assert_eq!(opencode["label"], "OpenCode");
        assert_eq!(opencode["count"], 0);
        assert_eq!(value["sessions"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn fix6_unverified_clients_have_no_provider_null_guard() {
        // 第六轮§3 真机只读再调查（证据见 .tmp-review/fix6-B1.md）：
        // - trae：明文 global/workspace state.vscdb 仅模型目录与全局最近选择偏好
        //   （AI.agent.model.recent_user_selection_by_agent_label），三处 chat.ChatSessionStore.index
        //   均 entries:{}，ModularData/ai-agent/database.db 头非 SQLite 魔数（加密，不可只读解析）；
        // - cursor：仅 ~/.cursor 的 hooks/mcp/rules，%APPDATA%/%LOCALAPPDATA%/Programs 标准路径均不存在；
        // - qoder：~/.qoder、%APPDATA%/Qoder、%LOCALAPPDATA%/Qoder 均不存在。
        // 无稳定可配对字段 => 不注册 provider；provider_by_id 必须返回 None（null 守卫），不臆造扫描器。
        for id in ["trae", "cursor", "qoder"] {
            assert!(
                provider_by_id(id).is_none(),
                "{id} 无稳定会话 model 配对字段，不得注册 provider"
            );
        }
        // 已注册 provider 保持可查（防误删）；codebuddy 虽已注册扫描器，但会话 ↔ model 配对
        // 在本机仍未核实，meta.model 固定 null（见 agent_sessions_codebuddy.rs 头注释）。
        for id in [
            "claude", "codex", "gemini", "opencode", "kimi", "zcode", "codebuddy", "copilot",
            "pi", "omp", "grokbuild", "mcode", "agy", "dsh",
        ] {
            assert!(provider_by_id(id).is_some(), "{id} 应保持注册");
        }
    }

    // ── 会话查看修复：索引缓存 / 详情缓存 / 范围读取 / 并发 ──────────────────

    fn list_scan_misses(path: &Path) -> u64 {
        LIST_SCAN_MISSES
            .lock()
            .unwrap()
            .get(path)
            .copied()
            .unwrap_or(0)
    }

    fn detail_parse_misses(key: &DetailCacheKey) -> u64 {
        DETAIL_PARSE_MISSES
            .lock()
            .unwrap()
            .get(key)
            .copied()
            .unwrap_or(0)
    }

    #[test]
    fn list_index_cache_fingerprint_invalidation_negative_and_prune() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("s.jsonl");
        fs::write(&file, "{}\n").unwrap();
        let fp1 = fingerprint_of(&file).unwrap();

        let mut cache = ListIndexCache::new();
        // 未命中。
        assert!(cache.get(&file, fp1).is_none());
        // 正缓存命中。
        cache.put(file.clone(), fp1, Some(json!({ "sessionId": "s1" })));
        assert_eq!(
            cache.get(&file, fp1).and_then(|m| m.map(|v| v["sessionId"].as_str().unwrap().to_string())),
            Some("s1".to_string())
        );
        // 负缓存（None）也命中，避免空/坏文件重复全量解析。
        let empty = dir.path().join("empty.jsonl");
        fs::write(&empty, "").unwrap();
        let fp_empty = fingerprint_of(&empty).unwrap();
        cache.put(empty.clone(), fp_empty, None);
        assert_eq!(cache.get(&empty, fp_empty), Some(None));

        // 仅改 mtime（长度不变）也失效。
        let future = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        let f = fs::File::options().write(true).open(&file).unwrap();
        f.set_modified(future).unwrap();
        drop(f);
        let fp_mtime = fingerprint_of(&file).unwrap();
        assert_ne!(fp_mtime, fp1);
        assert!(cache.get(&file, fp_mtime).is_none());

        // 追加内容（size 变化）失效。
        fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap()
            .write_all(b"{\"x\":1}\n")
            .unwrap();
        let fp_size = fingerprint_of(&file).unwrap();
        assert_ne!(fp_size, fp_mtime);

        // prune_under：本 home 下不在 keep 集合的条目被清，其它 home（独立临时目录）保留。
        let other_dir = tempdir().unwrap();
        let other_file = other_dir.path().join("o.jsonl");
        fs::write(&other_file, "{}").unwrap();
        let fp_other = fingerprint_of(&other_file).unwrap();
        cache.put(other_file.clone(), fp_other, Some(json!({})));
        let mut keep = std::collections::HashSet::new();
        keep.insert(file.clone());
        cache.prune_under(dir.path(), &keep);
        assert!(cache.get(&empty, fp_empty).is_none(), "已删除/未枚举的本 home 条目应被清理");
        assert!(cache.get(&other_file, fp_other).is_some(), "其它 home 条目不得被误删");
    }

    #[test]
    fn list_cache_avoids_reparse_unchanged_and_invalidates_on_append() {
        let dir = tempdir().unwrap();
        let codex_root = dir.path().join(".codex").join("sessions");
        fs::create_dir_all(&codex_root).unwrap();
        let file = codex_root.join("rollout-2026-03-06T10-00-00-11111111-2222-3333-4444-555555555555.jsonl");
        let initial = [
            r#"{"type":"session_meta","timestamp":"2026-03-06T10:00:00Z","payload":{"id":"codex-cache-1","cwd":"/proj/cache"}}"#,
            r#"{"type":"response_item","timestamp":"2026-03-06T10:00:01Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"第一条用户消息"}]}}"#,
        ]
        .join("\n");
        fs::write(&file, initial).unwrap();

        // 首次：全量解析一次。
        let first = list_with_home(dir.path(), Region::Cn).unwrap();
        assert_eq!(first["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(list_scan_misses(&file), 1);

        // 第二次未变化：缓存命中，不再解析。
        let second = list_with_home(dir.path(), Region::Cn).unwrap();
        assert_eq!(second["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(list_scan_misses(&file), 1, "未变化文件不得重复全量解析");

        // 追加一条新的用户消息（mtime/size 变化）：失效重扫，摘要（取最后一条 user 文本）更新。
        let appended = r#"{"type":"response_item","timestamp":"2026-03-06T10:00:02Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"追加的用户提问"}]}}"#;
        fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap()
            .write_all(format!("\n{appended}").as_bytes())
            .unwrap();
        let third = list_with_home(dir.path(), Region::Cn).unwrap();
        assert_eq!(third["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(list_scan_misses(&file), 2, "文件变更后应失效重扫");
        let summary = third["sessions"][0]["summary"].as_str().unwrap_or("");
        assert!(summary.contains("追加的用户提问"), "摘要应反映最新 user 记录：{summary}");
        assert_eq!(third["sessions"][0]["sizeBytes"].as_u64(), Some(fs::metadata(&file).unwrap().len()));
    }

    #[test]
    fn list_large_synthetic_file_skips_bad_lines_and_scans_archive() {
        let dir = tempdir().unwrap();
        let sessions = dir.path().join(".codex").join("sessions").join("2026").join("03").join("06");
        let archived = dir.path().join(".codex").join("archived_sessions");
        fs::create_dir_all(&sessions).unwrap();
        fs::create_dir_all(&archived).unwrap();

        // 合成 ~20k 行（约 2-3MB）有效转录，夹杂坏行 / 空行。
        let mut big = String::new();
        for i in 0..20_000u32 {
            let role = if i % 2 == 0 { "user" } else { "assistant" };
            let text = format!("消息编号 {i} 的正文内容，用于压测全量解析与缓存。");
            big.push_str(&format!(
                r#"{{"type":"response_item","timestamp":"2026-03-06T10:00:{:02}Z","payload":{{"type":"message","role":"{role}","content":[{{"type":"input_text","text":"{text}"}}]}}}}"#,
                i % 60
            ));
            big.push('\n');
            if i % 500 == 0 {
                big.push_str("{this-is-not-json\n\n");
            }
        }
        let big_file = sessions.join("rollout-big.jsonl");
        fs::write(&big_file, big).unwrap();

        // 空文件：不产出会话。
        fs::write(sessions.join("empty.jsonl"), "").unwrap();
        // 归档目录里的有效会话。
        let arch_file = archived.join("rollout-2026-01-01T00-00-00-00000000-0000-0000-0000-000000000000.jsonl");
        fs::write(
            &arch_file,
            r#"{"type":"session_meta","payload":{"id":"arch-1","cwd":"/p"}}"#,
        )
        .unwrap();

        let value = list_with_home(dir.path(), Region::Cn).unwrap();
        let sessions_out = value["sessions"].as_array().unwrap();
        assert_eq!(sessions_out.len(), 2, "大文件 + 归档各一条，空文件被跳过");
        let big_meta = sessions_out
            .iter()
            .find(|s| s["sourcePath"].as_str().unwrap().contains("rollout-big"))
            .unwrap();
        assert!(big_meta["messageCount"].as_u64().unwrap() > 10_000);

        // 第二次列表命中缓存（大文件不再逐行解析）。
        let misses_before = list_scan_misses(&big_file);
        let _ = list_with_home(dir.path(), Region::Cn).unwrap();
        assert_eq!(list_scan_misses(&big_file), misses_before);
    }

    #[test]
    fn messages_detail_cache_hit_invalidates_on_append_and_paginates() {
        let dir = tempdir().unwrap();
        let project = dir.path().join(".claude").join("projects").join("p");
        fs::create_dir_all(&project).unwrap();
        let file = project.join("sess-detail.jsonl");
        let records = [
            r#"{"type":"user","sessionId":"d1","timestamp":"2026-03-06T10:00:00Z","message":{"role":"user","content":"问题一"}}"#,
            r#"{"type":"assistant","sessionId":"d1","timestamp":"2026-03-06T10:00:01Z","message":{"role":"assistant","content":[{"type":"text","text":"回答一"}]}}"#,
            r#"{"type":"user","sessionId":"d1","timestamp":"2026-03-06T10:00:02Z","message":{"role":"user","content":"问题二"}}"#,
            r#"{"type":"assistant","sessionId":"d1","timestamp":"2026-03-06T10:00:03Z","message":{"role":"assistant","content":[{"type":"text","text":"回答二"}]}}"#,
            r#"{"type":"user","sessionId":"d1","timestamp":"2026-03-06T10:00:04Z","message":{"role":"user","content":"问题三"}}"#,
        ]
        .join("\n");
        fs::write(&file, records).unwrap();
        let key = (
            "claude".to_string(),
            file.canonicalize().unwrap().to_string_lossy().into_owned(),
            String::new(),
        );

        // 全量：5 条，旧形状无 total。
        let full = messages_with_home(
            json!({ "providerId": "claude", "sourcePath": file.to_string_lossy() }),
            dir.path(),
        )
        .unwrap();
        assert_eq!(full["messages"].as_array().unwrap().len(), 5);
        assert!(full.get("total").is_none(), "缺省分页参数必须保持旧响应形状");
        assert_eq!(detail_parse_misses(&key), 1);

        // 再次打开：详情缓存命中。
        let again = messages_with_home(
            json!({ "providerId": "claude", "sourcePath": file.to_string_lossy() }),
            dir.path(),
        )
        .unwrap();
        assert_eq!(again["messages"].as_array().unwrap().len(), 5);
        assert_eq!(detail_parse_misses(&key), 1);

        // limit=2：只回前 2 条 + total/hasMore。
        let page1 = messages_with_home(
            json!({ "providerId": "claude", "sourcePath": file.to_string_lossy(), "limit": 2 }),
            dir.path(),
        )
        .unwrap();
        assert_eq!(page1["messages"].as_array().unwrap().len(), 2);
        assert_eq!(page1["total"].as_u64(), Some(5));
        assert_eq!(page1["hasMore"].as_bool(), Some(true));

        // offset=4,limit=2：只剩 1 条。
        let page2 = messages_with_home(
            json!({ "providerId": "claude", "sourcePath": file.to_string_lossy(), "offset": 4, "limit": 2 }),
            dir.path(),
        )
        .unwrap();
        assert_eq!(page2["messages"].as_array().unwrap().len(), 1);
        assert_eq!(page2["hasMore"].as_bool(), Some(false));

        // 追加新记录后详情缓存失效。
        let appended = r#"
{"type":"assistant","sessionId":"d1","timestamp":"2026-03-06T10:00:05Z","message":{"role":"assistant","content":[{"type":"text","text":"回答三"}]}}"#;
        fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap()
            .write_all(appended.as_bytes())
            .unwrap();
        let refreshed = messages_with_home(
            json!({ "providerId": "claude", "sourcePath": file.to_string_lossy() }),
            dir.path(),
        )
        .unwrap();
        assert_eq!(refreshed["messages"].as_array().unwrap().len(), 6);
        assert_eq!(detail_parse_misses(&key), 2);
    }

    #[test]
    fn concurrent_list_and_messages_are_safe() {
        let dir = tempdir().unwrap();
        let root = dir.path().join(".claude").join("projects").join("p");
        fs::create_dir_all(&root).unwrap();
        let file = root.join("sess-conc.jsonl");
        let mut lines = String::new();
        for i in 0..200u32 {
            lines.push_str(&format!(
                r#"{{"type":"user","sessionId":"c","timestamp":"2026-03-06T10:00:{:02}Z","message":{{"role":"user","content":"并发消息 {i}"}}}}"#,
                i % 60
            ));
            lines.push('\n');
        }
        fs::write(&file, lines).unwrap();

        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for _ in 0..8 {
                let home = dir.path().to_path_buf();
                handles.push(scope.spawn(move || list_with_home(&home, Region::Cn).unwrap()));
            }
            for _ in 0..8 {
                let home = dir.path().to_path_buf();
                let path = file.clone();
                handles.push(scope.spawn(move || {
                    messages_with_home(
                        json!({ "providerId": "claude", "sourcePath": path.to_string_lossy() }),
                        &home,
                    )
                    .unwrap()
                }));
            }
            for handle in handles {
                let value = handle.join().unwrap();
                assert!(value["sessions"].is_array() || value["messages"].is_array());
            }
        });

        // 并发结束后缓存仍可用、计数一致。
        let value = list_with_home(dir.path(), Region::Cn).unwrap();
        assert_eq!(value["sessions"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn detail_cache_lru_evicts_by_count_and_bytes_and_skips_oversized() {
        let mut cache = TranscriptCache::new(2, 100);
        let fp = FileFingerprint { mtime_ms: 1, len: 1 };
        let entry = |bytes: usize| {
            Arc::new(CachedTranscript {
                fp,
                messages: Vec::new(),
                meta: None,
                approx_bytes: bytes,
            })
        };
        cache.insert(("c".into(), "a".into(), String::new()), entry(60));
        cache.insert(("c".into(), "b".into(), String::new()), entry(30));
        cache.insert(("c".into(), "c".into(), String::new()), entry(30));
        // 超条数：最旧的 a 被淘汰，b/c 保留。
        assert!(cache.get(&("c".into(), "a".into(), String::new()), fp).is_none());
        assert!(cache.get(&("c".into(), "b".into(), String::new()), fp).is_some());
        assert!(cache.get(&("c".into(), "c".into(), String::new()), fp).is_some());

        // 超字节上限的单会话不缓存。
        cache.insert(("c".into(), "huge".into(), String::new()), entry(101));
        assert!(cache.get(&("c".into(), "huge".into(), String::new()), fp).is_none());

        // remove 按 provider+source 清理。
        cache.remove("c", "b");
        assert!(cache.get(&("c".into(), "b".into(), String::new()), fp).is_none());
        assert!(cache.get(&("c".into(), "c".into(), String::new()), fp).is_some());
    }

    #[test]
    fn sqlite_fingerprint_includes_wal_file() {
        let dir = tempdir().unwrap();
        let db = dir.path().join("opencode.db");
        fs::write(&db, b"sqlite-main").unwrap();
        let before = sqlite_fingerprint(&db);
        assert_eq!(before.len, 11);
        fs::write(dir.path().join("opencode.db-wal"), b"wal-data").unwrap();
        let after = sqlite_fingerprint(&db);
        assert!(after.len > before.len, "WAL 写入必须并入指纹");
        assert_ne!(after, before);
    }

    #[test]
    fn resume_command_follows_provider_cli_contracts() {
        let home = Path::new("/home/user");
        let cmd = |provider: &str, id: &str, source: &str| resume_command(provider, id, source, home);

        // id 形态契约（对齐 cc-switch 2026-12 参考实现）。
        assert_eq!(cmd("claude", "sess-1", "/x.jsonl").as_deref(), Some("claude --resume sess-1"));
        assert_eq!(cmd("codex", "codex-1", "/x.jsonl").as_deref(), Some("codex resume codex-1"));
        assert_eq!(cmd("gemini", "g-1", "/x.jsonl").as_deref(), Some("gemini --resume g-1"));
        assert_eq!(cmd("opencode", "oc-1", "/x.db").as_deref(), Some("opencode -s oc-1"));
        assert_eq!(cmd("codebuddy", "cb-1", "/x.jsonl").as_deref(), Some("codebuddy --resume cb-1"));
        assert_eq!(cmd("copilot", "cp-1", "/x.jsonl").as_deref(), Some("copilot --resume=cp-1"));
        assert_eq!(cmd("pi", "p1", "C:/pi/agent/sessions/sess-1.jsonl").as_deref(),
            Some("pi --session C:/pi/agent/sessions/sess-1.jsonl"));
        let omp = cmd("omp", "o1", "C:/omp/agent/sessions/sess-1.jsonl").expect("omp 应给出命令");
        assert!(omp.contains("omp --resume"), "{omp}");
        assert!(omp.contains("PI_CODING_AGENT_DIR"), "{omp}");
        assert!(omp.contains("OMP_PROFILE"), "{omp}");
        assert_eq!(cmd("grokbuild", "gr-1", "/x.jsonl").as_deref(), Some("grok --resume gr-1"));

        // kimi / mcode 带数据目录环境变量前缀；目录分隔符随平台，断言拆成环境变量名 / 数据目录 / 子命令三段。
        let kimi = cmd("kimi", "k-1", "/x/wire.jsonl").expect("kimi 应给出命令");
        assert!(kimi.contains("KIMI_CODE_HOME"), "{kimi}");
        assert!(kimi.contains(".kimi-code"), "{kimi}");
        assert!(kimi.contains("kimi --session k-1"), "{kimi}");
        let mcode = cmd("mcode", "mc-1", "/x/state.sqlite").expect("mcode 应给出命令");
        assert!(mcode.contains("MINIMAX_DATA_DIR"), "{mcode}");
        assert!(mcode.contains(".minimax"), "{mcode}");
        assert!(mcode.contains("mcode --session mc-1"), "{mcode}");

        // 无稳定契约 / 槽位未知的 provider：诚实返回 None（agy CLI 槽位命令由 enrich_resume 按 meta 槽位拼装）。
        assert!(cmd("agy", "ag-1", "/x.jsonl").is_none());
        assert!(cmd("zcode", "z-1", "/x.db").is_none());
        assert!(cmd("dsh", "d-1", "/x/session.v4.jsonl").is_none());
        assert!(cmd("unknown", "u-1", "/x.jsonl").is_none());

        // 非法 / 空白标识：不伪造命令。
        assert!(cmd("claude", "  ", "/x.jsonl").is_none());
        assert!(cmd("claude", "sess 1; rm -rf /", "/x.jsonl").is_none());
        assert!(cmd("pi", "p1", "").is_none());
    }

    #[test]
    fn omp_resume_prefix_carries_profile_and_agent_dir() {
        let home = Path::new("/home/user");
        let old = std::env::var("OMP_PROFILE").ok();
        std::env::set_var("OMP_PROFILE", "work");
        let command = omp_resume_command("C:/omp/sess-1.jsonl", home);
        match old {
            Some(old) => std::env::set_var("OMP_PROFILE", old),
            None => std::env::remove_var("OMP_PROFILE"),
        }
        let command = command.expect("omp 应给出命令");
        assert!(command.contains("OMP_PROFILE"), "{command}");
        assert!(command.contains("PI_PROFILE"), "{command}");
        assert!(command.contains("work"), "{command}");
        assert!(command.contains("PI_CODING_AGENT_DIR"), "{command}");
        assert!(command.contains("omp --resume"), "{command}");
    }

    #[test]
    fn omp_active_profile_validates_shape_and_reserved_names() {
        assert_eq!(omp_active_profile_from(Some("work")), Some("work".to_string()));
        assert_eq!(omp_active_profile_from(Some("a.b-c_d")), Some("a.b-c_d".to_string()));
        assert_eq!(omp_active_profile_from(Some("default")), None);
        assert_eq!(omp_active_profile_from(Some("  ")), None);
        assert_eq!(omp_active_profile_from(Some("CON")), None);
        assert_eq!(omp_active_profile_from(Some("com1")), None);
        assert_eq!(omp_active_profile_from(Some("LPT9")), None);
        assert_eq!(omp_active_profile_from(Some("work.")), None);
        assert_eq!(omp_active_profile_from(Some("UPPER")), None);
        assert_eq!(omp_active_profile_from(Some(&"a".repeat(65))), None);
        assert_eq!(omp_active_profile_from(None), None);
    }

    #[test]
    fn omp_session_roots_for_honors_absolute_and_relative_session_dir() {
        let agent = Path::new("/home/u/.omp/agent");
        // 无环境覆盖：<agent>/sessions。
        assert_eq!(
            omp_session_roots_for(None, agent),
            vec![PathBuf::from("/home/u/.omp/agent/sessions")]
        );
        // 绝对 session 目录直接作为根（Flat 布局）。
        assert_eq!(
            omp_session_roots_for(Some(Path::new("D:/omp-sessions")), agent),
            vec![PathBuf::from("D:/omp-sessions")]
        );
        // 相对 session 目录需要项目上下文：全局扫描不臆造根。
        assert!(omp_session_roots_for(Some(Path::new("sessions")), agent).is_empty());
        // 空白相对路径同样需要项目上下文，不臆造全局根。
        assert!(omp_session_roots_for(Some(Path::new("  ")), agent).is_empty());
    }

    #[test]
    fn resume_command_prepends_project_dir_prefix() {
        let command = with_cwd_prefix("claude --resume x", Some("/proj/demo"));
        #[cfg(windows)]
        {
            assert!(command.starts_with("Set-Location '/proj/demo'; "), "{command}");
        }
        #[cfg(not(windows))]
        {
            assert!(command.starts_with("cd '/proj/demo' && "), "{command}");
        }
        assert!(command.contains("claude --resume x"), "{command}");

        // 目录为空则原样返回，不补前缀。
        let plain = with_cwd_prefix("claude --resume x", Some("  "));
        assert_eq!(plain, "claude --resume x");
    }

    #[test]
    fn merge_project_groups_combines_platform_and_agent_rows() {
        let platform = vec![
            json!({ "id": "wb-1", "title": "平台会话", "cwd": "D:/WorkBuddy/workbuddy-switch", "updatedAt": 1000 }),
            json!({ "id": "wb-2", "title": "另一项目", "cwd": "D:/Other/proj", "updatedAt": 500 }),
        ];
        let agents = vec![
            json!({
                "providerId": "claude", "sessionId": "c-1", "title": "Claude 会话",
                "projectDir": "D:\\WorkBuddy\\workbuddy-switch", "lastActiveAt": 2000,
                "resumeCommand": "claude --resume c-1",
            }),
            json!({
                "providerId": "codex", "sessionId": "x-1", "title": "Codex 会话",
                "projectDir": "D:\\WorkBuddy\\workbuddy-switch", "lastActiveAt": 1500,
            }),
            json!({
                "providerId": "dsh", "sessionId": "d-1", "title": "DSH 会话",
                "projectDir": "D:/Other/proj", "lastActiveAt": 1200,
            }),
        ];

        let groups = merge_project_groups(&platform, &agents)["groups"].clone();
        let groups = groups.as_array().unwrap();
        // 两个项目分组；按 lastActiveAt 倒序：workbuddy-switch(2000) 在前。
        assert_eq!(groups.len(), 2);
        let main = &groups[0];
        assert_eq!(main["projectDir"], "D:/WorkBuddy/workbuddy-switch");
        assert_eq!(main["counts"]["platform"], 1);
        assert_eq!(main["counts"]["agent"], 2);
        assert_eq!(main["counts"]["total"], 3);
        assert_eq!(main["continuity"]["resumeable"], true);
        assert_eq!(main["continuity"]["platformOnly"], false);
        assert!(main["providers"].as_array().unwrap().contains(&json!("claude")));
        assert!(main["providers"].as_array().unwrap().contains(&json!("codex")));

        let other = &groups[1];
        assert_eq!(other["counts"]["platform"], 1);
        assert_eq!(other["counts"]["agent"], 1);
        assert_eq!(other["continuity"]["resumeable"], false);
        assert_eq!(other["continuity"]["platformOnly"], false);
    }

    #[test]
    fn platform_rows_from_ledger_maps_fields_and_drops_empty_cwd() {
        let resp = json!({
            "sessions": [
                { "id": "wb-1", "title": "平台会话", "cwd": "D:/WorkBuddy/proj", "updatedAt": 1000, "hasHistory": true, "sizeBytes": 12 },
                { "id": "wb-2", "title": "空工作目录", "cwd": "   ", "updatedAt": 500 },
                { "id": "wb-3", "title": "缺字段行", "cwd": "D:/Other" },
            ],
            "source": "db",
        });
        let rows = platform_rows_from_ledger(&resp);
        assert_eq!(rows.len(), 2, "空 / 空白 cwd 的行无法归组，丢弃");
        assert_eq!(rows[0]["id"], "wb-1");
        assert_eq!(rows[0]["cwd"], "D:/WorkBuddy/proj");
        assert_eq!(rows[0]["updatedAt"], 1000);
        assert_eq!(rows[0]["hasHistory"], true);
        assert_eq!(rows[1]["id"], "wb-3");
        assert_eq!(rows[1]["updatedAt"], 0);
        assert_eq!(rows[1]["hasHistory"], false);
    }

    #[test]
    fn list_response_carries_agent_project_groups_and_resume_command() {
        let dir = tempdir().unwrap();
        let project = dir.path().join(".claude").join("projects").join("proj-a");
        fs::create_dir_all(&project).unwrap();
        let file = project.join("sess-grp.jsonl");
        fs::write(
            &file,
            r#"{"type":"user","sessionId":"grp-1","cwd":"/proj/demo","message":{"role":"user","content":"项目会话"}}"#,
        )
        .unwrap();

        let value = list_with_home(dir.path(), Region::Cn).unwrap();
        let groups = value["projectGroups"].as_array().unwrap();
        // 平台账本在开发机上可能带真实平台会话行；按本 fixture 的 cwd 定位项目组，不假设组数。
        let grp = groups
            .iter()
            .find(|g| g["projectDir"] == "/proj/demo")
            .expect("应按 cwd 归出项目组");
        assert_eq!(grp["counts"]["agent"], 1);
        // 列表 meta 已补 resumeCommand（claude 契约）。
        let meta = &value["sessions"][0];
        assert_eq!(meta["resumeCommand"], "claude --resume grp-1");
    }
}
