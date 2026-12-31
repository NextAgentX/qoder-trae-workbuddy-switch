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
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::config::home_dir;
use super::region::Region;
use super::session;

#[path = "agent_sessions_content.rs"]
mod content;
#[path = "agent_sessions_search_index.rs"]
mod search_index;
#[path = "agent_sessions_settings.rs"]
mod settings;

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
    /// 全量扫描并保留增量续扫状态：返回 `(列表 meta, 私有状态 JSON)`；有状态 provider（codex）
    /// 用于追加写入的活跃会话下次只扫尾部，其余 provider 为 `None`。
    pub scan_with_state: Option<fn(path: &Path) -> Option<(Value, Value)>>,
    /// 增量追加扫描：基于旧状态从旧长度偏移读取新增行，返回 `(meta, 新状态)`；不可增量时
    /// 返回 `None` 回退全量。
    pub scan_incremental:
        Option<fn(path: &Path, old_state: &Value, old_len: u64) -> Option<(Value, Value)>>,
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
            scan_with_state: None,
            scan_incremental: None,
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
            scan_with_state: Some(codex::scan_with_state),
            scan_incremental: Some(codex::scan_incremental),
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
            scan_with_state: None,
            scan_incremental: None,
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
            scan_with_state: None,
            scan_incremental: None,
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
            scan_with_state: None,
            scan_incremental: None,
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
            scan_with_state: None,
            scan_incremental: None,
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
            scan_with_state: None,
            scan_incremental: None,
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
            scan_with_state: None,
            scan_incremental: None,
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
            scan_with_state: None,
            scan_incremental: None,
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
            scan_with_state: None,
            scan_incremental: None,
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
            scan_with_state: None,
            scan_incremental: None,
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
            scan_with_state: None,
            scan_incremental: None,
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
            scan_with_state: None,
            scan_incremental: None,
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
            scan_with_state: None,
            scan_incremental: None,
        },
    ]
}

/// 已登记 provider 的 id 清单（A1 客户端能力表派生用；顺序即前端 chip 顺序）。
pub fn provider_ids() -> Vec<&'static str> {
    providers().into_iter().map(|spec| spec.id).collect()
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

/// OMP 启动环境变量前缀（不含子命令）：按参考 `omp_config` 派生 profile / agent 目录，
/// 并清掉继承来的 GUI 配置 / 会话 / XDG 目录（透传当前环境值，缺省即空）。只做命令计划，不 spawn。
fn omp_env_prefix(home: &Path) -> String {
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
        assigns
            .iter()
            .map(|(k, v)| format!("$env:{k} = '{}'", v.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join("; ")
    }
    #[cfg(not(windows))]
    {
        assigns
            .iter()
            .map(|(k, v)| format!("{k}={}", sh_quote(v)))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// OMP 续跑命令（带环境变量前缀）。只做命令计划，不 spawn。
fn omp_resume_command(source: &str, home: &Path) -> Option<String> {
    let prefix = omp_env_prefix(home);
    #[cfg(windows)]
    {
        Some(format!(
            "{prefix}; omp --resume '{}'",
            source.replace('\'', "''")
        ))
    }
    #[cfg(not(windows))]
    {
        Some(format!("{prefix} omp --resume {}", sh_quote(source)))
    }
}

/// C3 S2：可「在新会话中打开」的目标 Agent 注册表（`providerId`, 展示用启动命令名）。
///
/// 收录口径：有公开、稳定的 CLI 新会话入口（不带 `--resume`，不碰其会话库）。
/// - `grokbuild` 的 CLI 叫 `grok`；`kimi` / `mcode` 启动时附带数据目录环境变量；
/// - `agy` 明确不做程序化启动（合规阻断，见 `docs/specs/AGENT-SWITCH-DESIGN-2026-12.md`）；
/// - `zcode` / `dsh` 无稳定公开 CLI 契约，亦不收录。
///
/// 前端 `agent-switch-targets.ts` 与本表通过黄金文件
/// `tests/golden/session-open-targets.json` 对拍；新增目标必须同步更新两边。
pub const SESSION_OPEN_TARGETS: &[(&str, &str)] = &[
    ("claude", "claude"),
    ("codex", "codex"),
    ("gemini", "gemini"),
    ("opencode", "opencode"),
    ("kimi", "kimi"),
    ("codebuddy", "codebuddy"),
    ("copilot", "copilot"),
    ("pi", "pi"),
    ("omp", "omp"),
    ("grokbuild", "grok"),
    ("mcode", "mcode"),
];

/// C3 S3：逐 Agent 核对后，**公开接口允许「导入为新会话」**的目标。
///
/// 2026-12-27 核对结论：Claude Code / Codex / Gemini CLI / OpenCode / Kimi CLI /
/// CodeBuddy / Copilot / Pi / OMP / Grok Build / MCode 均未提供把任意转录导入为
/// 原生会话的公开 API；唯一“导入”路径是写入各 Agent 私有会话目录，明确禁止。
/// 因此本表为空：UI 不提供导入控件，只保留引导 prompt 方式；未来某 Agent 公开
/// 导入接口后再在这里登记（同时更新黄金文件与前端能力判断）。
pub const SESSION_IMPORT_TARGETS: &[&str] = &[];

/// C3 S2：按目标 provider 现算**新会话**启动命令（绝不带 `--resume`，不碰源会话）。
///
/// 无公开 CLI 新会话入口的 provider（agy / zcode / dsh / 未知 id）返回 `None`，
/// 前端据此只对可启动 Agent 显示「打开」按钮，不臆造命令。
pub fn open_target_command(provider_id: &str, home: &Path) -> Option<String> {
    match provider_id.trim() {
        "claude" => Some("claude".to_string()),
        "codex" => Some("codex".to_string()),
        "gemini" => Some("gemini".to_string()),
        "opencode" => Some("opencode".to_string()),
        "kimi" => {
            let dir = ps_quote_dir(&home.join(".kimi-code"));
            #[cfg(windows)]
            {
                Some(format!("$env:KIMI_CODE_HOME = '{dir}'; kimi"))
            }
            #[cfg(not(windows))]
            {
                Some(format!("env KIMI_CODE_HOME={dir} kimi"))
            }
        }
        "codebuddy" => Some("codebuddy".to_string()),
        "copilot" => Some("copilot".to_string()),
        "pi" => Some("pi".to_string()),
        "omp" => Some(format!("{} omp", omp_env_prefix(home))),
        "grokbuild" => Some("grok".to_string()),
        "mcode" => {
            let dir = ps_quote_dir(&home.join(".minimax"));
            #[cfg(windows)]
            {
                Some(format!("$env:MINIMAX_DATA_DIR = '{dir}'; mcode"))
            }
            #[cfg(not(windows))]
            {
                Some(format!("env MINIMAX_DATA_DIR={dir} mcode"))
            }
        }
        _ => None,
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

/// 平台账本进程级缓存：按 `region + uid + 源指纹` 复用。
///
/// 源指纹随数据来源切换：
/// - db 可读：`workbuddy.db(mtime, len)`；
/// - db 缺失 / 为空走 `projects/**/*.jsonl` 回退：回退源文件集轻量指纹
///   （`文件数量, 总字节, 最大 mtime`，两层目录，与 `scan_sessions_from_jsonl_for` 口径对齐）。
/// 任一源变更即失效重取。
#[allow(clippy::doc_lazy_continuation)]
struct LedgerCache {
    region: Region,
    uid: String,
    source: String,
    db_fp: Option<(i64, u64)>,
    fb_fp: (usize, u64, i64),
    resp: Value,
}

static LEDGER_CACHE: LazyLock<Mutex<Option<LedgerCache>>> =
    LazyLock::new(|| Mutex::new(None));

fn workbuddy_db_fingerprint(region: Region) -> Option<(i64, u64)> {
    let path = session::workbuddy_db_path_for(region);
    let meta = fs::metadata(&path).ok()?;
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Some((mtime_ms, meta.len()))
}

/// 回退源（`projects/` 根层 + 一层子目录下的 `.jsonl`）轻量指纹：`(数量, 总字节, 最大 mtime)`。
/// 用于 db 不可读、改从 jsonl 扫描时，回退文件新增 / 修改 / 删除都能让账本缓存失效。
fn projects_fallback_fingerprint(region: Region) -> (usize, u64, i64) {
    let projects = session::session_data_dir(region).join("projects");
    let mut count: usize = 0;
    let mut total_len: u64 = 0;
    let mut max_mtime: i64 = 0;
    let mut visit = |path: &Path| {
        let ext = path.extension().and_then(|e| e.to_str());
        if ext != Some("jsonl") {
            return;
        }
        let Ok(meta) = fs::metadata(path) else {
            return;
        };
        count += 1;
        total_len += meta.len();
        if let Ok(Ok(mt)) = meta.modified().map(|t| t.duration_since(UNIX_EPOCH)) {
            max_mtime = max_mtime.max(mt.as_millis() as i64);
        }
    };
    if let Ok(entries) = std::fs::read_dir(&projects) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if let Ok(children) = std::fs::read_dir(&p) {
                    for child in children.flatten() {
                        visit(&child.path());
                    }
                }
            } else {
                visit(&p);
            }
        }
    }
    (count, total_len, max_mtime)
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
    {
        let cache = LEDGER_CACHE.lock().unwrap();
        if let Some(c) = cache.as_ref() {
            let same_source = match c.source.as_str() {
                "scan" => c.fb_fp == projects_fallback_fingerprint(region),
                _ => c.db_fp == workbuddy_db_fingerprint(region),
            };
            if c.region == region && c.uid == uid && same_source {
                let warning = c
                    .resp
                    .get("warning")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                return (platform_rows_from_ledger(&c.resp), warning);
            }
        }
    }
    let resp = session::list_sessions_with_fallback_for(region, &uid);
    let source = resp
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("db")
        .to_string();
    let (db_fp, fb_fp) = if source == "scan" {
        (None, projects_fallback_fingerprint(region))
    } else {
        (workbuddy_db_fingerprint(region), (0, 0, 0))
    };
    let warning = resp
        .get("warning")
        .and_then(Value::as_str)
        .map(str::to_string);
    *LEDGER_CACHE.lock().unwrap() = Some(LedgerCache {
        region,
        uid: uid.clone(),
        source,
        db_fp,
        fb_fp,
        resp: resp.clone(),
    });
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

// ── 列表索引缓存：进程内 overlay + 磁盘持久化，避免重复逐行解析 3GB+ jsonl ──

/// 列表扫描并发上限（不新增依赖；实际并发 ≤ `available_parallelism()`）。
const MAX_LIST_PARALLELISM: usize = 12;

/// 依赖文件指纹：存在性 + mtime/长度；依赖被删除与空文件区分开。
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
struct DepFp {
    exists: bool,
    mtime_ms: i64,
    len: u64,
}

/// 列表条目指纹：主文件 mtime/长度 + 依赖文件指纹列表。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
struct ListFp {
    mtime_ms: i64,
    len: u64,
    deps: Vec<DepFp>,
}

/// 列表缓存条目：provider + 指纹 + 解析 meta（`None` = 负缓存，空/坏行/被跳过）。
#[derive(Serialize, Deserialize, Clone)]
struct ListEntry {
    provider: String,
    fp: ListFp,
    meta: Option<Value>,
    /// provider 私有的增量续扫状态（序列化 JSON）；旧缓存 / 无状态 provider 为 `None`。
    /// `#[serde(default)]` 兼容旧版本落盘条目（无该字段按无状态处理）。
    #[serde(default)]
    state: Option<Value>,
}

/// 磁盘缓存文件结构（带 schema 版本号；损坏 / 旧版本一律按空缓存处理）。
#[derive(Serialize, Deserialize, Default)]
struct ListDiskFile {
    version: u32,
    saved_at: Option<i64>,
    entries: HashMap<String, ListEntry>,
}

/// 单个 home 的内存 overlay；`dirty` 表示相较磁盘已有未写回变更。
struct ListCacheStore {
    entries: HashMap<PathBuf, ListEntry>,
    dirty: bool,
}

static LIST_CACHES: LazyLock<Mutex<HashMap<PathBuf, ListCacheStore>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 列表缓存磁盘路径：按 `home` 派生（`home/.buddy-switch/agent_sessions_list_cache.json`），
/// 测试用临时 home 隔离，互不污染。
fn list_cache_path(home: &Path) -> PathBuf {
    home.join(".buddy-switch").join("agent_sessions_list_cache.json")
}

/// 首次访问某 home 时从磁盘懒加载；文件缺失 / 损坏 / 版本不符一律按空缓存（崩溃安全）。
fn ensure_list_cache_loaded(home: &Path, map: &mut HashMap<PathBuf, ListCacheStore>) {
    if map.contains_key(home) {
        return;
    }
    let entries = fs::read_to_string(list_cache_path(home))
        .ok()
        .and_then(|raw| serde_json::from_str::<ListDiskFile>(&raw).ok())
        .map(|file| {
            file.entries
                .into_iter()
                .map(|(k, v)| (PathBuf::from(k), v))
                .collect()
        })
        .unwrap_or_default();
    map.insert(
        home.to_path_buf(),
        ListCacheStore {
            entries,
            dirty: false,
        },
    );
}

fn list_cache_lock() -> std::sync::MutexGuard<'static, HashMap<PathBuf, ListCacheStore>> {
    LIST_CACHES.lock().unwrap_or_else(|poisoned| {
        let mut guard = poisoned.into_inner();
        guard.clear();
        LIST_CACHES.clear_poison();
        guard
    })
}

/// 计算主文件 + 依赖文件的合成指纹；主文件不存在返回 `None`。
#[cfg_attr(not(test), allow(dead_code))]
fn list_fingerprint(path: &Path, deps: &[PathBuf]) -> Option<ListFp> {
    list_fingerprint_with_main(path, deps, None)
}

/// 同 [`list_fingerprint`]，但复用枚举时顺带拿到的主文件元数据；`main` 为 `None` 时再单独 stat。
fn list_fingerprint_with_main(
    path: &Path,
    deps: &[PathBuf],
    main: Option<FileFingerprint>,
) -> Option<ListFp> {
    let main = main.or_else(|| fingerprint_of(path))?;
    let deps_fp = deps
        .iter()
        .map(|dep| match fs::metadata(dep) {
            Ok(meta) => DepFp {
                exists: true,
                mtime_ms: FileFingerprint::of_metadata(&meta).mtime_ms,
                len: meta.len(),
            },
            Err(_) => DepFp {
                exists: false,
                mtime_ms: 0,
                len: 0,
            },
        })
        .collect();
    Some(ListFp {
        mtime_ms: main.mtime_ms,
        len: main.len,
        deps: deps_fp,
    })
}

/// 纯追加判定：新指纹主文件更长、mtime 不回退、依赖指纹一致（codex 依赖为空）。
/// 不满足任一条即不是纯追加，回退全量扫描。
fn is_append_only(old: &ListFp, new: &ListFp) -> bool {
    new.len > old.len && new.mtime_ms >= old.mtime_ms && old.deps == new.deps
}

/// 缓存命中返回克隆的 meta（含负缓存 `None`）；指纹不一致 / 缺失返回 `None`。
/// 主路径在主线程一次持锁批量查询；本函数保留给单测直接验证缓存命中 / 失效语义。
#[cfg_attr(not(test), allow(dead_code))]
fn list_cache_get(home: &Path, path: &Path, fp: &ListFp) -> Option<Option<Value>> {
    let mut map = list_cache_lock();
    ensure_list_cache_loaded(home, &mut map);
    map.get(home)
        .and_then(|store| store.entries.get(path))
        .and_then(|entry| (entry.fp == *fp).then(|| entry.meta.clone()))
}

/// 写入一条缓存并标记脏（无私有状态的 provider 用本入口）。
#[cfg_attr(not(test), allow(dead_code))]
fn list_cache_put(home: &Path, path: PathBuf, provider: &str, fp: ListFp, meta: Option<Value>) {
    list_cache_put_state(home, path, provider, fp, meta, None)
}

/// 写入一条带私有增量状态的缓存条目并标记脏。
fn list_cache_put_state(
    home: &Path,
    path: PathBuf,
    provider: &str,
    fp: ListFp,
    meta: Option<Value>,
    state: Option<Value>,
) {
    let mut map = list_cache_lock();
    ensure_list_cache_loaded(home, &mut map);
    if let Some(store) = map.get_mut(home) {
        store.entries.insert(
            path,
            ListEntry {
                provider: provider.to_string(),
                fp,
                meta,
                state,
            },
        );
        store.dirty = true;
    }
}

/// 增量续扫成功：用新指纹 / meta / 状态覆盖旧缓存条目并标记脏。
fn list_cache_apply_incremental(
    home: &Path,
    path: &Path,
    provider: &str,
    new_fp: ListFp,
    meta: Value,
    state: Value,
) {
    let mut map = list_cache_lock();
    ensure_list_cache_loaded(home, &mut map);
    if let Some(store) = map.get_mut(home) {
        store.entries.insert(
            path.to_path_buf(),
            ListEntry {
                provider: provider.to_string(),
                fp: new_fp,
                meta: Some(meta),
                state: Some(state),
            },
        );
        store.dirty = true;
    }
}

/// 清理本 home 下已不在本次扫描集合中的条目（文件被删 / 移动），不影响其它 home。
/// 仅在确实移除条目时标记脏，避免稳定 warm 列表把整份缓存重新序列化落盘。
fn list_cache_prune(home: &Path, keep: &std::collections::HashSet<PathBuf>) {
    let mut map = list_cache_lock();
    ensure_list_cache_loaded(home, &mut map);
    if let Some(store) = map.get_mut(home) {
        let before = store.entries.len();
        store
            .entries
            .retain(|path, _| !path.starts_with(home) || keep.contains(path));
        if store.entries.len() != before {
            store.dirty = true;
        }
    }
}

/// 删除单条缓存（删除会话后调用）。
fn list_cache_remove(home: &Path, path: &Path) {
    let mut map = list_cache_lock();
    ensure_list_cache_loaded(home, &mut map);
    if let Some(store) = map.get_mut(home) {
        store.entries.remove(path);
        store.dirty = true;
    }
}

/// 测试辅助：清掉某 home 的内存 overlay 与磁盘缓存文件，模拟「冷启动」。
#[cfg(test)]
#[cfg(test)]
#[allow(dead_code)]
fn list_cache_reset_home(home: &Path) {
    let mut map = list_cache_lock();
    map.remove(home);
    let _ = fs::remove_file(list_cache_path(home));
}

/// 脏标记未落盘时原子写回（temp + rename）；写失败静默保留内存缓存，下次再试。
fn persist_list_cache(home: &Path) {    let mut map = list_cache_lock();
    let Some(store) = map.get_mut(home) else {
        return;
    };
    if !store.dirty {
        return;
    }
    let file = ListDiskFile {
        version: 1,
        saved_at: Some(now_ms()),
        entries: store
            .entries
            .iter()
            .map(|(p, e)| (p.to_string_lossy().into_owned(), e.clone()))
            .collect(),
    };
    let path = list_cache_path(home);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(raw) = serde_json::to_string(&file) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, raw).is_ok() && fs::rename(&tmp, &path).is_ok() {
        store.dirty = false;
    } else {
        let _ = fs::remove_file(&tmp);
    }
}

/// 枚举 / 指纹 / 缓存查询阶段的临时探针：指纹在并行线程内写入自己的槽位，
/// 缓存命中结果由主线程统一持锁回填；`old` 保留指纹不一致时的旧缓存条目用于增量续扫。
struct Probe {
    path: PathBuf,
    /// 枚举时顺带拿到的主文件元数据（Windows 复用目录枚举缓存）；复用后不再二次 stat。
    main: Option<FileFingerprint>,
    fp: Option<ListFp>,
    cached: Option<Option<Value>>,
    old: Option<ListEntry>,
}

/// 一个待解析的会话文件：缓存未命中时进入并行批次。
struct FileJob {
    path: PathBuf,
    fp: ListFp,
    parsed: Option<Value>,
    /// 全量扫描保留的私有增量状态（codex）；其余 provider 为 `None`。
    parsed_state: Option<Value>,
}

/// 解析单个文件：全量扫描 → 补 sizeBytes（直接用指纹已 stat 到的长度，不再二次 metadata）→ enrich_resume。
/// 有状态 provider 同时把私有状态写入 `job.parsed_state`，供下次追加增量续扫。
fn parse_one_job(home: &Path, spec: &ProviderSpec, job: &mut FileJob) -> Option<Value> {
    let (mut meta, state) = if let Some(scan_with_state) = spec.scan_with_state {
        let (m, s) = scan_with_state(&job.path)?;
        (m, Some(s))
    } else {
        let scan_file = spec.scan_file?;
        (scan_file(&job.path)?, None)
    };
    if let Some(object) = meta.as_object_mut() {
        object.insert("sizeBytes".into(), json!(job.fp.len));
    }
    enrich_resume(&mut meta, home);
    job.parsed_state = state;
    Some(meta)
}

/// 未命中文件并行解析（`std::thread::scope`，扫描在锁外；结果 join 后锁内汇总写缓存）。
/// 结果按原始文件顺序归并，排序 / 去重 / 分组语义与串行路径一致（顺序无关）。
fn parse_jobs_parallel(home: &Path, spec: &ProviderSpec, jobs: &mut [FileJob]) {
    #[cfg(test)]
    {
        let mut misses = LIST_SCAN_MISSES.lock().unwrap();
        for job in jobs.iter() {
            *misses.entry(job.path.clone()).or_insert(0) += 1;
        }
    }
    let parallelism = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, MAX_LIST_PARALLELISM);
    if jobs.len() <= 1 || parallelism <= 1 {
        for job in jobs.iter_mut() {
            job.parsed = parse_one_job(home, spec, job);
        }
    } else {
        std::thread::scope(|s| {
            let chunk = jobs.len().div_ceil(parallelism).max(1);
            for chunk_jobs in jobs.chunks_mut(chunk) {
                s.spawn(move || {
                    for job in chunk_jobs.iter_mut() {
                        job.parsed = parse_one_job(home, spec, job);
                    }
                });
            }
        });
    }
    // 汇总写缓存（锁内）；命中重放不再重复 enrich。
    for job in jobs.iter() {
        list_cache_put_state(
            home,
            job.path.clone(),
            spec.id,
            job.fp.clone(),
            job.parsed.clone(),
            job.parsed_state.clone(),
        );
    }
}

// ── 详情解析缓存：同一会话重复打开 / 刷新时不重复解析大文件 ────────────────

/// 缓存键：(providerId, 规范化 sourcePath, sessionId)。jsonl 类 sessionId 为空。
type DetailCacheKey = (String, String, String);

struct CachedTranscript {
    fp: FileFingerprint,
    messages: Vec<Value>,
    meta: Option<Value>,
    /// 全部消息序列化后的字节估算（LRU 容量控制，廉价递归估算，量级对齐序列化长度）。
    approx_bytes: usize,
}

/// 递归估算 JSON 值的序列化字节数：字符串按字符长度、数字按其文本长度、容器按键值
/// 累加并加括号 / 分隔符固定开销。不做真正序列化，避免为 LRU 估算把整份大转录再编码一遍。
/// 用途只是容量淘汰的量级控制，允许与真实序列化长度有小幅偏差。
fn value_approx_bytes(value: &Value) -> usize {
    match value {
        Value::Null => 0,
        Value::Bool(_) => 5,
        Value::Number(n) => n.to_string().len(),
        Value::String(s) => s.len() + 2,
        Value::Array(items) => {
            items.iter().map(value_approx_bytes).sum::<usize>() + items.len() * 2
        }
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| k.len() + 2 + value_approx_bytes(v))
            .sum::<usize>()
            + map.len() * 2,
    }
}

impl CachedTranscript {
    fn new(fp: FileFingerprint, messages: Vec<Value>, meta: Option<Value>) -> Self {
        let approx_bytes = messages.iter().map(value_approx_bytes).sum::<usize>()
            + meta.as_ref().map(value_approx_bytes).unwrap_or(0);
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

/// 加载（或命中详情缓存）某会话的完整转录；jsonl 与 SQLite 两类 provider 统一入口。
///
/// 供 `messages` 与 B2 的 `agent_sessions_block_content` / `agent_sessions_image` 复用，
/// 保证块全文 / 内联图片回取与消息列表走同一份缓存与源文件校验。
fn load_cached_transcript(
    provider_id: &str,
    source_path: &str,
    session_id: &str,
    home: &Path,
) -> Result<Arc<CachedTranscript>, String> {
    let spec = provider_by_id(provider_id)
        .ok_or_else(|| format!("未知 provider：{provider_id}"))?;

    // SQLite 类 provider：sourcePath 是库文件，sessionId 标识库内会话。
    if let Some(parse_sqlite) = spec.parse_sqlite_messages {
        let db_path =
            resolve_within_roots_ex(provider_id, source_path, home, &["db", "sqlite", "sqlite3"])?;
        let fp = sqlite_fingerprint(&db_path);
        let key = (
            provider_id.to_string(),
            db_path.to_string_lossy().into_owned(),
            session_id.to_string(),
        );
        return detail_cache_get_or_load(key, fp, || parse_sqlite(&db_path, session_id));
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
    detail_cache_get_or_load(key, fp, || parse_messages(&canonical))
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

/// 枚举结果：路径 + 枚举时顺带拿到的主文件元数据（Windows 上 `DirEntry::metadata` 复用
/// `FindNextFileW` 缓存，无额外 syscall）；拿不到时为 `None`，指纹阶段再单独 stat。
pub(crate) type FileWithMeta = (PathBuf, Option<FileFingerprint>);

/// 同 [`collect_jsonl_files`]，但顺带返回枚举时拿到的主文件元数据，避免 warm 阶段逐文件二次 stat。
pub(crate) fn collect_jsonl_files_with_meta(root: &Path, out: &mut Vec<FileWithMeta>) {
    collect_depth_meta(root, out, 0);
}

fn collect_depth_meta(dir: &Path, out: &mut Vec<FileWithMeta>, depth: u32) {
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
            collect_depth_meta(&path, out, depth + 1);
        } else if file_type.is_file() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if is_transcript_name(name) {
                let meta = entry.metadata().ok().map(|m| FileFingerprint::of_metadata(&m));
                out.push((path, meta));
            }
        }
    }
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

/// 逐行读取 JSONL：空行 / 坏行（含非法 UTF-8）跳过，回调收到解析成功的 [`Value`]。
///
/// 复用同一块 `Vec<u8>` 缓冲（`read_until` 每行 `clear` 后回填），按字节切片直接
/// `serde_json::from_slice`，避免每行一次 `String` 分配与整行 UTF-8 校验。
/// 大文件并行分段解析阈值（字节）；低于此值走串行流式解析。
const PARSE_PARALLEL_MIN_BYTES: u64 = 16 * 1024 * 1024;
/// 并行解析最大段数（线程预算 ≤12）。
const PARSE_PARALLEL_MAX_SEGMENTS: usize = 12;

/// 解析一段 JSONL 字节（按 `\n` 切行，空行 / 坏行 / 非法 UTF-8 跳过），保序返回。
fn parse_jsonl_lines(chunk: &[u8]) -> Vec<Value> {
    let mut out = Vec::new();
    for line in chunk.split(|b| *b == b'\n') {
        let trimmed = line.trim_ascii();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(value) = serde_json::from_slice::<Value>(trimmed) {
            out.push(value);
        }
    }
    out
}

/// 在换行边界把字节切成 ≤ `max_segments` 个完整行段；返回 (start, end) 字节区间，
/// 每段都不包含半截行，段与段之间不重不漏。
fn split_jsonl_segments(data: &[u8], max_segments: usize) -> Vec<(usize, usize)> {
    if data.is_empty() {
        return Vec::new();
    }
    let n = data.len();
    let segment = (n / max_segments).max(1);
    let mut segments = Vec::new();
    let mut start = 0;
    while start < n {
        let mut end = (start + segment).min(n);
        if end < n {
            // 推进到下一个换行之后，保证段内都是完整行。
            match data[end..].iter().position(|b| *b == b'\n') {
                Some(rel) => end = (end + rel + 1).min(n),
                None => end = n,
            }
        }
        segments.push((start, end));
        start = end;
    }
    segments
}

/// 解析字节缓冲；`parallel` 控制是否分段并行（小文件 / 单测串行口径传 `false`）。
/// 两种路径产出的 Value 序列保序等价。
fn parse_jsonl_bytes<F: FnMut(&Value)>(data: &[u8], parallel: bool, mut f: F) {
    if !parallel {
        for value in parse_jsonl_lines(data) {
            f(&value);
        }
        return;
    }
    let segments = split_jsonl_segments(data, PARSE_PARALLEL_MAX_SEGMENTS);
    let per_segment: Vec<Vec<Value>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(segments.len());
        for (start, end) in segments {
            let chunk = &data[start..end];
            handles.push(s.spawn(move || parse_jsonl_lines(chunk)));
        }
        handles
            .drain(..)
            .map(|h| h.join().unwrap_or_default())
            .collect()
    });
    for values in per_segment {
        for value in &values {
            f(value);
        }
    }
}

/// 是否为 zstd 压缩的会话转录（dsh `session.vN.jsonl.zst` / Codex 压缩 rollout `.jsonl.zst`）。
pub(crate) fn is_compressed_transcript(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name.ends_with(".zstd") || name.ends_with(".zst")
}

/// 单份转录解压上限（参考 cc-switch 128MB；防止损坏 / 拼接帧把内存打爆）。
const MAX_DECOMPRESSED_BYTES: usize = 128 * 1024 * 1024;

/// zstd 解码为明文（纯 Rust，无 C 依赖）。
///
/// 真机转录可能是**多帧拼接**（每条 JSONL 记录一帧），ruzstd 的 StreamingDecoder
/// 只解单帧，这里用 FrameDecoder 的多帧循环；输出容量不足时按 2 倍重试，
/// 超过 128MB 上限直接拒绝。
pub(crate) fn decompress_zstd_text(bytes: &[u8]) -> Result<String, String> {
    use ruzstd::decoding::errors::FrameDecoderError;
    use ruzstd::decoding::FrameDecoder;
    let mut out: Vec<u8> = Vec::new();
    let mut capacity = bytes.len().max(4096);
    loop {
        out.clear();
        out.reserve(capacity.min(MAX_DECOMPRESSED_BYTES));
        let mut decoder = FrameDecoder::new();
        match decoder.decode_all_to_vec(bytes, &mut out) {
            Ok(()) => break,
            Err(FrameDecoderError::TargetTooSmall) => {
                capacity *= 2;
                if capacity > MAX_DECOMPRESSED_BYTES {
                    return Err("zstd 解压超过 128MB 上限".into());
                }
                continue;
            }
            Err(e) => return Err(format!("zstd 解码失败: {e}")),
        }
    }
    String::from_utf8(out).map_err(|e| format!("转录不是有效 UTF-8: {e}"))
}

pub(crate) fn for_each_jsonl<F: FnMut(&Value)>(path: &Path, mut f: F) -> std::io::Result<()> {
    let raw = fs::read(path)?;
    // 压缩转录（dsh / Codex `.jsonl.zst` / `.jsonl.zstd`）整块解压后再走同一行解析；
    // 解压失败按读取错误返回（调用方按「本文件不可读」处理，不会当空内容固化）。
    let bytes: std::borrow::Cow<'_, [u8]> = if is_compressed_transcript(path) {
        let text = decompress_zstd_text(&raw)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        std::borrow::Cow::Owned(text.into_bytes())
    } else {
        std::borrow::Cow::Borrowed(&raw)
    };
    // 小文件保持串行；大文件按换行边界分段并行解析，结果按段顺序拼回，保序等价。
    let parallel = (bytes.len() as u64) >= PARSE_PARALLEL_MIN_BYTES;
    parse_jsonl_bytes(&bytes, parallel, |value| f(value));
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
/// 单个 provider 处理后的产出；主线程按 [`providers()`] 原顺序归并，保证输出顺序确定性。
struct ProviderOut {
    sessions: Vec<Value>,
    scanned: Vec<PathBuf>,
    meta: Value,
}

/// 处理一个 provider：枚举 → 指纹 → 缓存查询 → 命中重放 / 未命中并行解析。
///
/// 可在 provider 级并行线程内调用；缓存写入经由 [`list_cache_put`] 内部加锁，线程安全。
/// 未命中文件的内部并行解析与外层 provider 并行共享同一并发预算（[`MAX_LIST_PARALLELISM`]），
/// 不额外叠加线程数。
fn process_provider(home: &Path, spec: &ProviderSpec) -> ProviderOut {
    let mut sessions: Vec<Value> = Vec::new();
    let mut scanned: Vec<PathBuf> = Vec::new();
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
        sessions = metas;
    } else if spec.scan_file.is_some() {
        // 1) 枚举本 provider 全部文件；顺带拿到主文件 metadata（R1-b），避免 warm 逐文件二次 stat。
        // gemini 走定向探测，避免 brain 全量递归遍历。
        let mut files: Vec<FileWithMeta> = Vec::new();
        if spec.id == gemini::PROVIDER_ID {
            let mut paths = Vec::new();
            gemini::collect_transcripts(home, &mut paths);
            files.extend(paths.into_iter().map(|p| (p, None)));
        } else {
            for root in (spec.roots)(home) {
                if root.is_dir() {
                    collect_jsonl_files_with_meta(&root, &mut files);
                }
            }
        }
        scanned.extend(files.iter().map(|(p, _)| p.clone()));

        // 2) 并行计算指纹（主文件复用枚举 metadata + 依赖文件 metadata）；线程只写自己的槽位，不加缓存锁。
        let parallelism = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .clamp(1, MAX_LIST_PARALLELISM);
        let deps_fn = spec.list_cache_deps;
        let mut probes: Vec<Probe> = files
            .into_iter()
            .map(|(path, main)| Probe {
                path,
                main,
                fp: None,
                cached: None,
                old: None,
            })
            .collect();
        if probes.len() > 1 && parallelism > 1 {
            std::thread::scope(|s| {
                let chunk = probes.len().div_ceil(parallelism).max(1);
                for chunk in probes.chunks_mut(chunk) {
                    s.spawn(move || {
                        for probe in chunk.iter_mut() {
                            let deps = deps_fn.map(|f| f(&probe.path)).unwrap_or_default();
                            probe.fp = list_fingerprint_with_main(&probe.path, &deps, probe.main);
                        }
                    });
                }
            });
        } else {
            for probe in probes.iter_mut() {
                let deps = deps_fn.map(|f| f(&probe.path)).unwrap_or_default();
                probe.fp = list_fingerprint_with_main(&probe.path, &deps, probe.main);
            }
        }

        // 3) 本 provider 线程一次持锁完成全部缓存查询，避免逐文件加解锁争用。
        // 指纹不一致时保留旧条目（含私有状态），供后续增量续扫判定。
        {
            let mut map = list_cache_lock();
            ensure_list_cache_loaded(home, &mut map);
            if let Some(store) = map.get(home) {
                for probe in probes.iter_mut() {
                    if let Some(fp) = &probe.fp {
                        match store.entries.get(&probe.path) {
                            Some(entry) if entry.fp == *fp => {
                                probe.cached = Some(entry.meta.clone());
                            }
                            Some(entry) => {
                                probe.old = Some(entry.clone());
                            }
                            None => {}
                        }
                    }
                }
            }
        }

        // 4) 命中直接重放；纯追加先尝试增量续扫；其余进并行全量解析批次。
        let mut jobs: Vec<FileJob> = Vec::new();
        for probe in probes {
            if let Some(meta) = probe.cached {
                if let Some(meta) = meta {
                    sessions.push(meta);
                    count += 1;
                }
                continue;
            }
            let Some(new_fp) = probe.fp.clone() else {
                continue; // 枚举后被删除 / 无权限：跳过，不缓存
            };
            // 增量追加续扫：旧条目存在、指纹为纯追加、私有状态可恢复时，只读尾部新增字节。
            let incremental = probe.old.as_ref().and_then(|old| {
                let inc = spec.scan_incremental?;
                if !is_append_only(&old.fp, &new_fp) {
                    return None;
                }
                let state = old.state.as_ref()?;
                inc(&probe.path, state, old.fp.len)
            });
            if let Some((mut meta, state)) = incremental {
                // 与全量解析对齐：补 sizeBytes（取指纹已 stat 到的长度）并做 resume 装饰。
                if let Some(object) = meta.as_object_mut() {
                    object.insert("sizeBytes".into(), json!(new_fp.len));
                }
                enrich_resume(&mut meta, home);
                list_cache_apply_incremental(home, &probe.path, spec.id, new_fp, meta.clone(), state);
                sessions.push(meta);
                count += 1;
                continue;
            }
            jobs.push(FileJob {
                path: probe.path,
                fp: new_fp,
                parsed: None,
                parsed_state: None,
            });
        }
        if !jobs.is_empty() {
            parse_jobs_parallel(home, spec, &mut jobs);
            for job in &jobs {
                if let Some(meta) = &job.parsed {
                    sessions.push(meta.clone());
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

    let meta = json!({
        "providerId": spec.id,
        "label": spec.label,
        "count": count,
    });
    ProviderOut {
        sessions,
        scanned,
        meta,
    }
}

/// 列表核心：显式传入 home，便于单测用临时目录隔离。
///
/// 性能：jsonl 类 provider 的每个文件按 `(mtime, size, deps)` 指纹走进程级 overlay
/// （[`list_cache_get`]），并懒加载 / 原子写回磁盘持久缓存（[`persist_list_cache`]）。
/// 首次扫描并行逐行解析；之后刷新只做 `stat` + 缓存命中，不再重复解析数 GB 转录。
/// 未命中文件的解析在锁外并行执行（[`parse_jobs_parallel`]），不阻塞其它文件 / 会话。
fn list_with_home(home: &Path, region: Region) -> Result<Value, String> {
    let specs = providers();
    let parallelism = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, MAX_LIST_PARALLELISM);

    // Provider 级并行：互不依赖的 provider 枚举 / 指纹 / 缓存查询放进同一 scope；
    // 按并发预算分块，块内并行、块间串行，避免线程数超过预算。产出按 specs 原顺序归并。
    let mut outs: Vec<ProviderOut> = Vec::with_capacity(specs.len());
    for chunk in specs.chunks(parallelism) {
        std::thread::scope(|s| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|spec| s.spawn(move || process_provider(home, spec)))
                .collect();
            for handle in handles {
                outs.push(handle.join().unwrap());
            }
        });
    }

    let mut sessions: Vec<Value> = Vec::new();
    // 本次扫描实际枚举到的文件，用于清理本 home 下已删除文件的陈旧缓存。
    let mut scanned_paths: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut providers_out: Vec<Value> = Vec::new();
    for out in outs {
        sessions.extend(out.sessions);
        scanned_paths.extend(out.scanned);
        providers_out.push(out.meta);
    }

    // 清理本 home 下已删除 / 移走文件的索引条目（按 home 前缀隔离，不影响其它 home）。
    list_cache_prune(home, &scanned_paths);
    // 脏标记原子写回磁盘缓存；崩溃 / 损坏下次按空缓存重建。
    persist_list_cache(home);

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

/// 从会话列表响应里取指定会话的 `projectDir`（core 扫描结果，作为 cwd 唯一来源）。
fn session_project_dir(list: &Value, provider_id: &str, session_id: &str) -> Option<String> {
    list.get("sessions")
        .and_then(Value::as_array)?
        .iter()
        .find(|item| {
            item.get("providerId").and_then(Value::as_str) == Some(provider_id)
                && item.get("sessionId").and_then(Value::as_str) == Some(session_id)
        })
        .and_then(|meta| meta.get("projectDir"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
        .map(str::to_string)
}

/// 桌面「在终端中续跑 / 在新会话中打开目标 Agent」的命令现算入口
/// （Tauri 命令 `agent_sessions_resume_terminal` 调用）。
///
/// 安全口径：**只收 `providerId` / `sessionId`（可选 `region`）或 `targetProviderId`**，
/// 不接受前端传入的命令字符串。core 重新走列表扫描（带 mtime/size 缓存）定位源会话，
/// 再用内部 [`resume_command`] / [`open_target_command`] **现算基础命令**，并回传 core
/// 扫描到的 `projectDir` 作为唯一 cwd 来源（宿主侧再做 `is_dir` 校验）。
///
/// 两种模式：
/// - **续跑**（`providerId` + `sessionId`）：返回 `{ providerId, sessionId, command, cwd }`；
/// - **新会话打开目标 Agent**（`targetProviderId`，C3 S2）：返回
///   `{ mode: "new", targetProviderId, command, cwd }`，命令绝不带 `--resume`，
///   可选把源会话（`providerId` + `sessionId`）的 `projectDir` 作为新会话工作目录。
///
/// 会话不存在 / 无稳定 CLI 契约 / 目标不可启动时返回带原因的 `Err`。
pub fn resume_terminal_plan(payload: Value) -> Result<Value, String> {
    resume_terminal_plan_with_home(payload, &home_dir())
}

fn resume_terminal_plan_with_home(payload: Value, home: &Path) -> Result<Value, String> {
    let region = payload
        .get("region")
        .and_then(Value::as_str)
        .and_then(Region::parse)
        .unwrap_or(Region::Cn);
    // B3：payload 可选 preferredTerminal（"" / wt / powershell / cmd）；缺省回退已保存设置 / 自动。
    let preferred_terminal = settings::resolve_preferred_terminal(&payload, home);

    // C3 S2：新会话模式优先分流；目标不在可启动注册表时给出可读原因，不臆造命令。
    let target_provider_id = payload
        .get("targetProviderId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if !target_provider_id.is_empty() {
        let command = open_target_command(&target_provider_id, home).ok_or_else(|| {
            format!(
                "目标 Agent `{target_provider_id}` 没有公开的新会话启动命令，无法直接打开；请复制引导 prompt 后在目标 Agent 中新建会话粘贴"
            )
        })?;
        let source_provider = payload
            .get("providerId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let source_session = payload
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        // 源会话 cwd 只是锦上添花：源会话缺失/扫描失败不阻断打开新会话。
        let cwd = if source_provider.is_empty() || source_session.is_empty() {
            None
        } else {
            list_with_home(home, region)
                .ok()
                .and_then(|list| session_project_dir(&list, &source_provider, &source_session))
        };
        return Ok(json!({
            "mode": "new",
            "targetProviderId": target_provider_id,
            "command": command,
            "cwd": cwd,
            "preferredTerminal": preferred_terminal,
        }));
    }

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
    // 复用带缓存的列表扫描定位会话；平台台账合并结果在此被丢弃（续跑只关心 agent 会话 meta）。
    let list = list_with_home(home, region)?;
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

    let command = recompute_base_resume_command(meta, home).ok_or_else(|| {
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
        "preferredTerminal": preferred_terminal,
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

    let transcript = load_cached_transcript(provider_id, source_path, &session_id, home)?;

    // 只切页 → 只装饰本页切片；全量消息仍留在详情缓存（Arc）里，不做全量克隆 / 全量装饰。
    let total = transcript.messages.len();
    let start = offset.min(total);
    let end = match limit {
        Some(n) => start.saturating_add(n).min(total),
        None => total,
    };
    let mut page = transcript.messages[start..end].to_vec();
    // 传全局 base 偏移，使 full ContentRef 的 messageIndex/blockIndex 与全量装饰口径一致。
    content::decorate_messages(&mut page, start);
    let meta = transcript.meta.clone().unwrap_or(Value::Null);

    if !paginate {
        return Ok(json!({
            "messages": serde_json::to_value(&page).unwrap_or_else(|_| json!([])),
            "meta": meta,
        }));
    }
    let has_more = end < total;
    Ok(json!({
        "messages": serde_json::to_value(&page).unwrap_or_else(|_| json!([])),
        "meta": meta,
        "total": total,
        "offset": offset,
        "limit": limit.unwrap_or(page.len()),
        "hasMore": has_more,
    }))
}

/// 跨会话正文搜索（只读 v1）：复用各 provider 解析器实时扫描，不建持久索引。
///
/// 对齐参考 cc-switch `session_manager::search::search`（`src-tauri/src/session_manager/search.rs:983`）
/// 的最小可用子集：query 按空白分词（AND、大小写不敏感），在会话消息正文里匹配并按会话聚合命中片段。
///
/// 与参考的差异（如实记录，不伪装成等价）：参考用 SQLite 全文索引 + 增量 revision
/// （`search.rs:288-1096`、`search_revision.rs`）承担性能、取消与索引状态；本实现每次实时
/// 解析全部 jsonl，正确性优先、无索引加速，超大本机库（~1.2GB）下较慢。SQLite 类 provider
/// （opencode/zcode/mcode，消息在共享库内）v1 不参与正文搜索，诚实跳过而非伪造命中。
pub fn search_content(payload: Value) -> Result<Value, String> {
    search_content_with_home(payload, &home_dir())
}

fn search_content_with_home(payload: Value, home: &Path) -> Result<Value, String> {
    // B2：requestId 取消令牌注册（实时扫描与索引搜索共用），结束时注销。
    let request_id = payload
        .get("requestId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let cancel = search_index::register_search(&request_id);
    let result = search_content_inner(payload, home, cancel.as_deref());
    search_index::unregister_search(&request_id);
    result
}

fn search_content_inner(
    payload: Value,
    home: &Path,
    cancel: Option<&AtomicBool>,
) -> Result<Value, String> {
    let query = payload
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if query.is_empty() {
        return Err("缺少 query".to_string());
    }
    let tokens: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    if tokens.is_empty() {
        return Err("query 分词后为空".to_string());
    }
    let provider_filter: Option<Vec<String>> = payload
        .get("providerIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        });
    let limit = payload
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(200)
        .clamp(1, 500);

    // B2：索引就绪时优先走持久化内存索引（命中 snippet 带 messageIndex）；
    // 索引未就绪 / 无数据 / 被取消时回退并行实时扫描。
    match search_index::search_index(&query, &tokens, &provider_filter, limit, cancel) {
        search_index::IndexSearchResult::Ready(mut value) => {
            annotate_index_status(&mut value);
            return Ok(value);
        }
        search_index::IndexSearchResult::Cancelled => {
            return Ok(json!({
                "query": query,
                "total": 0,
                "scannedFiles": 0,
                "hits": [],
                "cancelled": true,
                "indexBuilding": false,
                "indexState": "idle",
            }));
        }
        search_index::IndexSearchResult::NotReady => {}
    }

    // 索引未就绪：自动在后台建立持久化索引（幂等，`SYNC_RUNNING` 防重）；
    // 本轮搜索仍用并行扫描兜底，响应带上索引状态供前端提示「正在建立索引…」后自动重试。
    // 单元测试下不起真实后台扫描线程（避免扫到测试进程的真实 home）；release 构建自动触发。
    #[cfg(not(test))]
    if !search_index::status_value()
        .get("indexReady")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        search_index::start_sync(&json!({}));
    }

    // 收集候选会话文件（仅 jsonl 类 provider；SQLite 共享库来源 v1 跳过，见函数文档）。
    let mut jobs: Vec<SearchJob> = Vec::new();
    for spec in providers() {
        if let Some(filter) = &provider_filter {
            if !filter.iter().any(|id| id == spec.id) {
                continue;
            }
        }
        let (Some(scan_file), Some(parse_messages)) = (spec.scan_file, spec.parse_messages) else {
            continue;
        };
        for root in (spec.roots)(home) {
            if !root.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            collect_jsonl_files(&root, &mut files);
            for file in files {
                jobs.push(SearchJob {
                    provider_id: spec.id,
                    scan_file,
                    parse_messages,
                    file,
                });
            }
        }
    }
    let scanned_files = jobs.len();

    // 并行扫描：`std::thread::scope`，解析在锁外；命中结果锁内汇总。
    let hits: Mutex<Vec<Value>> = Mutex::new(Vec::new());
    let tokens_ref = &tokens;
    let hits_ref = &hits;
    let parallelism = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, MAX_LIST_PARALLELISM);
    std::thread::scope(|s| {
        let chunk = jobs.len().div_ceil(parallelism).max(1);
        for chunk_jobs in jobs.chunks(chunk) {
            s.spawn(move || {
                let mut local: Vec<Value> = Vec::new();
                for job in chunk_jobs {
                    if let Some(hit) = scan_search_job(job, tokens_ref, cancel) {
                        local.push(hit);
                    }
                }
                hits_ref.lock().unwrap().append(&mut local);
            });
        }
    });

    let mut hits = hits.into_inner().unwrap_or_default();
    hits.sort_by(|a, b| {
        let ca = a.get("matchCount").and_then(Value::as_u64).unwrap_or(0);
        let cb = b.get("matchCount").and_then(Value::as_u64).unwrap_or(0);
        cb.cmp(&ca)
    });
    if hits.len() > limit {
        hits.truncate(limit);
    }

    let status = search_index::status_value();
    let index_state = status
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("idle")
        .to_string();
    let index_building = index_state == "syncing";
    let cancelled = cancel.is_some_and(|flag| flag.load(Ordering::Relaxed));
    let mut resp = json!({
        "query": query,
        "total": hits.len(),
        "scannedFiles": scanned_files,
        "hits": hits,
        "indexBuilding": index_building,
        "indexState": index_state,
    });
    // 与旧串行路径口径一致：被取消时才带 `cancelled: true` 字段，未取消不输出该字段。
    if cancelled {
        resp["cancelled"] = json!(true);
    }
    Ok(resp)
}

/// 给索引命中响应补充可选的索引状态字段（既有字段不变；前端可据 `indexBuilding` 提示重试）。
fn annotate_index_status(value: &mut Value) {
    let status = search_index::status_value();
    let state = status
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("idle")
        .to_string();
    if let Some(obj) = value.as_object_mut() {
        obj.insert("indexBuilding".into(), json!(state == "syncing"));
        obj.insert("indexState".into(), json!(state));
    }
}

/// 一个待扫描的候选会话文件（并行搜索兜底批次）。
#[allow(clippy::type_complexity)]
struct SearchJob {
    provider_id: &'static str,
    scan_file: fn(&Path) -> Option<Value>,
    parse_messages: fn(&Path) -> Result<(Vec<Value>, Option<Value>), String>,
    file: PathBuf,
}

/// 解析单个候选文件并做多 token AND 匹配；无命中 / 解析失败返回 `None`。
fn scan_search_job(
    job: &SearchJob,
    tokens: &[String],
    cancel: Option<&AtomicBool>,
) -> Option<Value> {
    // 实时扫描在文件粒度响应取消（对齐 cc-switch cancel_search）。
    if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return None;
    }
    let meta = (job.scan_file)(&job.file)?;
    let session_id = meta
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let title = meta
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let source_path = meta
        .get("sourcePath")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| job.file.to_string_lossy().into_owned());
    let (messages, _meta) = (job.parse_messages)(&job.file).ok()?;

    let mut match_count = 0usize;
    let mut snippets: Vec<Value> = Vec::new();
    for (message_index, message) in messages.iter().enumerate() {
        let text = message_search_text(message);
        if text.is_empty() {
            continue;
        }
        let lower = text.to_lowercase();
        if !tokens.iter().all(|token| lower.contains(token)) {
            continue;
        }
        match_count += 1;
        if snippets.len() < 5 {
            let role = message
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let ts = message
                .get("ts")
                .or_else(|| message.get("timestamp"))
                .cloned();
            snippets.push(json!({
                "messageIndex": message_index,
                "role": role,
                "ts": ts,
                "text": make_search_snippet(&text, tokens),
            }));
        }
    }

    if match_count == 0 {
        return None;
    }
    Some(json!({
        "providerId": job.provider_id,
        "sessionId": session_id,
        "title": title,
        "sourcePath": source_path,
        "matchCount": match_count,
        "snippets": snippets,
    }))
}

/// 把一条归一化消息投影为可搜索纯文本：`content`（字符串 / 块数组 / 对象）+ `blocks[].text`。
fn message_search_text(message: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(content) = message.get("content") {
        let text = extract_plain_text(content);
        if !text.trim().is_empty() {
            parts.push(text);
        }
    }
    if let Some(blocks) = message.get("blocks").and_then(Value::as_array) {
        for block in blocks {
            if let Some(text) = block.get("text").and_then(Value::as_str) {
                if !text.trim().is_empty() {
                    parts.push(text.to_string());
                }
            }
        }
    }
    parts.join("\n")
}

/// 截取首个命中 token 周围的片段（按字符边界，前后约 40/80 字符），折叠空白；无命中回退前缀。
fn make_search_snippet(text: &str, tokens: &[String]) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = collapsed.to_lowercase();
    let byte_pos = tokens.iter().filter_map(|token| lower.find(token)).min();
    let chars: Vec<char> = collapsed.chars().collect();
    let char_pos = match byte_pos {
        Some(byte) => collapsed[..byte].chars().count(),
        None => 0,
    };
    let start = char_pos.saturating_sub(40);
    let end = (char_pos + 80).min(chars.len());
    let mut snippet: String = chars[start..end].iter().collect();
    if start > 0 {
        snippet.insert(0, '…');
    }
    if end < chars.len() {
        snippet.push('…');
    }
    snippet
}

// ── B2：会话阅读器深度能力（图片 / 块全文 / 批量删除 / 全文索引）──────────────

/// `agent_sessions_image`：读取会话内联（base64）或本地图片，返回 `data:<mt>;base64,...`。
///
/// 业务失败统一返回 `Ok({ ok: false, error })`（契约要求），仅意外错误走 `Err`。
pub fn get_image(payload: Value) -> Result<Value, String> {
    get_image_with_home(payload, &home_dir())
}

/// 测试可注入 home 的图片读取入口。
pub(crate) fn get_image_with_home(payload: Value, home: &Path) -> Result<Value, String> {
    match get_image_inner(&payload, home) {
        Ok(value) => Ok(value),
        Err(error) => Ok(json!({ "ok": false, "error": error })),
    }
}

fn get_image_inner(payload: &Value, home: &Path) -> Result<Value, String> {
    let provider_id = payload.get("providerId").and_then(Value::as_str).unwrap_or("");
    let source_path = payload.get("sourcePath").and_then(Value::as_str).unwrap_or("");
    let image = payload.get("image").ok_or("缺少 image")?;
    let image_obj = image.as_object().ok_or("image 必须是对象")?;
    let source = image_obj.get("source").ok_or("缺少 image.source")?;
    let source_obj = source.as_object().ok_or("image.source 必须是对象")?;
    let media_type = image_obj
        .get("mediaType")
        .and_then(Value::as_str)
        .unwrap_or("image/png");
    if !media_type.starts_with("image/") || media_type == "image/svg+xml" {
        return Err("仅支持位图图片（png/jpeg/gif/webp/bmp）".to_string());
    }
    let spec = provider_by_id(provider_id).ok_or_else(|| format!("未知 provider：{provider_id}"))?;
    let session_id = payload.get("sessionId").and_then(Value::as_str).unwrap_or("");

    let (bytes, final_media_type) = match source_obj.get("kind").and_then(Value::as_str) {
        Some("inline") => {
            let content = source_obj.get("content").ok_or("缺少 inline content")?;
            let bytes = resolve_inline_image(provider_id, source_path, session_id, home, content)?;
            (bytes, media_type.to_string())
        }
        Some("local_file") => {
            let path = source_obj
                .get("path")
                .and_then(Value::as_str)
                .ok_or("缺少 local_file.path")?;
            // 允许目录：provider 扫描根 + 会话源文件所在目录 + 同名 sidecar 目录 + 用户 home。
            let mut allowed: Vec<PathBuf> = (spec.roots)(home);
            if let Ok(canonical_source) = resolve_within_roots_ex(
                provider_id,
                source_path,
                home,
                &["jsonl", "zstd", "zst", "db", "sqlite", "sqlite3"],
            ) {
                if let Some(parent) = canonical_source.parent() {
                    allowed.push(parent.to_path_buf());
                }
                let sidecar = canonical_source.with_extension("");
                if sidecar.is_dir() {
                    allowed.push(sidecar);
                }
            }
            allowed.push(home.to_path_buf());
            let canonical = content::validate_local_image_path(path, &allowed)?;
            let bytes = fs::read(&canonical).map_err(|e| format!("读取图片失败：{e}"))?;
            let derived = content::image_media_type_from_ext(&canonical).to_string();
            let final_mt = if media_type.starts_with("image/") && media_type != "image/svg+xml" {
                media_type.to_string()
            } else {
                derived
            };
            (bytes, final_mt)
        }
        _ => return Err("image.source.kind 仅支持 inline / local_file".to_string()),
    };

    if bytes.len() as u64 > content::MAX_IMAGE_BYTES {
        return Err(format!("图片超过 {} 字节上限", content::MAX_IMAGE_BYTES));
    }
    let data_url = content::build_data_url(&final_media_type, &bytes);
    Ok(json!({
        "ok": true,
        "dataUrl": data_url,
        "mediaType": final_media_type,
        "size": bytes.len(),
    }))
}

/// 解析 inline 图片 ContentRef（本仓 `agent_image` 变体走详情缓存回取 `_data`；
/// 也兼容直接携带 data 的 `agent_inline_data`）。
fn resolve_inline_image(
    provider_id: &str,
    source_path: &str,
    session_id: &str,
    home: &Path,
    content_ref: &Value,
) -> Result<Vec<u8>, String> {
    match content_ref.get("kind").and_then(Value::as_str) {
        Some("agent_image") => {
            let message_index = content_ref
                .get("messageIndex")
                .and_then(Value::as_u64)
                .ok_or("agent_image 缺少 messageIndex")? as usize;
            let block_index = content_ref
                .get("blockIndex")
                .and_then(Value::as_u64)
                .ok_or("agent_image 缺少 blockIndex")? as usize;
            let transcript = load_cached_transcript(provider_id, source_path, session_id, home)?;
            let block = transcript
                .messages
                .get(message_index)
                .and_then(|m| m.get("blocks"))
                .and_then(Value::as_array)
                .and_then(|blocks| blocks.get(block_index))
                .ok_or("图片引用已过期（消息块不存在），请重新打开会话")?;
            let data = block
                .get("image")
                .and_then(|img| img.get("_data"))
                .and_then(Value::as_str)
                .or_else(|| block.get("_data").and_then(Value::as_str))
                .ok_or("图片内联数据缺失")?;
            content::decode_image_data(data)
        }
        Some("agent_inline_data") | Some("inline_data") => {
            let data = content_ref
                .get("data")
                .and_then(Value::as_str)
                .ok_or("inline content 缺少 data")?;
            content::decode_image_data(data)
        }
        Some("jsonl") | Some("file") | Some("sidecar") | Some("sqlite") => Err(
            "本仓暂不支持该 ContentRef 形态的图片回取，请使用 agent_image 引用".to_string(),
        ),
        _ => Err("不支持的 inline ContentRef 类型".to_string()),
    }
}

/// `agent_sessions_block_content`：按字符 offset/limit 读取块全文。
pub fn block_content(payload: Value) -> Result<Value, String> {
    block_content_with_home(payload, &home_dir())
}

/// 测试可注入 home 的块全文读取入口。
pub(crate) fn block_content_with_home(payload: Value, home: &Path) -> Result<Value, String> {
    let provider_id = payload.get("providerId").and_then(Value::as_str).unwrap_or("");
    let source_path = payload.get("sourcePath").and_then(Value::as_str).unwrap_or("");
    let content_ref = payload.get("contentRef").ok_or("缺少 contentRef")?;
    let session_id = payload.get("sessionId").and_then(Value::as_str).unwrap_or("");
    let offset = payload
        .get("offset")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(0);
    let limit = payload
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(content::DEFAULT_BLOCK_LIMIT);

    let transcript = load_cached_transcript(provider_id, source_path, session_id, home)?;
    let full = resolve_block_text(&transcript.messages, content_ref)?;
    let (text, total, limit_used, has_more) = content::paginate_chars(&full, offset, limit);
    Ok(json!({
        "text": text,
        "total": total,
        "offset": offset,
        "limit": limit_used,
        "hasMore": has_more,
    }))
}

/// 解析 `agent_block` ContentRef 为完整文本。
fn resolve_block_text(messages: &[Value], content_ref: &Value) -> Result<String, String> {
    match content_ref.get("kind").and_then(Value::as_str) {
        Some("agent_block") => {
            let message_index = content_ref
                .get("messageIndex")
                .and_then(Value::as_u64)
                .ok_or("agent_block 缺少 messageIndex")? as usize;
            let block_index = content_ref
                .get("blockIndex")
                .and_then(Value::as_u64)
                .ok_or("agent_block 缺少 blockIndex")? as usize;
            let block = messages
                .get(message_index)
                .and_then(|m| m.get("blocks"))
                .and_then(Value::as_array)
                .and_then(|blocks| blocks.get(block_index))
                .ok_or("块引用已过期（消息块不存在），请重新打开会话")?;
            content::block_text_from_message_block(block)
                .ok_or_else(|| "该块没有可读取的文本内容".to_string())
        }
        Some("agent_image") => Err("图片引用请调用 agent_sessions_image".to_string()),
        _ => Err("不支持的 contentRef 类型（本仓使用 agent_block 变体）".to_string()),
    }
}

/// `agent_sessions_delete_many`：逐条复用单删安全逻辑，单条失败不中断。
pub fn delete_many(payload: Value) -> Result<Value, String> {
    delete_many_with_home(payload, &home_dir())
}

/// 测试可注入 home 的批量删除入口。
pub(crate) fn delete_many_with_home(payload: Value, home: &Path) -> Result<Value, String> {
    let items = payload
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut outcomes = Vec::with_capacity(items.len());
    for item in items {
        let provider_id = item.get("providerId").and_then(Value::as_str).unwrap_or("");
        let session_id = item.get("sessionId").and_then(Value::as_str).unwrap_or("");
        let source_path = item.get("sourcePath").and_then(Value::as_str).unwrap_or("");
        let push_failure = |error: &str| {
            json!({
                "providerId": provider_id,
                "sessionId": session_id,
                "sourcePath": source_path,
                "success": false,
                "error": error,
            })
        };
        if provider_id.is_empty() || session_id.is_empty() {
            outcomes.push(push_failure("缺少 providerId/sessionId"));
            continue;
        }
        if source_path.trim().is_empty() {
            outcomes.push(push_failure("缺少 sourcePath"));
            continue;
        }
        match delete_with_home(
            json!({
                "providerId": provider_id,
                "sessionId": session_id,
                "sourcePath": source_path,
            }),
            home,
        ) {
            Ok(result) => {
                let success = result.get("success").and_then(Value::as_bool).unwrap_or(false);
                let error = result.get("error").and_then(Value::as_str).map(str::to_string);
                outcomes.push(json!({
                    "providerId": provider_id,
                    "sessionId": session_id,
                    "sourcePath": source_path,
                    "success": success,
                    "error": error,
                }));
            }
            Err(error) => outcomes.push(push_failure(&error)),
        }
    }
    Ok(json!({ "outcomes": outcomes }))
}

/// `agent_sessions_sync_index`：立即返回状态，后台线程构建 / 更新持久化全文索引。
pub fn sync_index(payload: Value) -> Result<Value, String> {
    Ok(search_index::start_sync(&payload))
}

/// `agent_sessions_index_status`：索引构建状态。
pub fn index_status(_payload: Value) -> Result<Value, String> {
    Ok(search_index::status_value())
}

/// `agent_sessions_clear_index`：清空内存与磁盘索引。
pub fn clear_index(_payload: Value) -> Result<Value, String> {
    Ok(search_index::clear_index())
}

/// `agent_sessions_cancel_content_search`：按 requestId 取消正在进行的搜索。
pub fn cancel_content_search(payload: Value) -> Result<Value, String> {
    let request_id = payload.get("requestId").and_then(Value::as_str).unwrap_or("");
    Ok(json!({ "cancelled": search_index::cancel_content_search(request_id) }))
}

/// `agent_sessions_settings_get`：读取会话页偏好设置（当前仅 preferredTerminal）。
pub fn settings_get(_payload: Value) -> Result<Value, String> {
    Ok(settings::settings_get_in(&super::config::store_dir()))
}

/// `agent_sessions_settings_save`：保存会话页偏好设置（原子写 `agent_sessions_settings.json`）。
pub fn settings_save(payload: Value) -> Result<Value, String> {
    Ok(settings::settings_save_in(
        &super::config::store_dir(),
        &payload,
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
            list_cache_remove(home, &canonical);
            persist_list_cache(home);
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
    fn parallel_parse_matches_serial_order_and_skips_bad_lines() {
        // 含空行 / 坏行 / 无尾换行 / 多字节 UTF-8 的 JSONL 字节缓冲。
        let lines: Vec<String> = (0..500)
            .map(|i| format!(r#"{{"index":{i},"text":"中文消息 {i} 🚀"}}"#))
            .collect();
        let mut body = lines.join("\n");
        body.push_str("\n{\"bad json{{{\n"); // 坏行
        body.push_str("\n\n"); // 空行
        // 最后一条无尾换行
        body.push_str(r#"{"index":500,"text":"最后一条"}"#);
        let data = body.as_bytes();

        let serial: Vec<Value> = {
            let mut out = Vec::new();
            parse_jsonl_bytes(data, false, |v| out.push(v.clone()));
            out
        };
        let parallel: Vec<Value> = {
            let mut out = Vec::new();
            parse_jsonl_bytes(data, true, |v| out.push(v.clone()));
            out
        };
        assert_eq!(serial, parallel, "并行与串行逐条相等");
        // 坏行 / 空行跳过：0..500 + 末条 500 共 501 条。
        assert_eq!(serial.len(), 501);
        assert_eq!(serial[0]["index"], 0);
        assert_eq!(serial.last().unwrap()["index"], 500);
    }

    #[test]
    fn split_segments_are_disjoint_complete_line_ranges() {
        let data = (0..200).map(|i| format!("line-{}\n", i)).collect::<String>();
        let bytes = data.as_bytes();
        let segments = split_jsonl_segments(bytes, PARSE_PARALLEL_MAX_SEGMENTS);
        let mut covered = 0usize;
        for (start, end) in &segments {
            assert!(end > start);
            assert_eq!(*start, covered);
            covered = *end;
        }
        assert_eq!(covered, bytes.len());
    }

    #[test]
    fn for_each_jsonl_reads_file_in_order_skipping_bad_lines() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sess.jsonl");
        let jsonl = [
            r#"{"index":0,"text":"第一条"}"#,
            "坏行 {{{",
            r#"{"index":1,"text":"第二条"}"#,
        ]
        .join("\n");
        fs::write(&path, format!("{jsonl}\n")).unwrap();
        let mut got: Vec<Value> = Vec::new();
        for_each_jsonl(&path, |v| got.push(v.clone())).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0]["index"], 0);
        assert_eq!(got[1]["index"], 1);
    }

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
    fn search_content_finds_body_marker_and_respects_provider_filter() {
        let dir = tempdir().unwrap();
        let home = dir.path();
        let root = home.join(".claude").join("projects").join("demo");
        fs::create_dir_all(&root).unwrap();
        let jsonl = [
            r#"{"type":"user","sessionId":"sess-search-1","cwd":"/proj/demo","timestamp":"2026-03-06T10:00:00Z","message":{"role":"user","content":"请处理唯一标记 zzq-search-marker-42 的需求"}}"#,
            r#"{"type":"assistant","sessionId":"sess-search-1","timestamp":"2026-03-06T10:01:00Z","message":{"role":"assistant","content":[{"type":"text","text":"已收到 zzq-search-marker-42"}]}}"#,
        ]
        .join("\n");
        fs::write(root.join("sess-search-1.jsonl"), jsonl).unwrap();

        let resp = search_content_with_home(json!({ "query": "zzq-search-marker-42" }), home).unwrap();
        assert_eq!(resp["total"], 1, "应聚合出 1 个命中会话：{resp}");
        let hit = &resp["hits"][0];
        assert_eq!(hit["providerId"], "claude");
        assert_eq!(hit["sessionId"], "sess-search-1");
        assert!(hit["matchCount"].as_u64().unwrap() >= 1);
        let snippet_text = hit["snippets"][0]["text"].as_str().unwrap_or("");
        assert!(
            snippet_text.contains("zzq-search-marker-42"),
            "片段应含命中词：{snippet_text}"
        );

        // provider 过滤排除 claude → 0 命中（不伪造其它 provider）
        let filtered = search_content_with_home(
            json!({ "query": "zzq-search-marker-42", "providerIds": ["codex"] }),
            home,
        )
        .unwrap();
        assert_eq!(filtered["total"], 0);

        // 无命中词 → 空 hits
        let none = search_content_with_home(
            json!({ "query": "完全不存在的词 qqq-nonexistent-99" }),
            home,
        )
        .unwrap();
        assert_eq!(none["total"], 0);

        // 空 query 报错（不返回全量）
        assert!(search_content_with_home(json!({ "query": "  " }), home).is_err());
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
        let home = dir.path();
        let file = home.join("s.jsonl");
        fs::write(&file, "{}\n").unwrap();
        let fp1 = list_fingerprint(&file, &[]).unwrap();

        // 未命中。
        assert!(list_cache_get(home, &file, &fp1).is_none());
        // 正缓存命中。
        list_cache_put(home, file.clone(), "codex", fp1.clone(), Some(json!({ "sessionId": "s1" })));
        assert_eq!(
            list_cache_get(home, &file, &fp1)
                .and_then(|m| m.map(|v| v["sessionId"].as_str().unwrap().to_string())),
            Some("s1".to_string())
        );
        // 负缓存（None）也命中，避免空/坏文件重复全量解析。
        let empty = home.join("empty.jsonl");
        fs::write(&empty, "").unwrap();
        let fp_empty = list_fingerprint(&empty, &[]).unwrap();
        list_cache_put(home, empty.clone(), "codex", fp_empty.clone(), None);
        assert_eq!(list_cache_get(home, &empty, &fp_empty), Some(None));

        // 仅改 mtime（长度不变）也失效。
        let future = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        let f = fs::File::options().write(true).open(&file).unwrap();
        f.set_modified(future).unwrap();
        drop(f);
        let fp_mtime = list_fingerprint(&file, &[]).unwrap();
        assert_ne!(fp_mtime, fp1);
        assert!(list_cache_get(home, &file, &fp_mtime).is_none());

        // 追加内容（size 变化）失效。
        fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap()
            .write_all(b"{\"x\":1}\n")
            .unwrap();
        let fp_size = list_fingerprint(&file, &[]).unwrap();
        assert_ne!(fp_size, fp_mtime);

        // prune：本 home 下不在 keep 集合的条目被清，其它 home（独立临时目录）保留。
        let other_dir = tempdir().unwrap();
        let other_file = other_dir.path().join("o.jsonl");
        fs::write(&other_file, "{}").unwrap();
        let fp_other = list_fingerprint(&other_file, &[]).unwrap();
        list_cache_put(
            other_dir.path(),
            other_file.clone(),
            "codex",
            fp_other.clone(),
            Some(json!({})),
        );
        let mut keep = std::collections::HashSet::new();
        keep.insert(file.clone());
        list_cache_prune(home, &keep);
        assert!(
            list_cache_get(home, &empty, &fp_empty).is_none(),
            "已删除/未枚举的本 home 条目应被清理"
        );
        assert!(
            list_cache_get(other_dir.path(), &other_file, &fp_other).is_some(),
            "其它 home 条目不得被误删"
        );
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
        fs::write(&file, format!("{initial}\n")).unwrap();

        // 首次：全量解析一次。
        let first = list_with_home(dir.path(), Region::Cn).unwrap();
        assert_eq!(first["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(list_scan_misses(&file), 1);

        // 第二次未变化：缓存命中，不再解析。
        let second = list_with_home(dir.path(), Region::Cn).unwrap();
        assert_eq!(second["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(list_scan_misses(&file), 1, "未变化文件不得重复全量解析");

        // 追加一条新的用户消息（mtime/size 变化）：codex 走增量续扫（只读尾部新增行），
        // 不再全量重扫；摘要（取最后一条 user 文本）随增量更新。
        let appended = r#"{"type":"response_item","timestamp":"2026-03-06T10:00:02Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"追加的用户提问"}]}}"#;
        fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap()
            .write_all(format!("\n{appended}\n").as_bytes())
            .unwrap();
        let third = list_with_home(dir.path(), Region::Cn).unwrap();
        assert_eq!(third["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(list_scan_misses(&file), 1, "追加走增量续扫，不再全量重扫");
        let summary = third["sessions"][0]["summary"].as_str().unwrap_or("");
        assert!(summary.contains("追加的用户提问"), "摘要应反映最新 user 记录：{summary}");
        assert_eq!(third["sessions"][0]["sizeBytes"].as_u64(), Some(fs::metadata(&file).unwrap().len()));
    }

    #[test]
    fn list_concurrent_invocations_return_equivalent_sessions() {
        let dir = tempdir().unwrap();
        let codex_root = dir.path().join(".codex").join("sessions");
        fs::create_dir_all(&codex_root).unwrap();
        let make = |name: &str, cid: &str| {
            let file = codex_root.join(name);
            let line = format!(
                r#"{{"type":"session_meta","timestamp":"2026-03-06T10:00:00Z","payload":{{"id":"{cid}","cwd":"/proj/{cid}"}}}}"#
            );
            fs::write(&file, line).unwrap();
        };
        make(
            "rollout-2026-03-06T10-00-00-aaa-1111-2222-3333-444444444444.jsonl",
            "cid-A",
        );
        make(
            "rollout-2026-03-06T10-00-00-bbb-1111-2222-3333-555555555555.jsonl",
            "cid-B",
        );

        // 基线：单线程一次。
        let baseline = list_with_home(dir.path(), Region::Cn).unwrap();
        let mut baseline_ids: Vec<String> = baseline["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m.get("sessionId").and_then(Value::as_str).map(str::to_string))
            .collect();
        baseline_ids.sort();

        // 多线程并发重复列表：缓存读 / 未命中解析都必须返回等价结果，不得漏条 / 重复。
        let home = dir.path().to_path_buf();
        let mut handles = Vec::new();
        for _ in 0..4 {
            let home = home.clone();
            handles.push(std::thread::spawn(move || {
                let out = list_with_home(&home, Region::Cn).unwrap();
                let mut ids: Vec<String> = out["sessions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|m| m.get("sessionId").and_then(Value::as_str).map(str::to_string))
                    .collect();
                ids.sort();
                ids
            }));
        }
        for h in handles {
            let ids = h.join().unwrap();
            assert_eq!(ids, baseline_ids, "并发列表结果必须与基线等价");
        }
    }

    #[test]
    fn ledger_fallback_fingerprint_invalidates_on_add_or_change() {
        let dir = tempdir().unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(dir.path());
        let ws = dir.path().join(".workbuddy").join("projects").join("ws");
        fs::create_dir_all(&ws).unwrap();
        let a = ws.join("cid-A.jsonl");
        fs::write(&a, r#"{"cwd":"/proj/alpha"}"#).unwrap();

        // 未变化：指纹稳定（同一目录两次读取一致）。
        let fp1 = projects_fallback_fingerprint(Region::Cn);
        let fp2 = projects_fallback_fingerprint(Region::Cn);
        assert_eq!(fp1, fp2, "未变化的回退源指纹必须稳定");

        // 新增 jsonl：文件数量变化，指纹失效。
        let b = ws.join("cid-B.jsonl");
        fs::write(&b, r#"{"cwd":"/proj/beta"}"#).unwrap();
        let fp_added = projects_fallback_fingerprint(Region::Cn);
        assert_ne!(fp_added, fp1, "新增回退 jsonl 后指纹应变化");

        // 修改既有 jsonl：字节长度 / mtime 变化，指纹再次失效。
        fs::write(&a, r#"{"cwd":"/proj/alpha","title":"改后的标题"}"#).unwrap();
        let fp_changed = projects_fallback_fingerprint(Region::Cn);
        assert_ne!(fp_changed, fp_added, "修改回退 jsonl 后指纹应变化");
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

    // ── B2：消息块装饰 / 块全文分页 / 图片 / 批量删除 ──────────────────────

    #[test]
    fn messages_decorates_long_text_with_full_ref_and_block_content_paginates() {
        let dir = tempdir().unwrap();
        let home = dir.path();
        let project = home.join(".claude").join("projects").join("proj-b2");
        fs::create_dir_all(&project).unwrap();
        let file = project.join("sess-long.jsonl");
        let long_text = "A".repeat(20_001);
        let record = json!({
            "type": "assistant",
            "sessionId": "sess-long",
            "timestamp": "2026-12-23T10:00:00Z",
            "message": { "role": "assistant", "content": [{"type": "text", "text": long_text}] }
        });
        fs::write(&file, record.to_string()).unwrap();

        let resp = messages_with_home(
            json!({ "providerId": "claude", "sourcePath": file.to_str().unwrap(), "limit": 100 }),
            home,
        )
        .unwrap();
        let block = &resp["messages"][0]["blocks"][0];
        assert_eq!(block["text"].as_str().unwrap().chars().count(), 20_000);
        let full = block["full"].clone();
        assert_eq!(full["kind"], "agent_block");
        assert_eq!(full["messageIndex"], 0);
        assert_eq!(full["blockIndex"], 0);
        assert_eq!(full["field"], "text");

        // 第一页 5000 字符，hasMore。
        let page1 = block_content_with_home(
            json!({
                "providerId": "claude",
                "sourcePath": file.to_str().unwrap(),
                "contentRef": full,
                "offset": 0,
                "limit": 5000,
            }),
            home,
        )
        .unwrap();
        assert_eq!(page1["total"], 20_001);
        assert_eq!(page1["text"].as_str().unwrap().chars().count(), 5000);
        assert_eq!(page1["offset"], 0);
        assert_eq!(page1["limit"], 5000);
        assert_eq!(page1["hasMore"], true);

        // 越界 offset 返回空 text，total 仍为全文长度。
        let over = block_content_with_home(
            json!({
                "providerId": "claude",
                "sourcePath": file.to_str().unwrap(),
                "contentRef": full,
                "offset": 99_999,
                "limit": 5000,
            }),
            home,
        )
        .unwrap();
        assert_eq!(over["text"], "");
        assert_eq!(over["total"], 20_001);
        assert_eq!(over["hasMore"], false);
    }

    #[test]
    fn get_image_inline_claude_tool_result_returns_data_url() {
        let dir = tempdir().unwrap();
        let home = dir.path();
        let project = home.join(".claude").join("projects").join("proj-img");
        fs::create_dir_all(&project).unwrap();
        let file = project.join("sess-img.jsonl");
        let record = json!({
            "type": "user",
            "sessionId": "sess-img",
            "timestamp": "2026-12-23T10:00:00Z",
            "message": { "role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "t1", "content": [
                    {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AQID"}}
                ]}
            ]}
        });
        fs::write(&file, record.to_string()).unwrap();

        let resp = messages_with_home(
            json!({ "providerId": "claude", "sourcePath": file.to_str().unwrap() }),
            home,
        )
        .unwrap();
        let image_block = resp["messages"][0]["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["type"] == "image")
            .expect("应抽出 image 块");
        assert_eq!(image_block["image"]["source"]["kind"], "inline");
        assert_eq!(image_block["image"]["source"]["content"]["kind"], "agent_image");

        let result = get_image_with_home(
            json!({
                "providerId": "claude",
                "sourcePath": file.to_str().unwrap(),
                "image": image_block["image"].clone(),
            }),
            home,
        )
        .unwrap();
        assert_eq!(result["ok"], true);
        assert_eq!(result["mediaType"], "image/png");
        assert_eq!(result["size"], 3);
        assert!(result["dataUrl"].as_str().unwrap().starts_with("data:image/png;base64,"));
        assert!(result["dataUrl"].as_str().unwrap().contains("AQID"));
    }

    #[test]
    fn get_image_local_file_enforces_home_and_extension() {
        let dir = tempdir().unwrap();
        let home = dir.path();
        let project = home.join(".claude").join("projects").join("proj-loc");
        fs::create_dir_all(&project).unwrap();
        let session = project.join("sess-loc.jsonl");
        fs::write(&session, "{}").unwrap();
        let inside = home.join("shot.png");
        fs::write(&inside, [0x89u8, 0x50, 0x4E, 0x47]).unwrap();

        // home 内位图放行。
        let ok = get_image_with_home(
            json!({
                "providerId": "claude",
                "sourcePath": session.to_str().unwrap(),
                "image": {"source": {"kind": "local_file", "path": inside.to_str().unwrap()}, "mediaType": "image/png", "size": 4}
            }),
            home,
        )
        .unwrap();
        assert_eq!(ok["ok"], true, "home 内图片应放行：{ok}");

        // home 外文件拒绝。
        let outside_dir = tempdir().unwrap();
        let outside = outside_dir.path().join("evil.png");
        fs::write(&outside, [1u8, 2, 3]).unwrap();
        let denied = get_image_with_home(
            json!({
                "providerId": "claude",
                "sourcePath": session.to_str().unwrap(),
                "image": {"source": {"kind": "local_file", "path": outside.to_str().unwrap()}, "mediaType": "image/png", "size": 3}
            }),
            home,
        )
        .unwrap();
        assert_eq!(denied["ok"], false);
        assert!(denied["error"].as_str().unwrap().contains("允许"));

        // 非位图扩展名拒绝。
        let exe = home.join("evil.exe");
        fs::write(&exe, b"x").unwrap();
        let bad_ext = get_image_with_home(
            json!({
                "providerId": "claude",
                "sourcePath": session.to_str().unwrap(),
                "image": {"source": {"kind": "local_file", "path": exe.to_str().unwrap()}, "mediaType": "image/png", "size": 1}
            }),
            home,
        )
        .unwrap();
        assert_eq!(bad_ext["ok"], false);
    }

    #[test]
    fn get_image_sqlite_opencode_inline_and_local_file_return_data_url() {
        // B3：SQLite 来源 provider（opencode）的 inline base64 与 local_file 两种 kind 都要能真实回取。
        let dir = tempdir().unwrap();
        let home = dir.path();
        let db_dir = home.join(".local").join("share").join("opencode");
        fs::create_dir_all(&db_dir).unwrap();
        let db = db_dir.join("opencode.db");
        let shot = db_dir.join("shot.png");
        fs::write(&shot, [0x89u8, 0x50, 0x4E, 0x47, 0x0D, 0x0A]).unwrap();

        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE session_v2 (
                id TEXT PRIMARY KEY, project_id TEXT NOT NULL, title TEXT, model TEXT,
                time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, directory TEXT,
                slug TEXT NOT NULL DEFAULT 's', version TEXT NOT NULL DEFAULT '1');
             CREATE TABLE session_message (
                id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL, seq INTEGER NOT NULL,
                time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_v2 (id,project_id,title,model,time_created,time_updated,directory)
             VALUES ('ses-img','p','图',NULL,1,2,'/p')",
            [],
        )
        .unwrap();
        let local_url = format!("file:///{}", shot.to_string_lossy().replace('\\', "/"));
        let data_json = json!({
            "text": "看图",
            "content": [
                { "type": "file", "mime": "image/png", "url": "data:image/png;base64,AQID" },
                { "type": "file", "mime": "image/png", "url": local_url }
            ]
        })
        .to_string();
        conn.execute(
            "INSERT INTO session_message (id,session_id,type,seq,time_created,time_updated,data)
             VALUES ('m1','ses-img','user',1,1,1,?1)",
            rusqlite::params![data_json],
        )
        .unwrap();
        drop(conn);

        let resp = messages_with_home(
            json!({
                "providerId": "opencode",
                "sourcePath": db.to_str().unwrap(),
                "sessionId": "ses-img",
            }),
            home,
        )
        .unwrap();
        let blocks = resp["messages"][0]["blocks"].as_array().unwrap();
        let inline = blocks
            .iter()
            .find(|b| b["image"]["source"]["kind"] == "inline")
            .expect("应抽出 inline 图片块");
        let local = blocks
            .iter()
            .find(|b| b["image"]["source"]["kind"] == "local_file")
            .expect("应抽出 local_file 图片块");
        assert_eq!(inline["image"]["source"]["content"]["kind"], "agent_image");

        let inline_resp = get_image_with_home(
            json!({
                "providerId": "opencode",
                "sourcePath": db.to_str().unwrap(),
                "sessionId": "ses-img",
                "image": inline["image"].clone(),
            }),
            home,
        )
        .unwrap();
        assert_eq!(inline_resp["ok"], true, "inline 回取失败：{inline_resp}");
        assert!(inline_resp["dataUrl"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,"));
        assert!(inline_resp["dataUrl"].as_str().unwrap().contains("AQID"));

        let local_resp = get_image_with_home(
            json!({
                "providerId": "opencode",
                "sourcePath": db.to_str().unwrap(),
                "sessionId": "ses-img",
                "image": local["image"].clone(),
            }),
            home,
        )
        .unwrap();
        assert_eq!(local_resp["ok"], true, "local_file 回取失败：{local_resp}");
        assert_eq!(local_resp["size"], 6);
    }

    #[test]
    fn delete_many_reuses_single_delete_and_reports_per_item() {
        let dir = tempdir().unwrap();
        let home = dir.path();
        let codex_root = home.join(".codex").join("sessions");
        fs::create_dir_all(&codex_root).unwrap();
        let f1 = codex_root.join("rollout-1.jsonl");
        let f2 = codex_root.join("rollout-2.jsonl");
        fs::write(&f1, "{}").unwrap();
        fs::write(&f2, "{}").unwrap();

        let result = delete_many_with_home(
            json!({ "items": [
                {"providerId": "codex", "sessionId": "s1", "sourcePath": f1.to_str().unwrap()},
                {"providerId": "codex", "sessionId": "s1", "sourcePath": f2.to_str().unwrap()},
                {"providerId": "codex", "sessionId": "s1", "sourcePath": f1.to_str().unwrap()},
                {"providerId": "codex", "sessionId": "s3"}
            ]}),
            home,
        )
        .unwrap();
        let outcomes = result["outcomes"].as_array().unwrap();
        assert_eq!(outcomes.len(), 4);
        assert_eq!(outcomes[0]["sourcePath"], f1.to_str().unwrap());
        assert_eq!(outcomes[1]["sourcePath"], f2.to_str().unwrap());
        assert_eq!(outcomes[2]["sourcePath"], f1.to_str().unwrap());
        assert_eq!(outcomes[0]["success"], true);
        assert_eq!(outcomes[1]["success"], true);
        assert_eq!(outcomes[2]["success"], false);
        assert_eq!(outcomes[3]["success"], false);
        assert!(outcomes[3]["error"].as_str().unwrap().contains("sourcePath"));
        assert!(!f1.exists());
        assert!(!f2.exists());
    }

    #[test]
    fn list_disk_cache_replay_matches_live_scan() {
        let dir = tempdir().unwrap();
        let home = dir.path();
        let project = home.join(".claude").join("projects").join("p");
        fs::create_dir_all(&project).unwrap();
        let file = project.join("eq.jsonl");
        let records = [
            r#"{"type":"user","sessionId":"eq1","timestamp":"2026-03-06T10:00:00Z","message":{"role":"user","content":"缓存等价校验 A"}}"#,
            r#"{"type":"assistant","sessionId":"eq1","timestamp":"2026-03-06T10:00:01Z","message":{"role":"assistant","content":[{"type":"text","text":"缓存等价校验 B"}]}}"#,
        ]
        .join("\n");
        fs::write(&file, records).unwrap();

        // 冷解析一次：填充内存 overlay 并原子写回磁盘缓存。
        let cold = list_with_home(home, Region::Cn).unwrap();

        // 只清内存 overlay、保留磁盘文件：下次由磁盘缓存重放（模拟新进程冷启动命中磁盘缓存）。
        {
            let mut map = list_cache_lock();
            map.remove(home);
        }
        let replay = list_with_home(home, Region::Cn).unwrap();

        // 缓存重放与全量实时扫描：排序 / 去重 / 分组 / 计数字段逐字节一致。
        assert_eq!(
            serde_json::to_string(&cold).unwrap(),
            serde_json::to_string(&replay).unwrap()
        );
    }

    #[test]
    fn messages_paginated_decoration_matches_full_decoration() {
        let dir = tempdir().unwrap();
        let project = dir.path().join(".claude").join("projects").join("p");
        fs::create_dir_all(&project).unwrap();
        let file = project.join("page-eq.jsonl");
        let long = "x".repeat(content::BLOCK_PREVIEW_CHARS + 20);
        let mut records = Vec::new();
        for i in 0..6 {
            if i == 2 {
                records.push(format!(
                    r#"{{"type":"assistant","sessionId":"pe","timestamp":"2026-03-06T10:00:{i:02}Z","message":{{"role":"assistant","content":[{{"type":"text","text":"{long}"}}]}}}}"#
                ));
            } else if i == 5 {
                records.push(r#"{"type":"user","sessionId":"pe","timestamp":"2026-03-06T10:00:05Z","message":{"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"AQID"}}]}}"#.to_string());
            } else {
                records.push(format!(
                    r#"{{"type":"user","sessionId":"pe","timestamp":"2026-03-06T10:00:{i:02}Z","message":{{"role":"user","content":"第 {i} 条"}}}}"#
                ));
            }
        }
        fs::write(&file, records.join("\n")).unwrap();
        let path = file.to_string_lossy().into_owned();

        let full = messages_with_home(
            json!({ "providerId": "claude", "sourcePath": path }),
            dir.path(),
        )
        .unwrap();
        let page_a = messages_with_home(
            json!({ "providerId": "claude", "sourcePath": path, "offset": 0, "limit": 3 }),
            dir.path(),
        )
        .unwrap();
        let page_b = messages_with_home(
            json!({ "providerId": "claude", "sourcePath": path, "offset": 3, "limit": 3 }),
            dir.path(),
        )
        .unwrap();

        let mut reconstructed: Vec<Value> = Vec::new();
        reconstructed.extend(page_a["messages"].as_array().unwrap().iter().cloned());
        reconstructed.extend(page_b["messages"].as_array().unwrap().iter().cloned());

        // 分页局部装饰（带全局 base 偏移）与全量装饰逐消息一致：ContentRef 索引、预览、图片引用。
        assert_eq!(full["messages"].as_array().unwrap().clone(), reconstructed);

        // 长文本块 full 引用 messageIndex 必须是全局下标 2；图片块 agent_image 引用 messageIndex = 5。
        let full_block = &full["messages"][2]["blocks"][0];
        assert_eq!(full_block["full"]["messageIndex"], 2);
        let img_block = &full["messages"][5]["blocks"][0];
        assert_eq!(img_block["image"]["source"]["content"]["messageIndex"], 5);
    }

    #[test]
    fn search_fallback_exposes_index_status_fields() {
        let dir = tempdir().unwrap();
        let root = dir.path().join(".claude").join("projects").join("p");
        fs::create_dir_all(&root).unwrap();
        let file = root.join("s-search.jsonl");
        fs::write(
            &file,
            r#"{"type":"user","sessionId":"sf","timestamp":"2026-03-06T10:00:00Z","message":{"role":"user","content":"zzq-status-marker-77"}}"#,
        )
        .unwrap();
        let resp = search_content_with_home(json!({ "query": "zzq-status-marker-77" }), dir.path()).unwrap();
        assert!(resp.get("indexBuilding").and_then(Value::as_bool).is_some());
        assert!(resp.get("indexState").and_then(Value::as_str).is_some());
        assert_eq!(resp["hits"].as_array().unwrap().len(), 1);
    }

    /// C3 S2：可启动目标注册表与前端 `agent-switch-targets.ts` 的黄金对拍。
    ///
    /// 首次生成 / 有意变更后重生成：
    /// `UPDATE_GOLDEN=1 cargo test -p buddy-switch-core session_open_targets_golden_is_stable`
    #[test]
    fn session_open_targets_golden_is_stable() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/golden/session-open-targets.json"
        );
        let entries: Vec<Value> = SESSION_OPEN_TARGETS
            .iter()
            .map(|(provider_id, command)| {
                json!({
                    "providerId": provider_id,
                    "command": command,
                    "importable": SESSION_IMPORT_TARGETS.contains(provider_id),
                })
            })
            .collect();
        let actual = serde_json::to_string_pretty(&entries).expect("序列化 SESSION_OPEN_TARGETS");
        if std::env::var("UPDATE_GOLDEN").ok().as_deref() == Some("1") {
            let file = std::path::Path::new(path);
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent).expect("创建 golden 目录");
            }
            std::fs::write(file, format!("{actual}\n")).expect("写 golden");
            return;
        }
        let expected = std::fs::read_to_string(path).unwrap_or_else(|error| {
            panic!(
                "读不到 {path}: {error}；首次生成用 \
                 `UPDATE_GOLDEN=1 cargo test -p buddy-switch-core session_open_targets_golden_is_stable`"
            )
        });
        assert_eq!(
            actual.trim(),
            expected.trim(),
            "SESSION_OPEN_TARGETS 表变了：确认是有意变更后 UPDATE_GOLDEN=1 重生成，并同步前端 agent-switch-targets.ts"
        );
    }

    #[test]
    fn open_target_command_matches_registry_and_has_no_resume() {
        let home = Path::new("C:/fake-home");
        for (provider_id, command) in SESSION_OPEN_TARGETS {
            let planned = open_target_command(provider_id, home)
                .unwrap_or_else(|| panic!("注册表目标 {provider_id} 应能现算命令"));
            assert!(
                planned.contains(command),
                "{provider_id} 命令应包含展示命令 {command}: {planned}"
            );
            assert!(
                !planned.contains("--resume"),
                "新会话打开绝不带 --resume: {planned}"
            );
        }
        // 不可程序化启动 / 无公开 CLI 契约的目标必须拒绝，并给可读原因。
        for provider_id in ["agy", "zcode", "dsh", "unknown", ""] {
            assert!(
                open_target_command(provider_id, home).is_none(),
                "{provider_id} 不应提供打开命令"
            );
        }
    }

    #[test]
    fn resume_terminal_plan_opens_new_target_session() {
        let home = tempdir().unwrap();
        let plan = resume_terminal_plan_with_home(
            json!({ "targetProviderId": "claude", "providerId": "codex", "sessionId": "missing" }),
            home.path(),
        )
        .expect("claude 可打开；源会话缺失不应阻断");
        assert_eq!(plan["mode"], json!("new"));
        assert_eq!(plan["targetProviderId"], json!("claude"));
        assert_eq!(plan["command"], json!("claude"));
        assert!(plan["cwd"].is_null(), "源会话未命中时 cwd 应为空");
        assert!(plan.get("providerId").is_none(), "新会话模式不回传源会话字段");

        let kimi = resume_terminal_plan_with_home(json!({ "targetProviderId": "kimi" }), home.path())
            .expect("kimi 可打开");
        assert!(kimi["command"].as_str().unwrap().contains(".kimi-code"));
        assert!(!kimi["command"].as_str().unwrap().contains("--session"));

        let blocked = resume_terminal_plan_with_home(json!({ "targetProviderId": "agy" }), home.path())
            .expect_err("agy 不得提供打开");
        assert!(blocked.contains("没有公开的新会话启动命令"), "{blocked}");

        let missing = resume_terminal_plan_with_home(json!({ "region": "cn" }), home.path())
            .expect_err("既无源会话也无目标时应报错");
        assert!(missing.contains("缺少 providerId / sessionId"), "{missing}");
    }

    #[test]
    fn session_project_dir_reads_scanned_meta_only() {
        let list = json!({
            "sessions": [
                { "providerId": "codex", "sessionId": "s1", "projectDir": "  D:/work/proj  " },
                { "providerId": "claude", "sessionId": "s2", "projectDir": "   " },
                { "providerId": "claude", "sessionId": "s3" }
            ]
        });
        assert_eq!(
            session_project_dir(&list, "codex", "s1").as_deref(),
            Some("D:/work/proj")
        );
        assert!(session_project_dir(&list, "claude", "s2").is_none());
        assert!(session_project_dir(&list, "claude", "s3").is_none());
        assert!(session_project_dir(&list, "claude", "absent").is_none());
    }
}
