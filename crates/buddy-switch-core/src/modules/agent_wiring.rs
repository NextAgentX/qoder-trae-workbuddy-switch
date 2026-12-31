//! 方向 D · 客户端接入闭环：把「额度」送到用户手里的最后一公里。
//!
//! ## 它做什么
//!
//! 把本网关的端点 / Key / 模型，**外科式**写进受支持 Agent 客户端的官方配置入口：
//!
//! | 目标 id | 客户端 | 配置文件（相对用户主目录） | 格式 | 托管块 |
//! |:--|:--|:--|:--|:--|
//! | `claude-code` | Claude Code | `~/.claude/settings.json` | JSON | 顶层 `env` |
//! | `codex` | Codex CLI | `~/.codex/config.toml` | TOML | 标记块 `[model_providers.buddy-switch]` |
//! | `opencode` | OpenCode | `~/.config/opencode/opencode.jsonc` | JSONC | 顶层 `provider` |
//! | `dsh` | DeepSeek Harness | `~/.dsh/profiles/{web,desktop,headless,acp}/cordis.patch.yml` + `~/.dsh/.credentials.yaml` + `~/.dsh/.env` | Yaml/Env | 多 profile 补丁序列 + refs + `.env` 三件联动（`dsh.rs`） |
//! | `kimi` | Kimi Code | `~/.kimi-code/config.toml` | TOML | `[providers.buddy-switch]` |
//! | `zcode` | ZCode | `~/.zcode/v2/provider_config.json` | JSON | 顶层 `provider` |
//! | `codebuddy` | CodeBuddy | `~/.codebuddy/models.json` | JSON | 顶层 `models` 数组 |
//! | `gemini` | Gemini CLI | `~/.gemini/.env` | Env | 标记块内 `KEY=VALUE` |
//! | `copilot` | GitHub Copilot | `~/.copilot/providers.json` | JSON | 顶层 `providers` 数组 |
//! | `pi` | Pi | `~/.pi/agent/models.json` | JSON | 顶层 `providers` |
//! | `grokbuild` | Grok Build | `~/.grok/config.toml` | TOML | `[models.buddy-switch]` |
//! | `mcode` | MiniMax Code | `~/.minimax/config.yaml` | Yaml | 标记块 `custom_provider` |
//! | `agy` | Antigravity | `~/.gemini/config/config.json` | JSON | 根级 `gateway` / `models` |
//! | `omp` | Oh My Pi | `~/.omp/agent/models.yml` | Yaml | 标记块 `providers` |
//!
//! ## 写操作纪律（红线，逐条对应方向稿 D1 / D2）
//!
//! 1. **预检失败 0 写入**：JSON / JSONC 目标先解析现有文件；解析失败即中止，原文件字节不变。
//! 2. **先备份 → 再写入 → 回读校验 → 失败回滚**：备份落在本工具自己的状态目录
//!    （`<base>/.buddy-switch/agent-wiring/<target>/backups/<iso>/`），不污染客户端目录；
//!    写入后自读一遍校验托管块 == 期望值；任何一步失败都把原字节写回。
//! 3. **只动自己的块 / 字段**：还原（[`restore`]）核对最后写入版本并恢复首次备份；冲突则停止。
//! 4. **指纹漂移检测**：[`apply`] 后把托管块的 SHA-256 指纹记进状态记录；[`verify`] 比对当前
//!    文件里的托管块指纹，判 `wired` / `drifted` / `not-wired` / `parse-failed`。
//! 5. **凭据红线**：本模块产出 / 写入的文本不得命中 [`super::backup::CREDENTIAL_KEYS`]
//!    （键名层面；接入写入的是本网关自己的 `sk-uni-…` Key，不落 access_token / refresh_token / jwt 等键）。
//!
//! ## 边界与已知限制
//!
//! - 本模块**不碰**客户端私有协议，只写官方支持的配置入口；不替用户创建 / 吊销网关 Key
//!   （Key 由命令面从既有网关 Key 体系带入，见 D3 后续迭代）。
//! - TOML / Env / Yaml 目标用 **标记块**（`# >>> buddy-switch` / `# <<< buddy-switch`）圈定托管段，
//!   不做整文件解析；块外文本逐字不动。
//! - JSON / JSONC 的顶层对象块走 `live_patch` 保序补丁：只替换该块的值，块外**键顺序 /
//!   空白 / 注释逐字保留**；托管块内部以 2 空格缩进重排。根级合并、数组块与专用结构
//!   （zcode / grokbuild / mcode / omp / dsh）仍走整文件重渲染。
//! - 进程守卫（客户端运行中拒写）：CLI 类目标按映像名判定；IDE 类目标的进程名判定列入后续迭代。

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use super::backup::contains_credential_key;
use super::config::{atomic_write, home_dir, utc_iso};
use super::error_code::{AppError, ErrorCode};
use super::process;
use super::runtime_log;

pub(crate) mod dsh;
mod baseline;

pub(super) static WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

// ---------------------------------------------------------------------------
// 目标规格表
// ---------------------------------------------------------------------------

/// 配置文件格式档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WiringFormat {
    /// 纯 JSON（`settings.json` / `profiles.json`）。
    Json,
    /// 带注释的 JSONC（`opencode.jsonc`）—— 解析前先剥离注释，写入时块外注释属于已知限制。
    Jsonc,
    /// TOML（`config.toml`）—— 用标记块圈定托管段，不做整文件解析。
    Toml,
    /// 环境变量文件（`KEY=VALUE` 行）—— 用标记块圈定托管段。
    Env,
    /// YAML（`config.yaml` / `models.yml`）—— 用标记块圈定托管段，不做整文件解析。
    Yaml,
}

impl WiringFormat {
    /// 协议线字符串（前端 / 报告原样回传，发布后不得改名）。
    pub fn as_str(self) -> &'static str {
        match self {
            WiringFormat::Json => "json",
            WiringFormat::Jsonc => "jsonc",
            WiringFormat::Toml => "toml",
            WiringFormat::Env => "env",
            WiringFormat::Yaml => "yaml",
        }
    }
}

/// 单个被托管的配置文件规格（多文件客户端可在 [`AgentTargetSpec::extra_files`] 追加）。
#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentFileSpec {
    pub format: WiringFormat,
    /// 相对用户主目录的路径段。
    pub path_rel: &'static [&'static str],
    /// JSON：顶层托管块键；TOML：节名；Env/Yaml：顶层托管键名；`__root__` 表示根级合并。
    pub managed_block: &'static str,
}

/// 一个「可被本工具一键接入」的 Agent 客户端目标。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTargetSpec {
    /// 稳定标识（命令参数 / 状态目录名 / 错误参数）。**发布后不得改名**。
    pub id: &'static str,
    /// 跨子系统统一客户端键（`agent_sessions` / `mcp_center` 的表用同一套 id；
    /// 接入 id 与它们不一致时由本字段归一，如 `claude-code` → `claude`）。
    pub client_id: &'static str,
    /// 写入语义：`true` = 合并式（只写托管块，与客户端既有配置共存）；
    /// `false` = 独占覆盖（整文件即本工具的配置）。当前 14 个目标全部为合并式。
    pub additive: bool,
    /// 品牌展示名（英文品牌名，不翻译；前端可再叠 i18n 标签）。
    pub name: &'static str,
    pub format: WiringFormat,
    /// 相对用户主目录的路径段（主配置文件）。
    pub path_rel: &'static [&'static str],
    /// 托管块在文件里的顶层键名（JSON / JSONC）或 provider 块名（TOML 仅作展示）。
    pub managed_block: &'static str,
    /// 进程映像名（Windows 带 `.exe`；macOS/Linux 去后缀）。apply 前守卫据此判客户端是否在跑；
    /// 空串表示本目标暂不做进程守卫。
    pub process_image: &'static str,
    /// 附加配置文件（多文件客户端）；空表示仅主文件。
    pub extra_files: &'static [AgentFileSpec],
}

const ROOT_BLOCK: &str = "__root__";

/// 全部接入目标（冻结接口：id 不得改名）。
pub const TARGETS: &[AgentTargetSpec] = &[
    AgentTargetSpec {
        id: "claude-code",
        client_id: "claude",
        additive: true,
        name: "Claude Code",
        format: WiringFormat::Json,
        path_rel: &[".claude", "settings.json"],
        managed_block: "env",
        process_image: "claude.exe",
        extra_files: &[],
    },
    AgentTargetSpec {
        id: "codex",
        client_id: "codex",
        additive: true,
        name: "Codex",
        format: WiringFormat::Toml,
        path_rel: &[".codex", "config.toml"],
        managed_block: "model_providers.buddy-switch",
        process_image: "codex.exe",
        extra_files: &[],
    },
    AgentTargetSpec {
        id: "opencode",
        client_id: "opencode",
        additive: true,
        name: "opencode",
        format: WiringFormat::Jsonc,
        path_rel: &[".config", "opencode", "opencode.jsonc"],
        managed_block: "provider",
        process_image: "opencode.exe",
        extra_files: &[],
    },
    AgentTargetSpec {
        id: "dsh",
        client_id: "dsh",
        additive: true,
        name: "DeepSeek Harness",
        format: WiringFormat::Yaml,
        path_rel: &[".dsh", "cordis.patch.yml"],
        managed_block: "providers",
        process_image: "dsh.exe",
        extra_files: &[],
    },
    AgentTargetSpec {
        id: "kimi",
        client_id: "kimi",
        additive: true,
        name: "Kimi Code",
        format: WiringFormat::Toml,
        path_rel: &[".kimi-code", "config.toml"],
        managed_block: "providers.buddy-switch",
        process_image: "kimi.exe",
        extra_files: &[],
    },
    AgentTargetSpec {
        id: "zcode",
        client_id: "zcode",
        additive: true,
        name: "ZCode",
        format: WiringFormat::Json,
        path_rel: &[".zcode", "v2", "provider_config.json"],
        managed_block: "provider",
        process_image: "zcode.exe",
        extra_files: &[],
    },
    AgentTargetSpec {
        id: "codebuddy",
        client_id: "codebuddy",
        additive: true,
        name: "CodeBuddy",
        format: WiringFormat::Json,
        path_rel: &[".codebuddy", "models.json"],
        managed_block: "models",
        process_image: "codebuddy.exe",
        extra_files: &[],
    },
    AgentTargetSpec {
        id: "gemini",
        client_id: "gemini",
        additive: true,
        name: "Gemini CLI",
        format: WiringFormat::Env,
        path_rel: &[".gemini", ".env"],
        managed_block: "buddy-switch",
        process_image: "gemini.exe",
        extra_files: &[AgentFileSpec {
            format: WiringFormat::Json,
            path_rel: &[".gemini", "settings.json"],
            managed_block: ROOT_BLOCK,
        }],
    },
    AgentTargetSpec {
        id: "copilot",
        client_id: "copilot",
        additive: true,
        name: "GitHub Copilot",
        format: WiringFormat::Json,
        path_rel: &[".copilot", "providers.json"],
        managed_block: "providers",
        process_image: "github.exe",
        extra_files: &[],
    },
    AgentTargetSpec {
        id: "pi",
        client_id: "pi",
        additive: true,
        name: "Pi",
        format: WiringFormat::Json,
        path_rel: &[".pi", "agent", "models.json"],
        managed_block: "providers",
        process_image: "pi.exe",
        extra_files: &[],
    },
    AgentTargetSpec {
        id: "grokbuild",
        client_id: "grokbuild",
        additive: true,
        name: "Grok Build",
        format: WiringFormat::Toml,
        path_rel: &[".grok", "config.toml"],
        managed_block: "models.buddy-switch",
        process_image: "grok.exe",
        extra_files: &[],
    },
    AgentTargetSpec {
        id: "mcode",
        client_id: "mcode",
        additive: true,
        name: "MiniMax Code",
        format: WiringFormat::Yaml,
        path_rel: &[".minimax", "config.yaml"],
        managed_block: "custom_provider",
        process_image: "mcode.exe",
        extra_files: &[],
    },
    AgentTargetSpec {
        id: "agy",
        client_id: "agy",
        additive: true,
        name: "Antigravity",
        format: WiringFormat::Json,
        path_rel: &[".gemini", "config", "config.json"],
        managed_block: ROOT_BLOCK,
        process_image: "agy.exe",
        extra_files: &[],
    },
    AgentTargetSpec {
        id: "omp",
        client_id: "omp",
        additive: true,
        name: "Oh My Pi",
        format: WiringFormat::Yaml,
        path_rel: &[".omp", "agent", "models.yml"],
        managed_block: "providers",
        process_image: "omp.exe",
        extra_files: &[],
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

/// 客户端跨子系统能力（A1 能力表）：由**各子系统的注册表现算**，不在本表重复手写。
///
/// 接入能力即本表自身（能进来就说明可接入）；会话 / MCP 是否支持取决于
/// `agent_sessions::providers()` 与 `mcp_center::McpApp::SUPPORTED`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientCaps {
    /// 有本地会话扫描器（会话浏览 / 用量回算）。
    pub sessions: bool,
    /// 在 MCP 支持矩阵内（可下发 MCP 服务器）。
    pub mcp: bool,
}

/// 现算一个目标的跨子系统能力（`client_id` 为统一客户端键）。
pub fn caps_for(spec: &AgentTargetSpec) -> ClientCaps {
    ClientCaps {
        sessions: crate::modules::agent_sessions::provider_ids()
            .iter()
            .any(|id| *id == spec.client_id),
        mcp: crate::modules::mcp_center::McpApp::SUPPORTED
            .iter()
            .any(|app| app.as_str() == spec.client_id),
    }
}

/// fail-closed 不可写目标：真实配置结构在当前框架内无法安全落盘，
/// apply 返回 `agent.wiring.unsupported`，verify 报 `not-wired`，前端禁用写入并展示原因。
/// 不得写错路径 / 错结构的骨架。
///
/// 截至 v16 收尾，14 个目标均已落地（dsh 三件联动见 `dsh.rs`），此函数保留为
/// 后续新增目标的 fail-closed 扩展点；当前恒返回 `None`。
fn fail_closed_reason(id: &str) -> Option<&'static str> {
    let _ = id;
    None
}

/// 目标是否 fail-closed 不可写（前端元数据与后端守卫共用口径）。
pub fn target_is_fail_closed(id: &str) -> bool {
    fail_closed_reason(id).is_some()
}

/// 专用落盘结构分类：框架通用块模型之外、按参考实现真实结构写的目标。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DedicatedKind {
    /// 通用 JSON / 标记块路径。
    None,
    /// zcode：`provider_config.json` 双规则数组。
    Zcode,
    /// grokbuild：`[model."buddy-switch/<model>"]` 引号表名多模型表。
    GrokTables,
    /// mcode：`custom_provider.buddy-switch` 嵌套映射 YAML。
    McodeYaml,
    /// omp：`providers.buddy-switch` + models 对象数组 YAML。
    OmpYaml,
    /// dsh：多 profile 补丁序列 + `.credentials.yaml` refs + `.env` 三件联动（独立子模块）。
    Dsh,
}

fn dedicated_kind(spec: &AgentTargetSpec) -> DedicatedKind {
    match spec.id {
        "zcode" => DedicatedKind::Zcode,
        "grokbuild" => DedicatedKind::GrokTables,
        "mcode" => DedicatedKind::McodeYaml,
        "omp" => DedicatedKind::OmpYaml,
        "dsh" => DedicatedKind::Dsh,
        _ => DedicatedKind::None,
    }
}

/// 目标配置文件的绝对路径（供 Agent 绑定台账 / 前端展示复用，避免调用方重复拼路径）。
/// 仅做路径推导，不检查文件是否存在；未知 id 返回 Err。
pub fn config_path_for(target_id: &str) -> Result<PathBuf, String> {
    let spec = spec_by_id(target_id)?;
    Ok(config_path(spec, None))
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

/// 多模型清单条目（dsh 等需要把整份模型目录写进路由节点的目标使用）。
///
/// 桌面 Tauri 命令与 HTTP handler 均从前端 JSON 反序列化本结构：
/// `#[serde(rename_all = "camelCase")]` 使 `contextWindow` / `maxTokens` /
/// `reasoningEfforts` 与前端载荷逐字对齐；`#[serde(default)]` 让缺省字段回落
/// `None` / 空数组（`id` 缺失时为空串，由调用方 / 渲染侧过滤）。
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WiringModel {
    /// 模型 id（dsh `models[].id`）。
    pub id: String,
    /// 展示名（`models[].name`）；为空时回退 `id`。
    pub name: String,
    /// 上下文窗口（`contextWindow`）；缺省不写该键。
    pub context_window: Option<u64>,
    /// 最大输出（`maxTokens`）；缺省不写该键。
    pub max_tokens: Option<u64>,
    /// 输入模态（`input`：`text` / `image`）；空数组不写该键。
    pub input: Vec<String>,
    /// 推理档位（`reasoningEfforts`）；缺省不写该键。
    pub reasoning_efforts: Option<Value>,
}

/// dsh 旧命名条目显式清理范围（v17）。
///
/// 默认 `apply` 只在「旧条目存在且新条目不存在」（旧-only）时做自动改名迁移；
/// 新旧并存时**不删除**用户旧条目（无法判断是否被手动保留），仅在报告里提示。
/// 并存旧条目的删除必须由调用方显式调用 [`cleanup_legacy`] 并给出本范围。
#[derive(Debug, Clone, Default)]
pub struct LegacyCleanupScope {
    /// 清理旧 `buddy` 路由（各可写 profile 的 `llm-pi-ai.config.providers.buddy`）。
    pub routes: bool,
    /// 清理旧凭据 refs（`BUDDY_SWITCH_API_KEY` / 旧路由引用名 `BUDDY_API_KEY`）。
    pub refs: bool,
    /// 清理旧 `.env` 引用（同名键）。
    pub env: bool,
}

impl LegacyCleanupScope {
    /// 三类旧条目全部清理（显式调用方确认后使用）。
    pub fn all() -> Self {
        Self {
            routes: true,
            refs: true,
            env: true,
        }
    }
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
    /// Codex 托管块的 `wire_api`：`chat`（OpenAI 兼容 chat/completions）或
    /// `responses`（OpenAI Responses API）。由上游供应商的 `apiFormat` 决定；
    /// 其它目标不使用该字段。
    pub wire_api: String,
    /// 多模型清单（dsh 等）；为空时回退到单 `model`。
    pub models: Vec<WiringModel>,
}

// ---------------------------------------------------------------------------
// 路径与状态目录
// ---------------------------------------------------------------------------

/// 解析目标配置文件的绝对路径。`base` 为用户主目录覆写（测试隔离用）；`None` 回落真实 home。
fn config_path(spec: &AgentTargetSpec, base: Option<&Path>) -> PathBuf {
    let home = base.map(PathBuf::from).unwrap_or_else(home_dir);
    home.join(PathBuf::from_iter(spec.path_rel.iter().copied()))
}

fn file_path(spec: &AgentFileSpec, base: Option<&Path>) -> PathBuf {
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

/// 单文件上下文：slot 用于状态记录里区分多文件客户端的各托管块。
#[derive(Clone)]
struct FileCtx {
    slot: String,
    target_id: String,
    spec: AgentFileSpec,
    path: PathBuf,
}

fn target_files(spec: &AgentTargetSpec, base: Option<&Path>) -> Vec<FileCtx> {
    let primary = AgentFileSpec {
        format: spec.format,
        path_rel: spec.path_rel,
        managed_block: spec.managed_block,
    };
    let mut files = Vec::with_capacity(1 + spec.extra_files.len());
    files.push(FileCtx {
        slot: "0".to_string(),
        target_id: spec.id.to_string(),
        spec: primary,
        path: config_path(spec, base),
    });
    for (index, extra) in spec.extra_files.iter().enumerate() {
        files.push(FileCtx {
            slot: (index + 1).to_string(),
            target_id: spec.id.to_string(),
            spec: *extra,
            path: file_path(extra, base),
        });
    }
    files
}

/// 各目标托管块的期望值（canonical JSON，用于指纹与回读校验）。
///
/// 返回 `slot → 托管块值`；多文件客户端每个文件一个 slot。
fn managed_map(spec: &AgentTargetSpec, desired: &WiringDesired) -> Value {
    let mut map = Map::new();
    match spec.id {
        "claude-code" => {
            map.insert(
                "0".to_string(),
                json!({
                    "ANTHROPIC_BASE_URL": desired.root_url,
                    "ANTHROPIC_AUTH_TOKEN": desired.key,
                    "ANTHROPIC_MODEL": desired.model,
                }),
            );
        }
        "codex" => {
            // 对齐 magpie `codex.go:1379-1384`、cc-switch `codex_config.rs:4178-4203`：
            // provider 表内联 `experimental_bearer_token`（非 env_key 引用；Codex 不解析
            // 未定义的环境变量名），`wire_api` 由上游 apiFormat 决定。
            map.insert(
                "0".to_string(),
                json!({
                    "base_url": desired.base_url,
                    "experimental_bearer_token": desired.key,
                    "wire_api": if desired.wire_api.is_empty() { "chat" } else { desired.wire_api.as_str() },
                }),
            );
        }
        "opencode" => {
            // 对齐 OpenCode v1 legacy 结构（magpie `opencode_providers.go:237-241`、
            // `air.go:372`；cc-switch `opencode_config.rs:434` LEGACY_ONLY_KEYS）：
            // `provider.<id>.options.{baseURL, apiKey}` + `models.<model>.{name}`。
            map.insert(
                "0".to_string(),
                json!({
                    "buddy-switch": {
                        "options": {
                            "baseURL": desired.base_url,
                            "apiKey": desired.key,
                        },
                        "models": {
                            desired.model.clone(): { "name": desired.model.clone() },
                        },
                    }
                }),
            );
        }
        // dsh 为专用三件联动结构（多 profile 补丁 + .credentials.yaml refs + .env），
        // apply/verify/restore/plan 均在 dsh.rs 内独立分派，不走此通用 managed_map。
        "kimi" => {
            map.insert(
                "0".to_string(),
                json!({
                    "type": "kimi",
                    "base_url": desired.base_url,
                    "api_key": desired.key,
                }),
            );
        }
        "zcode" => {
            // 对齐 magpie `zcode.go:42-52, 673, 685-691`：providerRules 条目按
            // `providerId` 识别，modelRules 按 `providerId + modelId` 识别。
            let api_type = match desired.wire_api.as_str() {
                "responses" => "openai-responses",
                _ => "openai-chat-completions",
            };
            map.insert(
                "0".to_string(),
                json!({
                    "providerRule": {
                        "providerId": "buddy-switch",
                        "providerName": "buddy-switch",
                        "enabled": true,
                        "config": {
                            "group": "standard-personal",
                            "access": { "type": "api-key", "apiKey": desired.key },
                            "api": { "type": api_type, "baseUrl": desired.base_url },
                            "personalModelIds": [desired.model.clone()],
                            "modelOrder": [desired.model.clone()],
                        },
                    },
                    "modelRule": {
                        "providerId": "buddy-switch",
                        "modelId": desired.model,
                        "config": { "properties": { "inputFormat": { "supportsImage": false } } },
                    },
                }),
            );
        }
        "codebuddy" => {
            // 条目字段对齐 magpie `codebuddy_test.go` fixtures：models.json 的 `models` 数组，
            // 每条 `{id, name, vendor, url, apiKey, supportsToolCall}`；url 为完整 chat/completions 端点。
            let endpoint = format!("{}/chat/completions", desired.base_url);
            map.insert(
                "0".to_string(),
                json!([{
                    "id": desired.model,
                    "name": "buddy-switch",
                    "vendor": "buddy-switch",
                    "apiKey": desired.key,
                    "url": endpoint,
                    "supportsToolCall": true,
                }]),
            );
        }
        "gemini" => {
            // 主文件：~/.gemini/.env（Env 标记块）；附加文件：settings.json 根级写模型名。
            map.insert(
                "0".to_string(),
                json!({
                    "GOOGLE_GEMINI_BASE_URL": desired.base_url,
                    "GEMINI_API_KEY": desired.key,
                }),
            );
            map.insert(
                "1".to_string(),
                json!({
                    "model": { "name": desired.model },
                    "security": { "auth": { "selectedType": "gemini-api-key" } }
                }),
            );
        }
        "copilot" => {
            // 对齐 magpie `copilot_byok.go`：providers 数组条目 `{name, type:"openai", baseUrl, apiKey}`；
            // 模型清单在顶层 `models` 列表，首版未写入（见报告边界）。
            map.insert(
                "0".to_string(),
                json!([
                    {
                        "name": "buddy-switch",
                        "type": "openai",
                        "baseUrl": desired.base_url,
                        "apiKey": desired.key,
                    }
                ]),
            );
        }
        "pi" => {
            // 对齐 magpie `pi_protocol.go:67-68`、`agents.go:1158`：provider 块
            // `{name, baseUrl, api, apiKey, compat, models:[{id,name,reasoning}]}`。
            map.insert(
                "0".to_string(),
                json!({
                    "buddy-switch": {
                        "name": "buddy-switch",
                        "baseUrl": desired.base_url,
                        "api": "openai-completions",
                        "apiKey": desired.key,
                        "compat": { "sendSessionAffinityHeaders": true },
                        "models": [{ "id": desired.model.clone(), "name": desired.model.clone(), "reasoning": true }],
                    }
                }),
            );
        }
        "grokbuild" => {
            // 对齐 magpie `grok.go:63-69,93,242-249`：每张 `[model."buddy-switch/<model>"]` 表
            // 写 `model/name/base_url/api_key/api_backend`；`api_backend` 由 wire_api 决定：
            // Responses API 供应商写 `responses`，其余写 `chat_completions`（cc-switch `grok_config.rs:9`
            // 默认 `responses`）。`context_window` 属模型目录元数据，本框架 desired 不携带，留作开放项。
            let api_backend = if desired.wire_api == "responses" { "responses" } else { "chat_completions" };
            map.insert(
                "0".to_string(),
                json!({
                    "model": desired.model,
                    "name": desired.model,
                    "base_url": desired.base_url,
                    "api_key": desired.key,
                    "api_backend": api_backend,
                }),
            );
        }
        "mcode" => {
            // 对齐 magpie `minimax.go:254-271, 362`：`custom_provider.buddy-switch` 下
            // options 嵌套 apiKey/baseURL/authMode/headers.User-Agent，models 为模型映射。
            map.insert(
                "0".to_string(),
                json!({
                    "buddy-switch": {
                        "name": "buddy-switch",
                        "kind": "custom",
                        "enabled": true,
                        "api": "anthropic-messages",
                        "options": {
                            "apiKey": desired.key,
                            "baseURL": desired.base_url,
                            "authMode": "api-key",
                            "headers": { "User-Agent": "minimax-code" },
                        },
                        "models": { desired.model.clone(): { "name": desired.model.clone() } },
                    }
                }),
            );
        }
        "agy" => {
            map.insert(
                "0".to_string(),
                json!({
                    "gateway": {
                        "enabled": true,
                        "url": desired.base_url,
                        "apiKey": desired.key,
                        "wireProtocol": "openai",
                    },
                    "models": { "defaultModelId": desired.model },
                }),
            );
        }
        "omp" => {
            // 对齐 magpie `omp.go:681-700`：provider 条目 `{baseUrl, api, apiKey, models:[]}`，
            // models 为对象数组（`id/name/api/baseUrl`）。
            map.insert(
                "0".to_string(),
                json!({
                    "buddy-switch": {
                        "baseUrl": desired.base_url,
                        "api": "openai-completions",
                        "apiKey": desired.key,
                        "models": [{
                            "id": desired.model.clone(),
                            "name": desired.model.clone(),
                            "api": "openai-completions",
                            "baseUrl": desired.base_url,
                        }],
                    }
                }),
            );
        }
        _ => {
            map.insert("0".to_string(), Value::Object(Map::new()));
        }
    }
    Value::Object(map)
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
///
/// 数组按**条目感知**比对：只在当前数组里按 `name` / `id` 键找到本工具托管条目，
/// 再对该条目做字段子集比对；用户自有条目不计为漂移。
fn desired_subset_matches(current: &Value, desired: &Value) -> bool {
    match (current.as_object(), desired.as_object()) {
        (Some(cur), Some(des)) => des.iter().all(|(key, value)| match cur.get(key) {
            Some(cur_value) => desired_subset_matches(cur_value, value),
            None => false,
        }),
        (None, None) => match (current.as_array(), desired.as_array()) {
            (Some(cur_arr), Some(des_arr)) => des_arr.iter().all(|des_entry| {
                let key_field = entry_key(des_entry);
                let cur_entry = if let Some((field, value)) = key_field.as_ref() {
                    cur_arr
                        .iter()
                        .find(|item| {
                            item.get(field).and_then(Value::as_str) == Some(value.as_str())
                        })
                        .or_else(|| cur_arr.first())
                } else if des_entry.is_object() {
                    // 无身份键的对象数组：维持旧行为（回退首元素），避免影响既有目标。
                    cur_arr.first()
                } else {
                    // 标量数组（如 dsh 的 input: ["text","image"]）按集合成员判定，
                    // 不能回退首元素——否则第二个及以后的标量会被误判为漂移。
                    cur_arr.iter().find(|item| *item == des_entry)
                };
                match cur_entry {
                    Some(cur) => desired_subset_matches(cur, des_entry),
                    None => false,
                }
            }),
            _ => current == desired,
        },
        _ => current == desired,
    }
}

/// 取条目的识别键（`name` 优先，其次 `id`）；返回 `(字段名, 值)`。
fn entry_key(entry: &Value) -> Option<(String, String)> {
    for field in ["name", "id"] {
        if let Some(value) = entry.get(field).and_then(Value::as_str) {
            return Some((field.to_string(), value.to_string()));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// JSON / JSONC 解析辅助
// ---------------------------------------------------------------------------

/// 从剥离注释后的 JSON / JSONC 文本取值；解析失败返回带码错误（0 写入）。
fn parse_json_text(spec: &AgentFileSpec, text: &str, path: &Path) -> Result<Value, String> {
    let cleaned = strip_jsonc_comments(text);
    serde_json::from_str(&cleaned).map_err(|reason| {
        AppError::new(
            ErrorCode::AgentWiringParseFailed,
            format!(
                "接入目标 {} 的配置文件解析失败（{}）：{reason}；未写入任何内容",
                path.display(),
                spec.managed_block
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
// 标记块（TOML / Env / Yaml）
// ---------------------------------------------------------------------------

const MARK_BEGIN: &str = "# >>> buddy-switch managed: begin";
const MARK_END: &str = "# <<< buddy-switch managed: end";

/// 取出现有文本里的托管标记块文本（无块返回 `None`）。
fn extract_marked_block(text: &str) -> Option<&str> {
    let begin = text.find(MARK_BEGIN)?;
    let end = text.find(MARK_END)?;
    if end < begin {
        return None;
    }
    Some(&text[begin..end + MARK_END.len()])
}

/// 标记块内部行（去掉首尾标记行）。
fn block_inner_lines(span: &str) -> Vec<&str> {
    span.lines()
        .filter(|line| *line != MARK_BEGIN && *line != MARK_END)
        .collect()
}

// ---------------------------------------------------------------------------
// 各格式：块值提取 / 渲染 / 校验
// ---------------------------------------------------------------------------

/// 从当前文件文本里取出托管块的结构化值（指纹 / 漂移比对统一走这一口径）。
fn block_value_from_ctx(ctx: &FileCtx, text: &str) -> Option<Value> {
    let spec = spec_by_id(&ctx.target_id).ok()?;
    match dedicated_kind(spec) {
        DedicatedKind::Zcode => {
            let cleaned = strip_jsonc_comments(text);
            let value: Value = serde_json::from_str(&cleaned).ok()?;
            Some(zcode_extract(&value))
        }
        DedicatedKind::GrokTables => grok_extract(text),
        DedicatedKind::McodeYaml => dedicated_yaml_extract(text, "custom_provider", MANAGED_ID),
        DedicatedKind::OmpYaml => dedicated_yaml_extract(text, "providers", MANAGED_ID),
        DedicatedKind::Dsh => None,
        DedicatedKind::None => match ctx.spec.format {
            WiringFormat::Json | WiringFormat::Jsonc => {
                let cleaned = strip_jsonc_comments(text);
                let value: Value = serde_json::from_str(&cleaned).ok()?;
                Some(json_block_value(&value, ctx.spec.managed_block))
            }
            WiringFormat::Toml => toml_block_value(text, ctx.spec.managed_block),
            WiringFormat::Env => env_block_value(text),
            WiringFormat::Yaml => yaml_block_value(text, ctx.spec.managed_block),
        },
    }
}

/// JSON：取根级或指定顶层键的块值。
fn json_block_value(value: &Value, block: &str) -> Value {
    if block == ROOT_BLOCK {
        value.clone()
    } else {
        value.get(block).cloned().unwrap_or(Value::Null)
    }
}

/// TOML：解析标记块内 `key = "value"` 行，还原成对象。
fn toml_block_value(text: &str, section: &str) -> Option<Value> {
    let span = extract_marked_block(text)?;
    let mut map = Map::new();
    for line in block_inner_lines(span) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some(eq) = line.find('=') else { continue };
        let key = line[..eq].trim().to_string();
        let raw = line[eq + 1..].trim().trim_matches('"').to_string();
        map.insert(key, json!(raw));
    }
    // 节名仅作展示 / 隔离；块内键值即托管内容。
    let _ = section;
    Some(Value::Object(map))
}

/// Env：解析标记块内 `KEY=VALUE` 行。
fn env_block_value(text: &str) -> Option<Value> {
    let span = extract_marked_block(text)?;
    let mut map = Map::new();
    for line in block_inner_lines(span) {
        let line = line.trim();
        let Some(eq) = line.find('=') else { continue };
        let key = line[..eq].trim().to_string();
        let value = line[eq + 1..].trim().to_string();
        map.insert(key, json!(value));
    }
    Some(Value::Object(map))
}

/// Yaml：解析标记块内嵌套 YAML 文本（root → entry → 叶字段；flow 数组 `["a","b"]`）。
fn yaml_block_value(text: &str, block_key: &str) -> Option<Value> {
    let span = extract_marked_block(text)?;
    let mut root: Map<String, Value> = Map::new();
    let mut root_key: Option<String> = None;
    let mut entry_key: Option<String> = None;

    for line in block_inner_lines(span) {
        if line.trim().is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim();
        let Some(colon) = trimmed.find(':') else { continue };
        let key = trimmed[..colon].trim().to_string();
        let raw = trimmed[colon + 1..].trim();
        match indent {
            0 => {
                root.insert(key.clone(), Value::Object(Map::new()));
                root_key = Some(key);
                entry_key = None;
            }
            2 => {
                if let Some(rk) = root_key.as_ref() {
                    if let Some(rv) = root.get_mut(rk).and_then(|v| v.as_object_mut()) {
                        rv.insert(key.clone(), Value::Object(Map::new()));
                        entry_key = Some(key);
                    }
                }
            }
            _ => {
                if let (Some(rk), Some(ek)) = (root_key.as_ref(), entry_key.as_ref()) {
                    let leaf = root
                        .get_mut(rk)
                        .and_then(|v| v.as_object_mut())
                        .and_then(|e| e.get_mut(ek).and_then(|v| v.as_object_mut()));
                    if let Some(entry) = leaf {
                        entry.insert(key, parse_yaml_scalar(raw));
                    }
                }
            }
        }
    }
    let _ = block_key;
    let value = match root.get(block_key) {
        Some(v) => v.clone(),
        None => Value::Object(root),
    };
    Some(value)
}

fn parse_yaml_scalar(raw: &str) -> Value {
    let raw = raw.trim();
    if raw.starts_with('[') && raw.ends_with(']') {
        let inner = raw[1..raw.len() - 1].trim();
        let items: Vec<Value> = inner
            .split(',')
            .map(|item| item.trim().trim_matches('"').trim_matches('\''))
            .filter(|item| !item.is_empty())
            .map(|item| json!(item))
            .collect();
        return Value::Array(items);
    }
    match raw {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => json!(raw.trim_matches('"').trim_matches('\''))
    }
}

// ---------------------------------------------------------------------------
// 专用结构落盘（按 magpie 参考实现的真实格式，非通用骨架）
// ---------------------------------------------------------------------------

const MANAGED_ID: &str = "buddy-switch";

fn ensure_obj<'a>(v: &'a mut Value, key: &str) -> &'a mut Value {
    if !v.get(key).map(Value::is_object).unwrap_or(false) {
        v[key] = json!({});
    }
    v.get_mut(key).unwrap()
}

fn ensure_arr<'a>(v: &'a mut Value, key: &str) -> &'a mut Value {
    if !v.get(key).map(Value::is_array).unwrap_or(false) {
        v[key] = json!([]);
    }
    v.get_mut(key).unwrap()
}

// ---- zcode：provider_config.json 双规则数组 ----

fn zcode_write(doc: &mut Value, desired: &Value) {
    if doc.get("schemaVersion").is_none() {
        doc["schemaVersion"] = json!(1);
    }
    let cfg = ensure_obj(doc, "config");
    let pcr = ensure_obj(cfg, "providerConfigRules");
    let rules = ensure_arr(pcr, "providerRules")
        .as_array_mut()
        .expect("providerRules");
    rules.retain(|r| r.get("providerId").and_then(Value::as_str) != Some(MANAGED_ID));
    rules.push(desired["providerRule"].clone());

    let mcr = ensure_obj(cfg, "modelConfigRules");
    let model_rules = ensure_arr(mcr, "providerModelRules")
        .as_array_mut()
        .expect("providerModelRules");
    let want_model = &desired["modelRule"]["modelId"];
    model_rules.retain(|r| {
        !(r.get("providerId").and_then(Value::as_str) == Some(MANAGED_ID)
            && r.get("modelId") == Some(want_model))
    });
    model_rules.push(desired["modelRule"].clone());
    if mcr.get("manualProviderModelRules").is_none() {
        mcr["manualProviderModelRules"] = json!([]);
    }
}

fn zcode_extract(doc: &Value) -> Value {
    let find_rule = |rules: Option<&Vec<Value>>, model_id: Option<&Value>| -> Option<Value> {
        rules.and_then(|arr| {
            arr.iter()
                .find(|r| {
                    r.get("providerId").and_then(Value::as_str) == Some(MANAGED_ID)
                        && match model_id {
                            Some(m) => r.get("modelId") == Some(m),
                            None => true,
                        }
                })
                .cloned()
        })
    };
    let provider_rules = doc
        .pointer("/config/providerConfigRules/providerRules")
        .and_then(Value::as_array);
    let model_rules = doc
        .pointer("/config/modelConfigRules/providerModelRules")
        .and_then(Value::as_array);
    let provider_rule = find_rule(provider_rules, None).unwrap_or(Value::Null);
    let model_id = provider_rule
        .pointer("/config/personalModelIds/0")
        .cloned();
    let model_rule = find_rule(model_rules, model_id.as_ref()).unwrap_or(Value::Null);
    json!({ "providerRule": provider_rule, "modelRule": model_rule })
}

// ---- Grok：[model."buddy-switch/<model>"] 引号表名 ----

fn grok_table_header(model: &str) -> String {
    format!("[model.\"{MANAGED_ID}/{model}\"]")
}

fn grok_extract(text: &str) -> Option<Value> {
    let span = extract_marked_block(text)?;
    let mut map = Map::new();
    for line in block_inner_lines(span) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some(eq) = line.find('=') else { continue };
        let key = line[..eq].trim().to_string();
        let raw = line[eq + 1..].trim().trim_matches('"').to_string();
        map.insert(key, json!(raw));
    }
    Some(Value::Object(map))
}

/// 清扫既有文件里本工具旧的 Grok 表（表头 + 表内键行），标记损坏重写时不留残块。
fn sweep_grok_tables(existing: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut in_ours = false;
    for line in existing.lines() {
        let trimmed = line.trim();
        if let Some(header) = trimmed.strip_prefix('[') {
            let is_ours = header.starts_with(&format!("model.\"{MANAGED_ID}/"));
            in_ours = is_ours;
            if !is_ours {
                out.push(line);
            }
            continue;
        }
        if !in_ours {
            out.push(line);
        }
    }
    out.join("\n")
}

fn grok_render_block(block: &Value) -> String {
    let model = block.get("model").and_then(Value::as_str).unwrap_or_default();
    let mut body = String::new();
    body.push_str(&format!("{}\n", grok_table_header(model)));
    for key in ["model", "name", "base_url", "api_key", "api_backend"] {
        if let Some(value) = block.get(key).and_then(Value::as_str) {
            body.push_str(&format!("{key} = \"{value}\"\n"));
        }
    }
    body
}

// ---- 专用 YAML 小解析 / 渲染（mcode / omp）----

/// 解析缩进式 YAML 子集（map / 嵌套 map / 对象数组）为嵌套 JSON。
fn parse_yaml_indent(lines: &[&str]) -> Value {
    let mut parsed: Vec<YLine> = Vec::new();
    for line in lines {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim();
        let item = trimmed.starts_with("- ");
        let content = if item { &trimmed[2..] } else { trimmed };
        let Some(colon) = content.find(':') else { continue };
        let key = content[..colon].trim().to_string();
        let raw = content[colon + 1..].trim().to_string();
        parsed.push(YLine { indent, key, raw, item });
    }
    let mut i = 0;
    parse_map(&parsed, &mut i, 0)
}

struct YLine {
    indent: usize,
    key: String,
    raw: String,
    item: bool,
}

fn parse_map(lines: &[YLine], i: &mut usize, indent: usize) -> Value {
    let mut map = Map::new();
    while *i < lines.len() {
        let line = &lines[*i];
        if line.indent < indent || line.item {
            break;
        }
        if line.indent > indent {
            *i += 1;
            continue;
        }
        if line.raw.is_empty() {
            *i += 1;
            let nested = parse_map_or_seq(lines, i, indent + 2);
            map.insert(line.key.clone(), nested);
        } else {
            map.insert(line.key.clone(), parse_yaml_scalar(&line.raw));
            *i += 1;
        }
    }
    Value::Object(map)
}

fn parse_seq(lines: &[YLine], i: &mut usize, indent: usize) -> Value {
    let mut items: Vec<Value> = Vec::new();
    while *i < lines.len() {
        let line = &lines[*i];
        if line.indent < indent || !line.item {
            break;
        }
        let mut item = Map::new();
        item.insert(line.key.clone(), parse_yaml_scalar(&line.raw));
        *i += 1;
        while *i < lines.len() {
            let next = &lines[*i];
            if next.item || next.indent < indent + 2 {
                break;
            }
            if next.indent > indent + 2 {
                *i += 1;
                continue;
            }
            item.insert(next.key.clone(), parse_yaml_scalar(&next.raw));
            *i += 1;
        }
        items.push(Value::Object(item));
    }
    Value::Array(items)
}

fn parse_map_or_seq(lines: &[YLine], i: &mut usize, indent: usize) -> Value {
    if lines[*i].item {
        parse_seq(lines, i, indent)
    } else {
        parse_map(lines, i, indent)
    }
}

/// 提取专用 YAML 标记块内的托管条目（root_key → entry_key），外层包回 entry_key 键。
fn dedicated_yaml_extract(text: &str, root_key: &str, entry_key: &str) -> Option<Value> {
    let span = extract_marked_block(text)?;
    let lines: Vec<&str> = block_inner_lines(span);
    let parsed = parse_yaml_indent(&lines);
    let entry = parsed
        .get(root_key)
        .and_then(|v| v.get(entry_key))
        .cloned()
        .unwrap_or(Value::Object(Map::new()));
    Some(json!({ entry_key: entry }))
}

/// 渲染专用 YAML 托管块：root_key → entry_key → 条目对象。
fn render_dedicated_yaml_block(root_key: &str, entry_key: &str, entry: &Value) -> String {
    let mut out = String::new();
    out.push_str(&format!("{root_key}:\n"));
    out.push_str(&format!("  {entry_key}:\n"));
    emit_yaml_entry(entry, 4, &mut out);
    out
}

fn emit_yaml_entry(entry: &Value, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    if let Some(map) = entry.as_object() {
        for (key, value) in map {
            match value {
                Value::Object(nested) => {
                    out.push_str(&format!("{pad}{key}:\n"));
                    emit_yaml_nested_map(nested, indent + 2, out);
                }
                Value::Array(items) => {
                    out.push_str(&format!("{pad}{key}:\n"));
                    for item in items {
                        emit_yaml_sequence_item(item, indent + 2, out);
                    }
                }
                other => {
                    let raw = yaml_scalar_raw(other);
                    out.push_str(&format!("{pad}{key}: {raw}\n"));
                }
            }
        }
    }
}

fn yaml_scalar_raw(value: &Value) -> String {
    match value {
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => other.as_str().unwrap_or_default().to_string(),
    }
}

fn emit_yaml_nested_map(map: &Map<String, Value>, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    for (key, value) in map {
        match value {
            Value::Object(nested) => {
                out.push_str(&format!("{pad}{key}:\n"));
                emit_yaml_nested_map(nested, indent + 2, out);
            }
            other => {
                let raw = yaml_scalar_raw(other);
                out.push_str(&format!("{pad}{key}: {raw}\n"));
            }
        }
    }
}

fn emit_yaml_sequence_item(item: &Value, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    if let Some(map) = item.as_object() {
        let mut first = true;
        for (key, value) in map {
            let prefix = if first { "- " } else { "  " };
            first = false;
            let raw = yaml_scalar_raw(value);
            out.push_str(&format!("{pad}{prefix}{key}: {raw}\n"));
        }
    }
}

/// 专用目标：把既有文本里的托管块替换为新渲染块；无完好标记块时先清扫旧残块。
fn render_dedicated_marked(
    existing: &str,
    body: &str,
    sweep: Option<&dyn Fn(&str) -> String>,
) -> String {
    let block = {
        let mut b = String::new();
        b.push_str(MARK_BEGIN);
        b.push('\n');
        b.push_str(body);
        b.push_str(MARK_END);
        b.push('\n');
        b
    };
    match extract_marked_block(existing) {
        Some(span) => existing.replace(span, block.trim_end_matches('\n')),
        None => {
            let base = match sweep {
                Some(f) => f(existing),
                None => existing.to_string(),
            };
            let mut base = base;
            if !base.is_empty() && !base.ends_with('\n') {
                base.push('\n');
            }
            base.push_str(&block);
            base
        }
    }
}

/// 渲染 TOML 托管标记块。
fn render_toml_block(section: &str, block: &Value) -> String {
    let mut out = String::new();
    out.push_str(MARK_BEGIN);
    out.push('\n');
    out.push_str(&format!("[{section}]\n"));
    if let Some(map) = block.as_object() {
        for (key, value) in map {
            let raw = value.as_str().unwrap_or_default();
            out.push_str(&format!("{key} = \"{raw}\"\n"));
        }
    }
    out.push_str(MARK_END);
    out.push('\n');
    out
}

/// 渲染 Env 托管标记块（`KEY=VALUE`，值不加引号）。
fn render_env_block(block: &Value) -> String {
    let mut out = String::new();
    out.push_str(MARK_BEGIN);
    out.push('\n');
    if let Some(map) = block.as_object() {
        for (key, value) in map {
            let raw = value.as_str().unwrap_or_default();
            out.push_str(&format!("{key}={raw}\n"));
        }
    }
    out.push_str(MARK_END);
    out.push('\n');
    out
}

/// 渲染 Yaml 托管标记块（managed_block → entry → 叶节点，flow 数组）。
fn render_yaml_block(block_key: &str, block: &Value) -> String {
    let mut out = String::new();
    out.push_str(MARK_BEGIN);
    out.push('\n');
    out.push_str(&format!("{block_key}:\n"));
    if let Some(root) = block.as_object() {
        for (entry_key, entry) in root {
            out.push_str(&format!("  {entry_key}:\n"));
            if let Some(fields) = entry.as_object() {
                for (key, value) in fields {
                    let rendered = match value {
                        Value::Array(items) => {
                            let parts: Vec<String> = items
                                .iter()
                                .filter_map(|item| item.as_str().map(|s| format!("\"{s}\"")))
                                .collect();
                            format!("[{}]", parts.join(", "))
                        }
                        other => other.as_str().unwrap_or_default().to_string(),
                    };
                    out.push_str(&format!("    {key}: {rendered}\n"));
                }
            }
        }
    }
    out.push_str(MARK_END);
    out.push('\n');
    out
}

/// 把托管块合并进现有文本，返回渲染后的整文件文本。
fn render_file(
    ctx: &FileCtx,
    existing_text: &str,
    desired_block: &Value,
) -> Result<String, String> {
    let spec = spec_by_id(&ctx.target_id)?;
    match dedicated_kind(spec) {
        DedicatedKind::Zcode => render_zcode_file(ctx, existing_text, desired_block),
        DedicatedKind::GrokTables => {
            let body = grok_render_block(desired_block);
            Ok(render_dedicated_marked(
                existing_text,
                &body,
                Some(&sweep_grok_tables),
            ))
        }
        DedicatedKind::McodeYaml => {
            let entry = desired_block
                .get(MANAGED_ID)
                .cloned()
                .unwrap_or(Value::Object(Map::new()));
            let body = render_dedicated_yaml_block("custom_provider", MANAGED_ID, &entry);
            Ok(render_dedicated_marked(existing_text, &body, None))
        }
        DedicatedKind::OmpYaml => {
            let entry = desired_block
                .get(MANAGED_ID)
                .cloned()
                .unwrap_or(Value::Object(Map::new()));
            let body = render_dedicated_yaml_block("providers", MANAGED_ID, &entry);
            Ok(render_dedicated_marked(existing_text, &body, None))
        }
        DedicatedKind::Dsh => Err(AppError::new(
            ErrorCode::AgentWiringWriteFailed,
            "dsh 由独立处理器（profiles 补丁序列 / .credentials.yaml / .env）写入，不走通用渲染",
        )
        .with("target", ctx.target_id.clone())
        .to_wire()),
        DedicatedKind::None => match ctx.spec.format {
            WiringFormat::Toml => {
                let block = render_toml_block(ctx.spec.managed_block, desired_block);
                let merged = match extract_marked_block(existing_text) {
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
            WiringFormat::Env => {
                let block = render_env_block(desired_block);
                let merged = match extract_marked_block(existing_text) {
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
            WiringFormat::Yaml => {
                let block = render_yaml_block(ctx.spec.managed_block, desired_block);
                let merged = match extract_marked_block(existing_text) {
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
            WiringFormat::Json | WiringFormat::Jsonc => render_json_file(ctx, existing_text, desired_block),
        },
    }
}

/// zcode：专用 JSON 落盘（双规则数组定位替换，保留其它规则与 manualProviderModelRules）。
fn render_zcode_file(
    ctx: &FileCtx,
    existing_text: &str,
    desired_block: &Value,
) -> Result<String, String> {
    let render_path = &ctx.path;
    let mut value: Value = if existing_text.trim().is_empty() {
        json!({})
    } else {
        parse_json_text(&ctx.spec, existing_text, render_path)?
    };
    zcode_write(&mut value, desired_block);
    let rendered = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into());
    Ok(format!("{rendered}\n"))
}

/// JSON / JSONC 合并：对象深合并；托管块值为数组时按我们的条目名定位替换。
fn render_json_file(
    ctx: &FileCtx,
    existing_text: &str,
    desired_block: &Value,
) -> Result<String, String> {
    let render_rel = ctx.spec.path_rel.join("/");
    let render_path = Path::new(&render_rel);
    let mut value: Value = if existing_text.trim().is_empty() {
        json!({})
    } else {
        parse_json_text(&ctx.spec, existing_text, render_path)?
    };

    // B1：纯 JSON 的顶层对象块走保序补丁（只替换该块的值，保留其余键顺序 / 空白）。
    // JSONC（注释）、根级合并、数组托管块仍走整文件重渲染。
    let mut ordered_block: Option<Value> = None;

    if desired_block.is_array() {
        // 数组托管块（copilot providers）：定位既有数组，替换我们的条目。
        let existing = value
            .get_mut(ctx.spec.managed_block)
            .and_then(|v| v.as_array_mut());
        if let Some(arr) = existing {
            arr.retain(|item| item.get("name").and_then(Value::as_str) != Some("buddy-switch"));
            if let Some(new_entries) = desired_block.as_array() {
                arr.extend(new_entries.iter().cloned());
            }
        } else {
            value[ctx.spec.managed_block] = desired_block.clone();
        }
    } else if ctx.spec.managed_block == ROOT_BLOCK {
        if desired_block.is_object() {
            deep_merge(&mut value, desired_block);
        } else {
            value = desired_block.clone();
        }
    } else {
        let mut block = value
            .get(ctx.spec.managed_block)
            .cloned()
            .unwrap_or(Value::Object(Map::new()));
        deep_merge(&mut block, desired_block);
        value[ctx.spec.managed_block] = block.clone();
        ordered_block = Some(block);
    }

    if let Some(block) = ordered_block {
        if !existing_text.trim().is_empty() {
            match ctx.spec.format {
                WiringFormat::Json => {
                    return crate::modules::live_patch::patch_json_object_block(
                        existing_text,
                        ctx.spec.managed_block,
                        &block,
                    );
                }
                WiringFormat::Jsonc => {
                    return crate::modules::live_patch::patch_jsonc_object_block(
                        existing_text,
                        ctx.spec.managed_block,
                        &block,
                        |patched| {
                            serde_json::from_str::<Value>(&strip_jsonc_comments(patched))
                                .map(|_| ())
                                .map_err(|error| format!("补丁后 JSONC 非法（未写入）: {error}"))
                        },
                    );
                }
                _ => {}
            }
        }
    }

    let rendered = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into());
    Ok(format!("{rendered}\n"))
}

/// 回读校验：解析渲染结果并核对本工具托管的字段 == 期望值（既有字段允许保留）。
fn validate_file(
    ctx: &FileCtx,
    path: &Path,
    text: &str,
    desired_block: &Value,
) -> Result<(), String> {
    let current = block_value_from_ctx(ctx, text).ok_or_else(|| {
        write_failed(path, "回读校验失败：未找到托管标记块")
    })?;
    if !desired_subset_matches(&current, desired_block) {
        return Err(write_failed(
            path,
            "回读校验失败：托管块与期望值不符，已回滚",
        ));
    }
    Ok(())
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
    baseline: Value,
    binding: bool,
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
        "baselineHash": fingerprint_of(&json!([spec.id, binding, fingerprint, baseline])),
        "baseline": baseline,
        "binding": binding,
    });
    atomic_write(&state_record_path(spec, base), &record.to_string())
        .map_err(|e| write_failed(&state_record_path(spec, base), &e.to_string()))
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

// plan 和 verify 直接返回给前端。先用原值判断变化，再仅展示明确可见的标量；
// 复杂块可能带自定义请求头、用户原有字段或密钥，不能序列化整个对象供展示。
fn diff_value(key: &str, value: Option<&Value>) -> Value {
    match value {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(text))
            if matches!(key, "model" | "ANTHROPIC_MODEL" | "wire_api" | "api_backend" | "type") =>
        {
            json!(text)
        }
        Some(_) => json!("••••"),
    }
}

fn diff_entries(current: &Value, desired: &Value) -> Vec<Value> {
    if let Some(items) = desired.as_array() {
        // providers / models 仅比较对应托管项，不把用户自有数组条目传给界面。
        return items.iter().filter_map(|item| {
            let (field, id) = entry_key(item)?;
            let actual = current.as_array().and_then(|rows| {
                rows.iter().find(|row| row.get(&field).and_then(Value::as_str) == Some(id.as_str()))
            });
            Some(diff_entries(actual.unwrap_or(&Value::Null), item))
        }).flatten().collect();
    }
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
            (Some(cur), Some(des)) if !desired_subset_matches(cur, des) => EntryState::Changed,
            (Some(_), Some(_)) => EntryState::Same,
            (Some(_), None) => EntryState::Removed,
            (None, None) => continue,
        };
        entries.push(json!({
            "key": key,
            "current": diff_value(&key, current_value),
            "desired": diff_value(&key, desired_value),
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
    let files = target_files(spec, base);
    let desired_map = managed_map(spec, desired);

    if fail_closed_reason(spec.id).is_some() {
        return Ok(json!({
            "target": spec.id,
            "name": spec.name,
            "format": spec.format.as_str(),
            "managedBlock": spec.managed_block,
            "path": files[0].path.to_string_lossy(),
            "exists": false,
            "parseOk": true,
            "entries": [],
            "changed": false,
            "unsupported": true,
            "fingerprint": Value::Null,
        }));
    }

    // dsh 三件联动（多 profile + refs + .env）有独立的只读预检实现。
    if dedicated_kind(spec) == DedicatedKind::Dsh {
        return dsh::plan_dsh(spec, desired, base);
    }

    let mut all_entries = Vec::new();
    let mut any_changed = false;
    let mut any_exists = false;
    let mut parse_ok = true;

    for ctx in &files {
        let existing = read_existing(&ctx.path).map_err(|e| write_failed(&ctx.path, &e.to_string()))?;
        let desired_block = desired_map.get(&ctx.slot).cloned().unwrap_or(Value::Null);
        let (current_block, file_parse_ok, exists) = if existing.existed {
            match block_value_from_ctx(ctx, &existing.text) {
                Some(block) => (block, true, true),
                None => {
                    let is_json = matches!(
                        ctx.spec.format,
                        WiringFormat::Json | WiringFormat::Jsonc
                    );
                    (Value::Null, !is_json, true)
                }
            }
        } else {
            (Value::Null, true, false)
        };
        if !file_parse_ok {
            parse_ok = false;
        }
        if exists {
            any_exists = true;
        }
        let mut entries = diff_entries(&current_block, &desired_block);
        if entries.iter().any(|e| {
            e.get("state")
                .and_then(Value::as_str)
                .map(|s| s != "same")
                .unwrap_or(false)
        }) {
            any_changed = true;
        }
        for entry in entries.iter_mut() {
            entry["slot"] = json!(ctx.slot);
            entry["path"] = json!(ctx.path.to_string_lossy());
        }
        all_entries.append(&mut entries);
    }

    let fingerprint = fingerprint_of(&desired_map);
    Ok(json!({
        "target": spec.id,
        "name": spec.name,
        "format": spec.format.as_str(),
        "managedBlock": spec.managed_block,
        "path": files[0].path.to_string_lossy(),
        "exists": any_exists,
        "parseOk": parse_ok,
        "entries": all_entries,
        "changed": any_changed,
        "fingerprint": fingerprint,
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
    let _guard = WRITE_LOCK.lock().map_err(|_| "接入写锁不可用")?;
    apply_locked(target_id, desired, base, false)
}

pub(super) fn apply_locked(
    target_id: &str,
    desired: &WiringDesired,
    base: Option<&Path>,
    binding: bool,
) -> Result<Value, String> {
    let spec = spec_by_id(target_id)?;
    if let Some(reason) = fail_closed_reason(spec.id) {
        return Err(AppError::new(
            ErrorCode::AgentWiringUnsupported,
            format!("目标 {} 暂不可写：{reason}", spec.name),
        )
        .with("target", spec.id)
        .with("reason", reason)
        .to_wire());
    }
    let files = target_files(spec, base);
    guard_client_not_running(spec)?;

    // 上次崩溃可能留下未完成事务：先前滚 / 回滚，再进入预检。
    for outcome in crate::modules::txn_write::recover(&state_dir(spec, base).join("txn")) {
        runtime_log::warn(
            "agent-wiring",
            format!("apply 前恢复未完成事务 target={} {:?}", spec.id, outcome),
        );
    }

    if dedicated_kind(spec) == DedicatedKind::Dsh {
        return dsh::apply_dsh(spec, desired, base, binding);
    }

    let desired_map = managed_map(spec, desired);

    // 预检：JSON / JSONC 现有文件解析失败 ⇒ 0 写入。
    for ctx in &files {
        let existing = read_existing(&ctx.path).map_err(|e| write_failed(&ctx.path, &e.to_string()))?;
        if existing.existed
            && matches!(
                ctx.spec.format,
                WiringFormat::Json | WiringFormat::Jsonc
            )
        {
            parse_json_text(&ctx.spec, &existing.text, &ctx.path)?;
        }
    }

    let mut rendered_per_file: Vec<(FileCtx, String, ExistingFile)> = Vec::new();
    for ctx in &files {
        let existing = read_existing(&ctx.path).map_err(|e| write_failed(&ctx.path, &e.to_string()))?;
        ensure_parent(&ctx.path)?;
        let desired_block = desired_map.get(&ctx.slot).cloned().unwrap_or(Value::Null);
        let rendered = render_file(ctx, &existing.text, &desired_block)?;

        validate_file(ctx, &ctx.path, &rendered, &desired_block)?;
        assert_no_credential_key(&rendered)?;
        rendered_per_file.push((ctx.clone(), rendered, existing));
    }

    let (baseline, backup_ids) = baseline::prepare(
        spec, base, binding,
        rendered_per_file.iter().map(|(ctx, body, old)| (ctx.path.as_path(), old, body.as_str())),
    )?;

    // 写入：多文件走跨文件事务（暂存 → 意图 → hash 复核 rename；失败自动回滚已提交文件）。
    let txn_files: Vec<crate::modules::txn_write::TxnFile> = rendered_per_file
        .iter()
        .map(|(ctx, rendered, _)| crate::modules::txn_write::TxnFile {
            path: ctx.path.clone(),
            content: rendered.clone().into_bytes(),
        })
        .collect();
    if let Err(reason) =
        crate::modules::txn_write::commit(&txn_files, &state_dir(spec, base).join("txn"))
    {
        return Err(write_failed(&files[0].path, &reason));
    }

    // 回读校验；不过则按原字节回滚全部文件。
    for (ctx, rendered, _) in &rendered_per_file {
        let desired_block = desired_map.get(&ctx.slot).cloned().unwrap_or(Value::Null);
        match std::fs::read_to_string(&ctx.path) {
            Ok(read_back) => {
                if &read_back != rendered {
                    rollback_all(&rendered_per_file);
                    return Err(write_failed(&ctx.path, "回读配置与写入内容不一致"));
                }
                if let Err(reason) = validate_file(ctx, &ctx.path, &read_back, &desired_block) {
                    rollback_all(&rendered_per_file);
                    return Err(reason);
                }
            }
            Err(error) => {
                rollback_all(&rendered_per_file);
                return Err(write_failed(&ctx.path, &error.to_string()));
            }
        }
    }

    let fingerprint = fingerprint_of(&desired_map);
    if let Err(reason) = save_state(spec, base, &fingerprint, &desired_map, baseline, binding) {
        // 状态记录写失败 ⇒ 回滚已写入的文件。
        rollback_all(&rendered_per_file);
        return Err(reason);
    }

    runtime_log::info("agent-wiring", format!("apply 接入成功 target={}", spec.id));

    Ok(json!({
        "target": spec.id,
        "name": spec.name,
        "path": files[0].path.to_string_lossy(),
        "changed": true,
        "backupId": backup_ids.first().cloned(),
        "fingerprint": fingerprint,
        "managedBlock": spec.managed_block,
    }))
}

/// 把原字节写回（或原文件不存在则删除新文件）。
fn rollback(path: &Path, existing: &ExistingFile) {
    if existing.existed {
        let _ = atomic_write(path, &existing.text);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

/// 回滚全部已渲染目标（逆序；用于回读校验 / 状态写失败）。
fn rollback_all(rendered: &[(FileCtx, String, ExistingFile)]) {
    for (ctx, body, existing) in rendered.iter().rev() {
        if std::fs::read_to_string(&ctx.path).ok().as_ref() == Some(body) {
            rollback(&ctx.path, existing);
        }
    }
}

fn write_backup(
    spec: &AgentTargetSpec,
    base: Option<&Path>,
    path: &Path,
    original: &str,
) -> Result<String, String> {
    let dir = backups_dir(spec, base).join(uuid::Uuid::new_v4().simple().to_string());
    std::fs::create_dir_all(&dir).map_err(|e| write_failed(&dir, &e.to_string()))?;
    let file_name = path
        .file_name()
        .map(|v| v.to_string_lossy().to_string())
        .unwrap_or_else(|| "config".to_string());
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
///
/// 输出在 `verify_spec` 的比对结果之上统一补全能力表字段（`clientId` / `additive` / `caps`），
/// 因此 fail-closed 与 dsh 专用分支同样带全量能力信息。
pub fn verify(target_id: &str, base: Option<&Path>) -> Result<Value, String> {
    let spec = spec_by_id(target_id)?;
    let mut value = verify_spec(spec, base)?;
    if let Some(state) = load_state(spec, base) {
        let valid = baseline::valid(spec, &state);
        value["binding"] = json!(state["binding"] == true && valid);
        if value["status"] == "wired" && !valid {
            value["status"] = json!("drifted");
            value["driftEntries"] = json!([{
                "key": "缺少可靠的首次接入记录，请核对历史备份",
                "state": "changed", "current": null, "desired": null
            }]);
        }
    }
    if let Some(object) = value.as_object_mut() {
        object.insert("clientId".to_string(), json!(spec.client_id));
        object.insert("additive".to_string(), json!(spec.additive));
        object.insert(
            "caps".to_string(),
            serde_json::to_value(caps_for(spec)).unwrap_or(Value::Null),
        );
    }
    Ok(value)
}

fn verify_spec(spec: &'static AgentTargetSpec, base: Option<&Path>) -> Result<Value, String> {
    // fail-closed 目标：永远 not-wired，不做漂移比对；前端据此禁用写入并展示原因。
    if let Some(reason) = fail_closed_reason(spec.id) {
        return Ok(json!({
            "target": spec.id,
            "name": spec.name,
            "format": spec.format.as_str(),
            "path": target_files(spec, base)[0].path.to_string_lossy(),
            "status": VerifyStatus::NotWired.as_str(),
            "unsupported": true,
            "unsupportedReason": reason,
            "fingerprint": Value::Null,
            "appliedAt": Value::Null,
            "driftEntries": [],
        }));
    }

    if dedicated_kind(spec) == DedicatedKind::Dsh {
        return dsh::verify_dsh(spec, base);
    }

    let files = target_files(spec, base);
    let state = load_state(spec, base);

    let mut current_map: Map<String, Value> = Map::new();
    let mut parse_failed = false;
    let mut any_file_exists = false;

    for ctx in &files {
        let existing = read_existing(&ctx.path).map_err(|e| write_failed(&ctx.path, &e.to_string()))?;
        if !existing.existed {
            continue;
        }
        any_file_exists = true;
        let is_json = matches!(
            ctx.spec.format,
            WiringFormat::Json | WiringFormat::Jsonc
        );
        match block_value_from_ctx(ctx, &existing.text) {
            Some(block) => {
                current_map.insert(ctx.slot.clone(), block);
            }
            None => {
                // 标记块缺失不算解析失败（尚未接入）；JSON 解析失败才计入 parse-failed。
                if is_json {
                    parse_failed = true;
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

    // 漂移口径：只比对本工具托管的字段是否仍在位且等值；托管块内用户自有
    // 其它键值不属于本工具，保留且不计为漂移（子集匹配，与写入回读校验同口径）。
    let managed: Option<&Map<String, Value>> = state
        .as_ref()
        .and_then(|s| s.get("managed"))
        .and_then(|m| m.as_object());

    let current_value = Value::Object(current_map.clone());
    let status = if !any_file_exists {
        VerifyStatus::NotWired
    } else if parse_failed {
        VerifyStatus::ParseFailed
    } else {
        match managed {
            None => VerifyStatus::NotWired,
            Some(managed) => {
                let drifted = managed.iter().any(|(slot, desired_block)| {
                    let current_block = current_map.get(slot).cloned().unwrap_or(Value::Null);
                    !desired_subset_matches(&current_block, desired_block)
                });
                if drifted {
                    VerifyStatus::Drifted
                } else {
                    VerifyStatus::Wired
                }
            }
        }
    };

    let drift_entries = match status {
        VerifyStatus::Drifted => {
            let managed = state
                .as_ref()
                .and_then(|s| s.get("managed"))
                .cloned()
                .unwrap_or(Value::Null);
            let mut entries = Vec::new();
            if let (Some(cur_obj), Some(des_obj)) = (current_value.as_object(), managed.as_object()) {
                for (slot, desired_block) in des_obj {
                    let current_block = cur_obj.get(slot).cloned().unwrap_or(Value::Null);
                    let mut slot_entries = diff_entries(&current_block, desired_block);
                    for entry in slot_entries.iter_mut() {
                        entry["slot"] = json!(slot);
                    }
                    entries.append(&mut slot_entries);
                }
            }
            entries
        }
        _ => Vec::new(),
    };

    Ok(json!({
        "target": spec.id,
        "name": spec.name,
        "format": spec.format.as_str(),
        "path": files[0].path.to_string_lossy(),
        "status": status.as_str(),
        "unsupported": false,
        "unsupportedReason": Value::Null,
        "fingerprint": stored_fingerprint,
        "appliedAt": applied_at,
        "driftEntries": drift_entries,
    }))
}

/// 显式清理 dsh 旧命名条目（v17）：旧 `buddy` 路由 / `BUDDY_SWITCH_API_KEY` refs /
/// 旧 `.env` 引用。**仅 dsh 支持**；默认 apply 不删并存旧条目，必须由调用方显式请求。
///
/// 清理走与 restore 同口径的写前备份、回读校验、失败回滚；不触碰新 `buddy-switch`
/// 托管路由 / `BUDDY_SWITCH_DSH_KEY`，也不删除 `.credentials.yaml` 的 `records:`。
pub fn cleanup_legacy(
    target_id: &str,
    base: Option<&Path>,
    scope: LegacyCleanupScope,
) -> Result<Value, String> {
    let _guard = WRITE_LOCK.lock().map_err(|_| "接入写锁不可用")?;
    let spec = spec_by_id(target_id)?;
    if dedicated_kind(spec) != DedicatedKind::Dsh {
        return Err(AppError::new(
            ErrorCode::AgentWiringUnsupported,
            format!("目标 {} 不支持旧条目清理（仅 dsh 有历史命名迁移）", spec.name),
        )
        .with("target", spec.id)
        .to_wire());
    }
    dsh::cleanup_legacy_dsh(spec, base, scope)
}

/// 一键还原：核对首次备份及最后写入版本，回读通过后清理状态。
pub fn restore(target_id: &str, base: Option<&Path>) -> Result<Value, String> {
    let _guard = WRITE_LOCK.lock().map_err(|_| "接入写锁不可用")?;
    restore_locked(target_id, base, false)
}

pub(super) fn restore_locked(target_id: &str, base: Option<&Path>, binding: bool) -> Result<Value, String> {
    let spec = spec_by_id(target_id)?;
    if let Some(reason) = fail_closed_reason(spec.id) {
        return Err(AppError::new(
            ErrorCode::AgentWiringUnsupported,
            format!("目标 {} 暂不可写，无需还原：{reason}", spec.name),
        )
        .with("target", spec.id)
        .with("reason", reason)
        .to_wire());
    }

    if dedicated_kind(spec) == DedicatedKind::Dsh {
        return dsh::restore_dsh(spec, base, binding);
    }

    let files = target_files(spec, base);

    // 预检解析（JSON / JSONC）。
    for ctx in &files {
        let existing = read_existing(&ctx.path).map_err(|e| write_failed(&ctx.path, &e.to_string()))?;
        if existing.existed
            && matches!(
                ctx.spec.format,
                WiringFormat::Json | WiringFormat::Jsonc
            )
        {
            parse_json_text(&ctx.spec, &existing.text, &ctx.path)?;
        }
    }

    // 任何托管字段出现漂移都停止整组还原，避免部分解绑。
    let current = verify(target_id, base)?;
    let status = current
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("not-wired");
    match status {
        "wired" => {}
        "drifted" => return Err("配置已被手动修改或删除，请核对差异后再还原。".into()),
        "parse-failed" => {
            return Err(AppError::new(
                ErrorCode::AgentWiringParseFailed,
                format!("配置文件解析失败，无法还原：{}", files[0].path.display()),
            )
            .with("path", files[0].path.to_string_lossy())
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

    baseline::restore(spec, base, binding, files.into_iter().map(|ctx| ctx.path).collect())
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
#[allow(clippy::if_same_then_else)]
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
    // 上次崩溃可能留下未完成事务：先按意图前滚 / 回滚，再出状态。
    let recovered = recover_pending(base);
    let mut targets = Vec::with_capacity(TARGETS.len());
    for spec in TARGETS {
        let report = verify(spec.id, base)?;
        targets.push(report);
    }
    Ok(json!({ "targets": targets, "recovered": recovered }))
}

/// 全部目标的未完成事务恢复（启动时 / 状态读取前调用）。返回恢复摘要。
pub fn recover_pending(base: Option<&Path>) -> Vec<Value> {
    let Ok(_guard) = WRITE_LOCK.lock() else { return Vec::new() };
    let mut out = Vec::new();
    for spec in TARGETS {
        for outcome in crate::modules::txn_write::recover(&state_dir(spec, base).join("txn")) {
            runtime_log::warn(
                "agent-wiring",
                format!("恢复未完成事务 target={} {:?}", spec.id, outcome),
            );
            out.push(json!({ "target": spec.id, "recovery": outcome.as_json() }));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 单测
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// 黄金文件的一行：目标规格 + 现算能力（能力来自其它注册表，不写死在 TARGETS）。
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct ClientSpecGolden<'a> {
        #[serde(flatten)]
        target: &'a AgentTargetSpec,
        caps: ClientCaps,
    }

    fn golden_specs() -> Vec<ClientSpecGolden<'static>> {
        TARGETS
            .iter()
            .map(|spec| ClientSpecGolden {
                target: spec,
                caps: caps_for(spec),
            })
            .collect()
    }

    /// P4 A1：ClientSpec 黄金对拍。
    ///
    /// 首次生成 / 有意变更后重生成：
    /// `UPDATE_GOLDEN=1 cargo test -p buddy-switch-core client_spec_golden_is_stable`
    #[test]
    fn client_spec_golden_is_stable() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/agent_targets.json");
        let actual = serde_json::to_string_pretty(&golden_specs()).expect("序列化 TARGETS");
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
                 `UPDATE_GOLDEN=1 cargo test -p buddy-switch-core client_spec_golden_is_stable`"
            )
        });
        assert_eq!(
            actual.trim(),
            expected.trim(),
            "ClientSpec 表变了：确认是有意变更后 UPDATE_GOLDEN=1 重生成"
        );
    }

    /// 能力字段必须来自会话 / MCP 注册表现算，且 `client_id` 在两张表里都找得到。
    #[test]
    fn caps_come_from_other_registries() {
        let mut seen = std::collections::HashSet::new();
        for spec in TARGETS {
            assert!(seen.insert(spec.client_id), "client_id 重复：{}", spec.client_id);
            let caps = caps_for(spec);
            assert!(
                caps.sessions,
                "{} 缺会话扫描器（client_id={}）",
                spec.id, spec.client_id
            );
            assert!(
                caps.mcp,
                "{} 不在 MCP 支持矩阵（client_id={}）",
                spec.id, spec.client_id
            );
        }

        // 未知 client_id 不得凭空得到能力。
        let unknown = AgentTargetSpec {
            id: "x",
            client_id: "no-such-client",
            additive: false,
            name: "X",
            format: WiringFormat::Json,
            path_rel: &[],
            managed_block: "x",
            process_image: "",
            extra_files: &[],
        };
        assert_eq!(
            caps_for(&unknown),
            ClientCaps {
                sessions: false,
                mcp: false
            }
        );
    }

    /// `verify` 输出必须带全量能力字段（各分支统一由包装层补齐）。
    #[test]
    fn verify_reports_client_spec_fields() {
        let home = temp_home();
        let report = verify("claude-code", Some(&home)).expect("verify");
        assert_eq!(report["clientId"], json!("claude"));
        assert_eq!(report["additive"], json!(true));
        assert_eq!(report["caps"]["sessions"], json!(true));
        assert_eq!(report["caps"]["mcp"], json!(true));
        cleanup(&home);
    }

    fn desired() -> WiringDesired {
        WiringDesired {
            base_url: "http://127.0.0.1:57892/v1".to_string(),
            root_url: "http://127.0.0.1:57892".to_string(),
            key: "sk-uni-test-key".to_string(),
            model: "wb-test-model".to_string(),
            wire_api: "chat".to_string(),
            models: Vec::new(),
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

    #[test]
    fn claude_rebind_restores_first_values_and_keeps_unmanaged_edits() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("claude-code").unwrap();
        let path = config_path(spec, base);
        ensure_parent(&path).unwrap();
        let original = json!({"env": {"ANTHROPIC_MODEL":"A", "ANTHROPIC_AUTH_TOKEN":"fixture-original", "OTHER":"first"}});
        std::fs::write(&path, original.to_string()).unwrap();
        let mut d = desired();
        d.model = "B".into();
        apply(spec.id, &d, base).unwrap();
        let mut live: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        live["env"]["OTHER"] = json!("edited");
        std::fs::write(&path, live.to_string()).unwrap();
        d.model = "C".into();
        apply(spec.id, &d, base).unwrap();
        let state = load_state(spec, base).unwrap();
        assert!(!state.to_string().contains("fixture-original"));
        assert_eq!(state["managed"]["0"]["ANTHROPIC_MODEL"], "C");
        restore(spec.id, base).unwrap();
        let mut expected = original;
        expected["env"]["OTHER"] = json!("edited");
        let after: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(after, expected);
        assert!(load_state(spec, base).is_none());
        cleanup(&home);
        set_client_running_override(None);
    }

    #[test]
    fn claude_blocks_manual_change_deletion_legacy_and_cross_entry() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("claude-code").unwrap();
        let path = config_path(spec, base);
        apply_locked(spec.id, &desired(), base, true).unwrap();
        let wired = std::fs::read_to_string(&path).unwrap();
        assert!(apply(spec.id, &desired(), base).is_err());
        assert!(restore(spec.id, base).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), wired);
        let mut live: Value = serde_json::from_str(&wired).unwrap();
        live["env"]["ANTHROPIC_MODEL"] = json!("D");
        let changed = live.to_string();
        live["env"].as_object_mut().unwrap().remove("ANTHROPIC_MODEL");
        for text in [changed, live.to_string(), "{".into()] {
            std::fs::write(&path, &text).unwrap();
            assert!(apply_locked(spec.id, &desired(), base, true).is_err());
            assert!(restore_locked(spec.id, base, true).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
            assert!(load_state(spec, base).is_some());
        }
        std::fs::remove_file(&path).unwrap();
        assert!(apply_locked(spec.id, &desired(), base, true).is_err());
        assert!(restore_locked(spec.id, base, true).is_err());
        assert!(!path.exists());
        std::fs::write(&path, &wired).unwrap();
        let mut state = load_state(spec, base).unwrap();
        state.as_object_mut().unwrap().remove("baseline");
        std::fs::write(state_record_path(spec, base), state.to_string()).unwrap();
        assert!(restore_locked(spec.id, base, true).is_err());
        assert!(apply_locked(spec.id, &desired(), base, true).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), wired);
        cleanup(&home);
        set_client_running_override(None);
    }

    #[test]
    fn gemini_second_backup_failure_leaves_first_file_and_state_intact() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("gemini").unwrap();
        let files = target_files(spec, base);
        ensure_parent(&files[1].path).unwrap();
        std::fs::write(&files[1].path, "{}").unwrap();
        apply(spec.id, &desired(), base).unwrap();
        let first = read_ctx_text(&files[0]);
        let state = load_state(spec, base).unwrap();
        let backup = backups_dir(spec, base).join(state["baseline"][1]["backup"].as_str().unwrap())
            .join(files[1].path.file_name().unwrap());
        std::fs::write(backup, "corrupt").unwrap();
        assert!(restore(spec.id, base).is_err());
        assert_eq!(first, read_ctx_text(&files[0]));
        assert_eq!(load_state(spec, base), Some(state));
        cleanup(&home);
        set_client_running_override(None);
    }

    /// 全部目标各一条「写入 → 回读 → 还原」往返。
    #[test]
    fn round_trip_all_targets() {
        set_client_running_override(Some(false));
        for spec in TARGETS {
            if target_is_fail_closed(spec.id) {
                continue;
            }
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

            // 凭据红线自检（dsh 主文件是 home 级补丁，apply 实际写 profiles/ 下多文件，
            // 主文件可能不存在，缺失即跳过；dsh 产物红线由其 apply 内 authored 片段扫描兜底）。
            for ctx in target_files(spec, base) {
                if let Ok(text) = std::fs::read_to_string(&ctx.path) {
                    assert!(
                        contains_credential_key(&text).is_none(),
                        "{} 写入文本命中凭据键",
                        spec.id
                    );
                }
            }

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
        for response in [&report, &plan(spec.id, &desired(), base).unwrap()] {
            assert!(!response.to_string().contains("someone-else-key"));
            assert!(!response.to_string().contains("sk-uni-test-key"));
        }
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

    #[test]
    fn diffs_report_array_and_nested_changes_without_exposing_config() {
        let current = json!([{"name":"foreign","apiKey":"private-other"},
            {"name":"buddy-switch","apiKey":"private-old","model":"A"}]);
        let desired = json!([{"name":"buddy-switch","apiKey":"private-new","model":"B"}]);
        let entries = diff_entries(&current, &desired);
        assert!(entries.iter().any(|e| e["key"] == "model" && e["current"] == "A" && e["desired"] == "B"));
        assert!(entries.iter().any(|e| e["key"] == "apiKey" && e["state"] == "changed"));
        assert!(!json!(entries).to_string().contains("private-"));
        let nested = diff_entries(&json!({"options":current}), &json!({"options":desired}));
        assert_eq!(nested[0]["state"], "changed");
        assert!(!json!(nested).to_string().contains("private-"));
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
            ("kimi", "kimi.exe"),
            ("zcode", "zcode.exe"),
            ("codebuddy", "codebuddy.exe"),
            ("gemini", "gemini.exe"),
            ("copilot", "github.exe"),
            ("pi", "pi.exe"),
            ("grokbuild", "grok.exe"),
            ("mcode", "mcode.exe"),
            ("agy", "agy.exe"),
            ("omp", "omp.exe"),
        ];
        for (id, image) in expected {
            let spec = spec_by_id(id).unwrap();
            assert_eq!(spec.process_image, image, "{} 进程映像名", id);
            assert!(!spec.process_image.is_empty());
        }
    }

    /// 新目标往返：抽查 TOML / Env / Yaml / 数组 / 根级合并各一类。
    #[test]
    fn new_target_specific_layouts_round_trip() {
        set_client_running_override(Some(false));
        for id in [
            "kimi",
            "grokbuild",
            "gemini",
            "mcode",
            "omp",
            "copilot",
            "agy",
            "zcode",
            "codebuddy",
            "pi",
        ] {
            let home = temp_home();
            let base = Some(home.as_path());
            apply(id, &desired(), base).unwrap();
            let report = verify(id, base).unwrap();
            assert_eq!(report["status"], json!("wired"), "{id} 应为 wired");
            restore(id, base).unwrap();
            cleanup(&home);
        }
        set_client_running_override(None);
    }

    // -----------------------------------------------------------------------
    // R5 · 标记块落盘格式测试：TOML / Env / Yaml 三种托管块
    // （首次写入、用户内容保留、幂等、回读、漂移、备份、还原）
    // -----------------------------------------------------------------------

    /// 标记块覆盖的三种格式代表目标：TOML=codex、Env=gemini、Yaml=mcode。
    const MARKED_FORMAT_IDS: [&str; 3] = ["codex", "gemini", "mcode"];

    fn read_ctx_text(ctx: &FileCtx) -> String {
        std::fs::read_to_string(&ctx.path).unwrap()
    }

    fn count_span(text: &str) -> usize {
        text.matches(MARK_BEGIN).count()
    }

    fn primary_ctx(spec: &AgentTargetSpec, base: Option<&Path>) -> FileCtx {
        target_files(spec, base).remove(0)
    }

    /// 标记块首次写入：BEGIN / END 各出现一次；二次 apply 幂等，不重复堆叠。
    #[test]
    fn marked_block_first_write_and_idempotent() {
        set_client_running_override(Some(false));
        for id in MARKED_FORMAT_IDS {
            let home = temp_home();
            let base = Some(home.as_path());
            let spec = spec_by_id(id).unwrap();
            apply(id, &desired(), base).unwrap();

            let ctx = primary_ctx(spec, base);
            let text = read_ctx_text(&ctx);
            assert_eq!(count_span(&text), 1, "{id} 首次写入应只有一个 BEGIN 标记");
            assert!(text.contains(MARK_END), "{id} 应有 END 标记");

            // 二次写入：标记块不重复。
            apply(id, &desired(), base).unwrap();
            let text2 = read_ctx_text(&ctx);
            assert_eq!(count_span(&text2), 1, "{id} 二次写入后标记块不得重复");
            assert_eq!(text2.matches(MARK_END).count(), 1, "{id} 二次写入后 END 不得重复");

            let report = verify(id, base).unwrap();
            assert_eq!(report["status"], json!("wired"), "{id} 幂等写入后应为 wired");
            cleanup(&home);
        }
        set_client_running_override(None);
    }

    /// 标记块外既有用户内容原样保留；幂等重写后仍在。
    #[test]
    fn marked_block_preserves_user_content() {
        set_client_running_override(Some(false));
        let pre_existing: &[(&str, &str)] = &[
            ("codex", "# 既有 TOML 注释\nmodel = \"existing-model\"\n"),
            ("gemini", "# 用户自有环境变量\nUSER_KEEP=keep-me\n"),
            ("mcode", "note: keep-me\n"),
        ];
        for (id, user_text) in pre_existing {
            let home = temp_home();
            let base = Some(home.as_path());
            let spec = spec_by_id(id).unwrap();
            let ctx = primary_ctx(spec, base);
            std::fs::create_dir_all(ctx.path.parent().unwrap()).unwrap();
            std::fs::write(&ctx.path, user_text).unwrap();

            apply(id, &desired(), base).unwrap();
            let after = read_ctx_text(&ctx);
            assert!(after.contains("USER_KEEP=keep-me") || after.contains("existing-model") || after.contains("note: keep-me"),
                "{id} 块外用户内容必须保留");
            assert!(after.contains(MARK_BEGIN), "{id} 应写入托管标记块");

            // 幂等重写后用户内容仍在，标记块仍只有一个。
            apply(id, &desired(), base).unwrap();
            let after2 = read_ctx_text(&ctx);
            assert!(after2.contains("USER_KEEP=keep-me") || after2.contains("existing-model") || after2.contains("note: keep-me"),
                "{id} 幂等重写后用户内容必须仍在");
            assert_eq!(count_span(&after2), 1, "{id} 幂等重写后标记块不得重复");
            cleanup(&home);
        }
        set_client_running_override(None);
    }

    /// JSONC 目标（opencode）：接入后块外注释 / 其它 provider 逐字保留（保序补丁不整文件重排）。
    #[test]
    fn jsonc_target_preserves_comments_and_other_providers() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("opencode").unwrap();
        let ctx = primary_ctx(spec, base);
        std::fs::create_dir_all(ctx.path.parent().unwrap()).unwrap();
        let original = "{\n  // 我的注释\n  \"theme\": \"dark\",\n  \"provider\": {\n    \"other\": { \"name\": \"other\" }\n  }\n}\n";
        std::fs::write(&ctx.path, original).unwrap();

        apply("opencode", &desired(), base).unwrap();
        let after = read_ctx_text(&ctx);
        assert!(after.contains("// 我的注释"), "块外注释必须保留：{after}");
        assert!(after.contains("\"theme\": \"dark\""), "块外键必须保留：{after}");
        assert!(after.contains("\"other\""), "其它 provider 必须保留：{after}");
        assert!(after.contains("buddy-switch"), "托管 provider 必须写入：{after}");

        // 幂等重写后注释仍在。
        apply("opencode", &desired(), base).unwrap();
        let after2 = read_ctx_text(&ctx);
        assert!(after2.contains("// 我的注释"), "幂等重写后注释必须仍在：{after2}");
        cleanup(&home);
        set_client_running_override(None);
    }

    /// 漂移检测：改托管块内值 / 删除 BEGIN 标记 / 标记损坏，三种都判 drifted。
    /// 每个子场景用独立临时 home（标记损坏后旧块残留在框架当前不做清扫，见报告边界）。
    #[test]
    fn marked_block_drift_edit_marker_removed_or_corrupted() {
        set_client_running_override(Some(false));
        let cases: &[(&str, &str)] = &[
            ("codex", "edit"),
            ("gemini", "edit"),
            ("mcode", "edit"),
            ("codex", "remove-begin"),
            ("gemini", "remove-begin"),
            ("mcode", "remove-begin"),
            ("codex", "corrupt-end"),
            ("gemini", "corrupt-end"),
            ("mcode", "corrupt-end"),
        ];
        for (id, case) in cases {
            let home = temp_home();
            let base = Some(home.as_path());
            apply(id, &desired(), base).unwrap();
            let spec = spec_by_id(id).unwrap();
            let ctx = primary_ctx(spec, base);
            let text = read_ctx_text(&ctx);
            let mutated = match *case {
                "edit" => text
                    .lines()
                    .map(|line| {
                        let trimmed = line.trim_start();
                        let indent = &line[..line.len() - trimmed.len()];
                        let (prefix, new_line) = match *id {
                            "codex" => ("base_url = ", "base_url = \"http://edited.example/v1\""),
                            "gemini" => ("GEMINI_API_KEY=", "GEMINI_API_KEY=edited-secret"),
                            _ => ("apiKey: ", "apiKey: edited-secret"),
                        };
                        if trimmed.starts_with(prefix) {
                            format!("{indent}{new_line}")
                        } else {
                            line.to_string()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                "remove-begin" => text.replace(MARK_BEGIN, "# 标记被用户删除"),
                "corrupt-end" => text.replace(MARK_END, "# <<< buddy-switch: end-corrupted"),
                _ => unreachable!(),
            };
            std::fs::write(&ctx.path, mutated).unwrap();
            let report = verify(id, base).unwrap();
            assert_eq!(
                report["status"],
                json!("drifted"),
                "{id} 场景 {case} 应判 drifted"
            );
            cleanup(&home);
        }
        set_client_running_override(None);
    }

    /// 备份：写前备份文件存在且内容 == 接入前原字节；还原后文件回到接入前用户内容。
    #[test]
    fn backup_written_before_apply_and_restorable() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("gemini").unwrap();
        let ctx = primary_ctx(spec, base);
        std::fs::create_dir_all(ctx.path.parent().unwrap()).unwrap();
        let original = "# 用户自有环境变量\nUSER_KEEP=keep-me\n";
        std::fs::write(&ctx.path, original).unwrap();

        apply("gemini", &desired(), base).unwrap();

        // 备份目录：backups/<iso>/<filename>。
        let backups = backups_dir(spec, base);
        let entries: Vec<_> = std::fs::read_dir(&backups)
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert!(!entries.is_empty(), "接入前必须落备份");
        let mut backup_text: Option<String> = None;
        for entry in entries {
            let files: Vec<_> = std::fs::read_dir(entry.path()).unwrap().filter_map(|f| f.ok()).collect();
            for file in files {
                backup_text = Some(std::fs::read_to_string(file.path()).unwrap());
            }
        }
        assert_eq!(backup_text.as_deref(), Some(original), "备份内容必须是接入前原字节");

        // 还原：托管块被剔除，接入前用户内容原样保留。
        restore("gemini", base).unwrap();
        let restored = read_ctx_text(&ctx);
        assert!(restored.contains("USER_KEEP=keep-me"), "还原后用户内容必须保留");
        assert!(!restored.contains(MARK_BEGIN), "还原后托管块必须移除");
        assert!(!restored.contains("GEMINI_API_KEY"), "还原后托管凭据键必须移除");

        let report = verify("gemini", base).unwrap();
        assert_eq!(report["status"], json!("not-wired"), "还原后应为 not-wired");
        cleanup(&home);
        set_client_running_override(None);
    }

    /// 回读解析：用户手改托管块内值后，回读能解析出改后的值（漂移条目据此定位）。
    #[test]
    fn readback_parses_user_edited_managed_value() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        apply("gemini", &desired(), base).unwrap();
        let spec = spec_by_id("gemini").unwrap();
        let ctx = primary_ctx(spec, base);
        let text = read_ctx_text(&ctx)
            .lines()
            .map(|line| {
                if line.starts_with("GEMINI_API_KEY=") {
                    "GEMINI_API_KEY=edited-secret"
                } else {
                    line
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&ctx.path, &text).unwrap();

        let block = block_value_from_ctx(&ctx, &text).expect("应能解析托管块");
        assert_eq!(block["GEMINI_API_KEY"], json!("edited-secret"), "回读应取到用户手改后的值");

        let report = verify("gemini", base).unwrap();
        assert_eq!(report["status"], json!("drifted"));
        assert!(report["driftEntries"].as_array().unwrap().iter().any(|e| e["key"] == json!("GEMINI_API_KEY")));
        cleanup(&home);
        set_client_running_override(None);
    }

    /// 真实副本回放（需 `WB_REPLAY_REAL=1`）：把本机真实配置字节复制到临时 home，
    /// 跑 bind → verify(wired) → 手改托管值(drifted) → 阻止还原 → 撤销手改 → restore(not-wired)；
    /// 全程不读值进断言、不写真实配置。未开环境变量时跳过，避免在他人机器上触碰真实目录。
    #[test]
    fn replay_on_real_config_copies() {
        if std::env::var("WB_REPLAY_REAL").ok().as_deref() != Some("1") {
            return;
        }
        set_client_running_override(Some(false));
        let real_home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .map(PathBuf::from)
            .expect("回放需要真实 home");

        let mut replayed: Vec<&str> = Vec::new();
        for spec in TARGETS {
            let files = target_files(spec, None);
            let real_copies: Vec<(FileCtx, PathBuf)> = files
                .into_iter()
                .filter_map(|ctx| {
                    let real = real_home.join(PathBuf::from_iter(ctx.spec.path_rel.iter().copied()));
                    real.is_file().then_some((ctx, real))
                })
                .collect();
            if real_copies.is_empty() {
                continue;
            }
            if target_is_fail_closed(spec.id) {
                continue;
            }
            // dsh 是多文件三件联动（profiles/*.yml + .credentials.yaml + .env），
            // 本回放 harness 只变异首个主文件，无法覆盖其漂移/还原；由
            // `dsh_three_file_apply_verify_restore_round_trip` 专用测试覆盖。
            if spec.id == "dsh" {
                continue;
            }

            let home = temp_home();
            let base = Some(home.as_path());
            let mirror_files = target_files(spec, base);
            for (ctx, real) in &real_copies {
                let mirror = mirror_files
                    .iter()
                    .find(|m| m.slot == ctx.slot)
                    .unwrap();
                std::fs::create_dir_all(mirror.path.parent().unwrap()).unwrap();
                std::fs::copy(real, &mirror.path).unwrap();
            }

            apply(spec.id, &desired(), base).unwrap();
            let wired = verify(spec.id, base).unwrap();
            assert_eq!(wired["status"], json!("wired"), "{} 副本接入后应为 wired", spec.id);

            // 手改主文件托管值 ⇒ drifted（按格式分支改第一个可识别的托管键）。
            let primary = primary_ctx(spec, base);
            let text = read_ctx_text(&primary);
            let mutated = match primary.spec.format {
                WiringFormat::Toml => text.lines().map(|line| {
                    if line.starts_with("base_url = ") {
                        "base_url = \"http://replay-edited/v1\""
                    } else {
                        line
                    }
                }).collect::<Vec<_>>().join("\n"),
                WiringFormat::Env => text
                    .lines()
                    .map(|line| {
                        if line.starts_with("GEMINI_API_KEY=") {
                            "GEMINI_API_KEY=replay-edited"
                        } else {
                            line
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                WiringFormat::Yaml => text.lines().map(|line| {
                    let trimmed = line.trim_start();
                    let indent = &line[..line.len() - trimmed.len()];
                    if trimmed.starts_with("apiKey: ") {
                        format!("{indent}apiKey: replay-edited")
                    } else {
                        line.to_string()
                    }
                }).collect::<Vec<_>>().join("\n"),
                WiringFormat::Json | WiringFormat::Jsonc => {
                    let mut value: Value = serde_json::from_str(&text).unwrap();
                    let target_obj: Option<&mut Map<String, Value>> = if primary.spec.managed_block == ROOT_BLOCK {
                        value.as_object_mut()
                    } else {
                        value
                            .get_mut(primary.spec.managed_block)
                            .and_then(|v| v.as_object_mut())
                    };
                    if let Some(obj) = target_obj {
                        if let Some((k, v)) = obj.iter_mut().next() {
                            *v = json!("replay-edited");
                            let _ = k;
                        }
                    }
                    serde_json::to_string_pretty(&value).unwrap()
                }
            };
            std::fs::write(&primary.path, mutated).unwrap();
            let drifted = verify(spec.id, base).unwrap();
            assert_eq!(drifted["status"], json!("drifted"), "{} 副本手改后应判 drifted", spec.id);

            assert!(restore(spec.id, base).is_err());
            std::fs::write(&primary.path, &text).unwrap();
            restore(spec.id, base).unwrap();
            let after = verify(spec.id, base).unwrap();
            assert_eq!(after["status"], json!("not-wired"), "{} 还原后应为 not-wired", spec.id);

            replayed.push(spec.id);
            cleanup(&home);
        }
        assert!(!replayed.is_empty(), "WB_REPLAY_REAL=1 至少应有一个真实配置可回放");
        eprintln!("replayed real targets: {}", replayed.join(", "));
        set_client_running_override(None);
    }

    // -----------------------------------------------------------------------
    // R5 第二轮 · 专用真实结构落盘 + fail-closed + B7 条目感知
    // -----------------------------------------------------------------------

    fn apply_and_wired(id: &str, base: Option<&Path>) -> Value {
        apply(id, &desired(), base).unwrap();
        let report = verify(id, base).unwrap();
        assert_eq!(report["status"], json!("wired"), "{id} 接入后应为 wired");
        report
    }

    fn primary_text(id: &str, base: Option<&Path>) -> String {
        let spec = spec_by_id(id).unwrap();
        let ctx = target_files(spec, base).remove(0);
        std::fs::read_to_string(&ctx.path).unwrap()
    }

    /// zcode：双规则数组真实结构（providerRules / providerModelRules），保留既有规则。
    #[test]
    fn zcode_real_structure_round_trip() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("zcode").unwrap();
        let path = config_path(spec, base);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // 既有：外部规则 + 手动模型规则，接入后必须保留。
        std::fs::write(
            &path,
            json!({
                "schemaVersion": 1,
                "config": {
                    "providerConfigRules": { "providerRules": [{
                        "providerId": "foreign-provider",
                        "config": { "apiKey": "foreign-key" }
                    }] },
                    "modelConfigRules": {
                        "providerModelRules": [],
                        "manualProviderModelRules": [{ "modelId": "foreign-manual" }]
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        apply_and_wired("zcode", base);
        let text = primary_text("zcode", base);
        let doc: Value = serde_json::from_str(&text).unwrap();

        let provider_rules = doc
            .pointer("/config/providerConfigRules/providerRules")
            .and_then(Value::as_array)
            .unwrap();
        let ours = provider_rules
            .iter()
            .find(|r| r.get("providerId").and_then(Value::as_str) == Some("buddy-switch"))
            .expect("托管 provider 条目必须存在");
        assert_eq!(ours["providerName"], json!("buddy-switch"));
        assert_eq!(ours["config"]["access"]["type"], json!("api-key"));
        assert_eq!(ours["config"]["access"]["apiKey"], json!("sk-uni-test-key"));
        assert_eq!(
            ours["config"]["api"]["baseUrl"],
            json!("http://127.0.0.1:57892/v1")
        );
        assert_eq!(ours["config"]["personalModelIds"][0], json!("wb-test-model"));
        // 外部规则保留。
        assert!(provider_rules.iter().any(|r| {
            r.get("providerId").and_then(Value::as_str) == Some("foreign-provider")
        }));

        let model_rules = doc
            .pointer("/config/modelConfigRules/providerModelRules")
            .and_then(Value::as_array)
            .unwrap();
        let ours_model = model_rules.iter().find(|r| {
            r.get("providerId").and_then(Value::as_str) == Some("buddy-switch")
                && r.get("modelId") == Some(&json!("wb-test-model"))
        });
        assert!(ours_model.is_some(), "托管 modelRule 必须存在");
        assert_eq!(
            doc["config"]["modelConfigRules"]["manualProviderModelRules"][0]["modelId"],
            json!("foreign-manual")
        );

        // 手改托管 apiKey ⇒ drifted。
        let mut doc2: Value = serde_json::from_str(&text).unwrap();
        doc2.pointer_mut("/config/providerConfigRules/providerRules")
            .and_then(Value::as_array_mut)
            .unwrap()
            .iter_mut()
            .find(|r| r.get("providerId").and_then(Value::as_str) == Some("buddy-switch"))
            .unwrap()["config"]["access"]["apiKey"] = json!("replay-edited");
        std::fs::write(&path, serde_json::to_string_pretty(&doc2).unwrap()).unwrap();
        let drifted = verify("zcode", base).unwrap();
        assert_eq!(drifted["status"], json!("drifted"));

        assert!(restore("zcode", base).is_err());
        std::fs::write(&path, &text).unwrap();
        restore("zcode", base).unwrap();
        let after = verify("zcode", base).unwrap();
        assert_eq!(after["status"], json!("not-wired"));
        cleanup(&home);
        set_client_running_override(None);
    }

    /// mcode：custom_provider.buddy-switch 嵌套映射真实结构。
    #[test]
    fn mcode_real_structure_round_trip() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        apply_and_wired("mcode", base);
        let text = primary_text("mcode", base);
        assert!(text.contains("custom_provider:"));
        assert!(text.contains("buddy-switch:"));
        assert!(text.contains("apiKey: sk-uni-test-key"));
        assert!(text.contains("baseURL: http://127.0.0.1:57892/v1"));
        assert!(text.contains("authMode: api-key"));
        assert!(text.contains("User-Agent: minimax-code"));
        assert!(text.contains("wb-test-model:"));
        assert!(text.contains("name: wb-test-model"));

        // 手改 apiKey ⇒ drifted。
        let mutated = text.lines().map(|line| {
            if line.trim_start().starts_with("apiKey: ") {
                line.replace("sk-uni-test-key", "replay-edited")
            } else {
                line.to_string()
            }
        }).collect::<Vec<_>>().join("\n");
        let spec = spec_by_id("mcode").unwrap();
        let ctx = target_files(spec, base).remove(0);
        std::fs::write(&ctx.path, mutated).unwrap();
        assert_eq!(verify("mcode", base).unwrap()["status"], json!("drifted"));

        assert!(restore("mcode", base).is_err());
        std::fs::write(&ctx.path, &text).unwrap();
        restore("mcode", base).unwrap();
        assert_eq!(verify("mcode", base).unwrap()["status"], json!("not-wired"));
        cleanup(&home);
        set_client_running_override(None);
    }

    /// omp：providers.buddy-switch + models 对象数组真实结构。
    #[test]
    fn omp_real_structure_round_trip() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        apply_and_wired("omp", base);
        let text = primary_text("omp", base);
        assert!(text.contains("providers:"));
        assert!(text.contains("buddy-switch:"));
        assert!(text.contains("baseUrl: http://127.0.0.1:57892/v1"));
        assert!(text.contains("apiKey: sk-uni-test-key"));
        assert!(text.contains("- api: openai-completions"));
        assert!(text.contains("id: wb-test-model"));
        assert!(text.contains("name: wb-test-model"));
        assert!(text.contains("baseUrl: http://127.0.0.1:57892/v1"));

        // 手改 apiKey ⇒ drifted。
        let mutated = text.lines().map(|line| {
            if line.trim_start().starts_with("apiKey: ") {
                line.replace("sk-uni-test-key", "replay-edited")
            } else {
                line.to_string()
            }
        }).collect::<Vec<_>>().join("\n");
        let spec = spec_by_id("omp").unwrap();
        let ctx = target_files(spec, base).remove(0);
        std::fs::write(&ctx.path, mutated).unwrap();
        assert_eq!(verify("omp", base).unwrap()["status"], json!("drifted"));

        assert!(restore("omp", base).is_err());
        std::fs::write(&ctx.path, &text).unwrap();
        restore("omp", base).unwrap();
        assert_eq!(verify("omp", base).unwrap()["status"], json!("not-wired"));
        cleanup(&home);
        set_client_running_override(None);
    }

    /// pi：providers.buddy-switch 对象 + models 条目真实结构。
    #[test]
    fn pi_real_structure_round_trip() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        apply_and_wired("pi", base);
        let text = primary_text("pi", base);
        let doc: Value = serde_json::from_str(&text).unwrap();
        let entry = &doc["providers"]["buddy-switch"];
        assert_eq!(entry["name"], json!("buddy-switch"));
        assert_eq!(entry["baseUrl"], json!("http://127.0.0.1:57892/v1"));
        assert_eq!(entry["api"], json!("openai-completions"));
        assert_eq!(entry["apiKey"], json!("sk-uni-test-key"));
        assert_eq!(entry["compat"]["sendSessionAffinityHeaders"], json!(true));
        assert_eq!(entry["models"][0]["id"], json!("wb-test-model"));
        assert_eq!(entry["models"][0]["name"], json!("wb-test-model"));
        assert_eq!(entry["models"][0]["reasoning"], json!(true));

        // 手改 apiKey ⇒ drifted。
        let mut doc2: Value = serde_json::from_str(&text).unwrap();
        doc2["providers"]["buddy-switch"]["apiKey"] = json!("replay-edited");
        let spec = spec_by_id("pi").unwrap();
        let ctx = target_files(spec, base).remove(0);
        std::fs::write(&ctx.path, serde_json::to_string_pretty(&doc2).unwrap()).unwrap();
        assert_eq!(verify("pi", base).unwrap()["status"], json!("drifted"));

        assert!(restore("pi", base).is_err());
        std::fs::write(&ctx.path, &text).unwrap();
        restore("pi", base).unwrap();
        assert_eq!(verify("pi", base).unwrap()["status"], json!("not-wired"));
        cleanup(&home);
        set_client_running_override(None);
    }

    /// grokbuild：引号表名多模型表真实结构。
    #[test]
    fn grokbuild_real_structure_round_trip() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        apply_and_wired("grokbuild", base);
        let text = primary_text("grokbuild", base);
        assert!(text.contains("[model.\"buddy-switch/wb-test-model\"]"));
        assert!(text.contains("model = \"wb-test-model\""));
        assert!(text.contains("name = \"wb-test-model\""));
        assert!(text.contains("base_url = \"http://127.0.0.1:57892/v1\""));
        assert!(text.contains("api_key = \"sk-uni-test-key\""));
        assert!(text.contains("api_backend = \"chat_completions\""));

        // 手改 api_key ⇒ drifted。
        let mutated = text.lines().map(|line| {
            if line.trim_start().starts_with("api_key = ") {
                "api_key = \"replay-edited\"".to_string()
            } else {
                line.to_string()
            }
        }).collect::<Vec<_>>().join("\n");
        let spec = spec_by_id("grokbuild").unwrap();
        let ctx = target_files(spec, base).remove(0);
        std::fs::write(&ctx.path, mutated).unwrap();
        assert_eq!(verify("grokbuild", base).unwrap()["status"], json!("drifted"));

        assert!(restore("grokbuild", base).is_err());
        std::fs::write(&ctx.path, &text).unwrap();
        restore("grokbuild", base).unwrap();
        assert_eq!(verify("grokbuild", base).unwrap()["status"], json!("not-wired"));
        cleanup(&home);
        set_client_running_override(None);
    }

    /// codex：provider 表内联 `experimental_bearer_token`（真实 Key），不再写未定义的 env_key 引用。
    #[test]
    fn codex_inline_bearer_token_round_trip() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        apply_and_wired("codex", base);
        let text = primary_text("codex", base);
        assert!(text.contains("base_url = \"http://127.0.0.1:57892/v1\""));
        assert!(text.contains("experimental_bearer_token = \"sk-uni-test-key\""));
        assert!(!text.contains("env_key"));
        cleanup(&home);
        set_client_running_override(None);
    }

    /// opencode：legacy v1 结构 `provider.<id>.options.{baseURL,apiKey}` + `models.<model>.{name}`。
    #[test]
    fn opencode_legacy_options_nesting_round_trip() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        apply_and_wired("opencode", base);
        let text = primary_text("opencode", base);
        let doc: Value = serde_json::from_str(&text).unwrap();
        let provider = doc["provider"]["buddy-switch"].clone();
        assert_eq!(provider["options"]["baseURL"], json!("http://127.0.0.1:57892/v1"));
        assert_eq!(provider["options"]["apiKey"], json!("sk-uni-test-key"));
        assert_eq!(provider["models"]["wb-test-model"]["name"], json!("wb-test-model"));
        cleanup(&home);
        set_client_running_override(None);
    }

    /// grokbuild：Responses API 供应商 `api_backend = responses`；chat 写 `chat_completions`。
    #[test]
    fn grokbuild_api_backend_follows_wire_api() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        apply_and_wired("grokbuild", base);
        let text = primary_text("grokbuild", base);
        assert!(text.contains("api_backend = \"chat_completions\""));

        let d = WiringDesired { wire_api: "responses".to_string(), ..desired() };
        apply("grokbuild", &d, base).unwrap();
        let text2 = primary_text("grokbuild", base);
        assert!(text2.contains("api_backend = \"responses\""));
        cleanup(&home);
        set_client_running_override(None);
    }

    /// dsh 三件联动真实往返：apply → 三个 profile 落盘且可解析 + `.credentials.yaml`
    /// 保留既有 `records:` 与无关 `refs` + `.env` 写入；verify=wired；漂移后 drifted；
    /// restore 移除托管路由/refs/env 并保留 records 与外条目；二次 apply 幂等。
    #[test]
    fn dsh_three_file_apply_verify_restore_round_trip() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());

        // 预置 web profile：外插件条目 + 外路由（含模型序列），验证结构保留。
        let web_patch = home.join("profiles").join("web").join("cordis.patch.yml");
        std::fs::create_dir_all(web_patch.parent().unwrap()).unwrap();
        std::fs::write(
            &web_patch,
            "# 用户注释\n\
             - id: other-plugin\n\
             \x20\x20name: '@deepseek-ai/dsh-mcp-client'\n\
             \x20\x20config:\n\
             \x20\x20\x20\x20serverName: github\n\
             - id: llm-pi-ai\n\
             \x20\x20config:\n\
             \x20\x20\x20\x20providers:\n\
             \x20\x20\x20\x20\x20\x20user-route:\n\
             \x20\x20\x20\x20\x20\x20\x20\x20displayName: User Route\n\
             \x20\x20\x20\x20\x20\x20\x20\x20apiKeyEnv: USER_KEY\n\
             \x20\x20\x20\x20\x20\x20\x20\x20baseURL: https://user.example/v1\n\
             \x20\x20\x20\x20\x20\x20\x20\x20models:\n\
             \x20\x20\x20\x20\x20\x20\x20\x20\x20- id: user-model\n\
             \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20name: User Model\n",
        )
        .unwrap();
        // headless 目录已存在 → 触发第三个 profile；acp 目录不存在 → 不写。
        std::fs::create_dir_all(home.join("profiles").join("headless")).unwrap();

        // 预置凭据文件：OAuth records（含敏感字段）+ 无关 refs。
        let cred = home.join(".credentials.yaml");
        std::fs::write(
            &cred,
            "version: 1\n\
             records:\n\
             \x20\x20deepseek-account-platform/default:\n\
             \x20\x20\x20\x20kind: grant\n\
             \x20\x20\x20\x20payload:\n\
             \x20\x20\x20\x20\x20\x20token: secret-oauth-token\n\
             \x20\x20\x20\x20\x20\x20issuer: https://platform.deepseek.com\n\
             refs:\n\
             \x20\x20DEEPSEEK_API_KEY: existing-deepseek-key\n\
             \x20\x20MAGPIE_API_KEY: old-magpie-key\n",
        )
        .unwrap();
        // 预置 .env 无关变量。
        let env = home.join(".env");
        std::fs::write(&env, "USER_KEEP=keep-me\n").unwrap();

        // 多模型清单 + reasoningEfforts（对象与 false 两种口径，对齐 V4 报告）。
        let desired = WiringDesired {
            models: vec![
                WiringModel {
                    id: "wb-m1".to_string(),
                    name: "Model One".to_string(),
                    context_window: Some(128000),
                    max_tokens: Some(4096),
                    input: vec!["text".to_string(), "image".to_string()],
                    reasoning_efforts: Some(json!({
                        "off": null,
                        "low": "low",
                        "medium": "medium",
                        "high": "high"
                    })),
                },
                WiringModel {
                    id: "wb-m2".to_string(),
                    name: "Model Two".to_string(),
                    context_window: None,
                    max_tokens: None,
                    input: Vec::new(),
                    reasoning_efforts: Some(json!(false)),
                },
            ],
            ..desired()
        };

        let applied = apply("dsh", &desired, base).unwrap();
        assert_eq!(applied["changed"], json!(true));
        assert!(applied["backupId"].is_string(), "已存在文件应有备份 id");

        // 三个 profile 落盘且可被子集解析器解析，托管节点字段符合口径。
        for profile in ["web", "desktop", "headless"] {
            let path = home.join("profiles").join(profile).join("cordis.patch.yml");
            assert!(path.exists(), "{} profile 应写入", profile);
            let text = std::fs::read_to_string(&path).unwrap();
            let doc = super::dsh::parse_root_seq(&text).expect("补丁必须可解析");
            assert!(!doc.as_array().unwrap().is_empty(), "{} 补丁根序列非空", profile);
            let node = super::dsh::extract_provider(&text, MANAGED_ID).expect("托管路由存在");
            assert_eq!(node["apiKeyEnv"], json!("BUDDY_SWITCH_DSH_KEY"));
            assert_eq!(node["baseURL"], json!("http://127.0.0.1:57892/v1"));
            assert_eq!(node["api"], json!("openai-completions"));
            let models = node["models"].as_array().unwrap();
            assert_eq!(models.len(), 2);
            assert_eq!(models[0]["contextWindow"], json!(128000));
            assert_eq!(models[0]["maxTokens"], json!(4096));
            assert_eq!(models[0]["input"], json!(["text", "image"]));
            assert_eq!(models[0]["reasoningEfforts"]["high"], json!("high"));
            assert_eq!(models[1]["reasoningEfforts"], json!(false));
        }
        assert!(
            !home.join("profiles").join("acp").join("cordis.patch.yml").exists(),
            "acp 目录不存在时不得写入"
        );

        // web 外插件条目 / 外路由 / 外模型保留。
        let web_after = std::fs::read_to_string(&web_patch).unwrap();
        assert!(web_after.contains("other-plugin"), "外插件条目保留");
        assert!(web_after.contains("user-route"), "外路由保留");
        assert!(web_after.contains("user-model"), "外路由模型保留");

        // credentials：records 与无关 refs 保留，托管 refs 写入。
        let cred_after = std::fs::read_to_string(&cred).unwrap();
        assert!(cred_after.contains("records:"));
        assert!(cred_after.contains("secret-oauth-token"), "records 内容逐行保留");
        assert!(cred_after.contains("DEEPSEEK_API_KEY: existing-deepseek-key"));
        assert!(cred_after.contains("MAGPIE_API_KEY: old-magpie-key"));
        assert!(cred_after.contains("BUDDY_SWITCH_DSH_KEY: sk-uni-test-key"));

        // .env：无关变量保留 + 同名引用写入。
        let env_after = std::fs::read_to_string(&env).unwrap();
        assert!(env_after.contains("USER_KEEP=keep-me"));
        assert!(env_after.contains("BUDDY_SWITCH_DSH_KEY=sk-uni-test-key"));

        // verify = wired。
        let report = verify("dsh", base).unwrap();
        assert_eq!(report["status"], json!("wired"));
        assert_eq!(report["unsupported"], json!(false));

        // 幂等：二次 apply 不重复堆叠路由键。
        apply("dsh", &desired, base).unwrap();
        let web_second = std::fs::read_to_string(&web_patch).unwrap();
        assert_eq!(web_second.matches("buddy-switch:").count(), 1, "路由键不得重复");

        // 漂移：只改 web profile 的 baseURL。
        let drifted = web_second.replace("http://127.0.0.1:57892/v1", "http://drifted.example/v1");
        std::fs::write(&web_patch, drifted).unwrap();
        let drift_report = verify("dsh", base).unwrap();
        assert_eq!(drift_report["status"], json!("drifted"));
        assert!(
            drift_report["driftEntries"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| {
                    e["slot"] == "profile:web"
                        && e["key"].as_str().unwrap_or("").contains("baseURL")
                }),
            "应报告 web profile baseURL 漂移"
        );

        assert!(restore("dsh", base).is_err());
        std::fs::write(&web_patch, &web_second).unwrap();
        let restored = restore("dsh", base).unwrap();
        assert_eq!(restored["restored"], json!(true));
        let after_restore = verify("dsh", base).unwrap();
        assert_eq!(after_restore["status"], json!("not-wired"));

        // web：托管路由移除，外条目 / 外路由保留。
        let web_restored = std::fs::read_to_string(&web_patch).unwrap();
        assert!(!web_restored.contains("buddy-switch"), "托管路由应移除");
        assert!(web_restored.contains("other-plugin"));
        assert!(web_restored.contains("user-route"));
        assert!(web_restored.contains("user-model"));

        // credentials：托管 refs 移除，records 与无关 refs 保留。
        let cred_restored = std::fs::read_to_string(&cred).unwrap();
        assert!(!cred_restored.contains("BUDDY_SWITCH_DSH_KEY"));
        assert!(cred_restored.contains("records:"));
        assert!(cred_restored.contains("secret-oauth-token"));
        assert!(cred_restored.contains("DEEPSEEK_API_KEY: existing-deepseek-key"));
        assert!(cred_restored.contains("MAGPIE_API_KEY: old-magpie-key"));

        // .env：托管行移除，无关变量保留。
        let env_restored = std::fs::read_to_string(&env).unwrap();
        assert!(!env_restored.contains("BUDDY_SWITCH_DSH_KEY"));
        assert!(env_restored.contains("USER_KEEP=keep-me"));

        // 新建的 desktop/headless 补丁在 restore 后剪枝为空序列。
        for profile in ["desktop", "headless"] {
            let text = std::fs::read_to_string(
                home.join("profiles").join(profile).join("cordis.patch.yml"),
            )
            .unwrap();
            let doc = super::dsh::parse_root_seq(&text).unwrap();
            assert!(
                doc.as_array().unwrap().is_empty(),
                "{} 托管条目应剪枝为空序列",
                profile
            );
        }

        cleanup(&home);
        set_client_running_override(None);
    }

    /// dsh home 级补丁遮蔽：apply 拒绝（parse_failed）且不写任何 profile/cred/env 文件，
    /// home 补丁原字节不动；只读 verify 仍返回 not-wired。
    #[test]
    fn dsh_home_shadow_rejects_apply_without_writes() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());

        let home_patch = home.join("cordis.patch.yml");
        std::fs::write(
            &home_patch,
            "- id: llm-pi-ai\n  config:\n    providers:\n      shadow:\n        displayName: Shadow\n",
        )
        .unwrap();

        let err = apply("dsh", &desired(), base).unwrap_err();
        assert!(err.contains("agent.wiring.parse_failed"));
        assert!(err.contains("llm-pi-ai"));

        // 0 写入：profiles 目录 / .credentials.yaml / .env 均未创建。
        assert!(!home.join("profiles").exists());
        assert!(!home.join(".credentials.yaml").exists());
        assert!(!home.join(".env").exists());
        // home 补丁原字节未动。
        let unchanged = std::fs::read_to_string(&home_patch).unwrap();
        assert!(unchanged.contains("shadow"));

        // 遮蔽场景下只读 verify 不报错，返回 not-wired。
        let report = verify("dsh", base).unwrap();
        assert_eq!(report["status"], json!("not-wired"));

        cleanup(&home);
        set_client_running_override(None);
    }

    /// v17 旧-only 自动迁移：旧 `buddy` 路由 + `BUDDY_SWITCH_API_KEY` refs/env 存在、
    /// 新名不存在时，apply 写入新托管条目后移除旧名；records / 无关条目保留；幂等。
    #[test]
    fn dsh_legacy_old_only_auto_migrates_on_apply() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());

        // web profile：旧 `buddy` 路由（旧 apiKeyEnv 名 + 旧模型序列）。
        let web_patch = home.join("profiles").join("web").join("cordis.patch.yml");
        std::fs::create_dir_all(web_patch.parent().unwrap()).unwrap();
        std::fs::write(
            &web_patch,
            "- id: llm-pi-ai\n\
             \x20\x20config:\n\
             \x20\x20\x20\x20providers:\n\
             \x20\x20\x20\x20\x20\x20buddy:\n\
             \x20\x20\x20\x20\x20\x20\x20\x20displayName: BuddySwitch\n\
             \x20\x20\x20\x20\x20\x20\x20\x20apiKeyEnv: BUDDY_API_KEY\n\
             \x20\x20\x20\x20\x20\x20\x20\x20baseURL: http://127.0.0.1:57892/v1\n\
             \x20\x20\x20\x20\x20\x20\x20\x20api: openai-completions\n\
             \x20\x20\x20\x20\x20\x20\x20\x20models:\n\
             \x20\x20\x20\x20\x20\x20\x20\x20\x20- id: wb-old-model\n\
             \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20name: Old Model\n",
        )
        .unwrap();

        // credentials：records + 旧 refs + 无关 refs；无新 refs。
        let cred = home.join(".credentials.yaml");
        std::fs::write(
            &cred,
            "version: 1\n\
             records:\n\
             \x20\x20deepseek-account-platform/default:\n\
             \x20\x20\x20\x20kind: grant\n\
             \x20\x20\x20\x20payload:\n\
             \x20\x20\x20\x20\x20\x20token: secret-oauth-token\n\
             refs:\n\
             \x20\x20BUDDY_SWITCH_API_KEY: sk-legacy-old-key\n\
             \x20\x20DEEPSEEK_API_KEY: existing-deepseek-key\n",
        )
        .unwrap();

        // .env：旧引用 + 无关变量。
        let env = home.join(".env");
        std::fs::write(
            &env,
            "USER_KEEP=keep-me\nBUDDY_SWITCH_API_KEY=old-env-key\n",
        )
        .unwrap();

        let applied = apply("dsh", &desired(), base).unwrap();
        assert_eq!(applied["changed"], json!(true));
        let legacy = &applied["legacy"];
        assert_eq!(legacy["detected"], json!(true));
        assert_eq!(legacy["coexistence"], json!(false));
        let migrated_routes: Vec<&str> = legacy["migrated"]["routes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(migrated_routes.contains(&"web"), "应迁移 web 旧路由: {migrated_routes:?}");
        assert_eq!(legacy["migrated"]["refs"], json!(true));
        assert_eq!(legacy["migrated"]["env"], json!(true));

        // web：旧路由键消失，新托管路由到位且指向新 ref 名。
        let web_after = std::fs::read_to_string(&web_patch).unwrap();
        assert!(super::dsh::extract_provider(&web_after, "buddy").is_none(), "旧 buddy 路由应移除");
        let new_node = super::dsh::extract_provider(&web_after, MANAGED_ID).expect("新路由存在");
        assert_eq!(new_node["apiKeyEnv"], json!("BUDDY_SWITCH_DSH_KEY"));

        // credentials：新 refs 写入（desired.key），旧 refs 移除，records / 无关 refs 保留。
        let cred_after = std::fs::read_to_string(&cred).unwrap();
        assert_eq!(
            super::dsh::extract_ref(&cred_after, "BUDDY_SWITCH_DSH_KEY").as_deref(),
            Some("sk-uni-test-key")
        );
        assert!(super::dsh::extract_ref(&cred_after, "BUDDY_SWITCH_API_KEY").is_none());
        assert!(cred_after.contains("secret-oauth-token"), "records 必须保留");
        assert!(cred_after.contains("DEEPSEEK_API_KEY: existing-deepseek-key"));

        // .env：新引用写入，旧引用移除，无关变量保留。
        let env_after = std::fs::read_to_string(&env).unwrap();
        assert_eq!(
            super::dsh::extract_env(&env_after, "BUDDY_SWITCH_DSH_KEY").as_deref(),
            Some("sk-uni-test-key")
        );
        assert!(super::dsh::extract_env(&env_after, "BUDDY_SWITCH_API_KEY").is_none());
        assert!(env_after.contains("USER_KEEP=keep-me"));

        // verify wired。
        assert_eq!(verify("dsh", base).unwrap()["status"], json!("wired"));

        // 幂等：二次 apply 不再报告迁移，旧名不复活。
        let second = apply("dsh", &desired(), base).unwrap();
        assert_eq!(second["legacy"]["detected"], json!(false));
        assert_eq!(second["legacy"]["migrated"]["routes"].as_array().unwrap().len(), 0);
        assert_eq!(second["legacy"]["migrated"]["refs"], json!(false));
        let web_second = std::fs::read_to_string(&web_patch).unwrap();
        assert!(super::dsh::extract_provider(&web_second, "buddy").is_none());

        cleanup(&home);
        set_client_running_override(None);
    }

    /// v17 新旧并存：默认 apply **不删**旧条目，仅报告；显式 cleanup_legacy 才清理，
    /// 且新托管条目 / records 不受影响，清理幂等。
    #[test]
    fn dsh_legacy_coexistence_kept_then_explicit_cleanup() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());

        // web profile：旧 buddy 与新 buddy-switch 并存。
        let web_patch = home.join("profiles").join("web").join("cordis.patch.yml");
        std::fs::create_dir_all(web_patch.parent().unwrap()).unwrap();
        std::fs::write(
            &web_patch,
            "- id: llm-pi-ai\n\
             \x20\x20config:\n\
             \x20\x20\x20\x20providers:\n\
             \x20\x20\x20\x20\x20\x20buddy:\n\
             \x20\x20\x20\x20\x20\x20\x20\x20displayName: Old Buddy\n\
             \x20\x20\x20\x20\x20\x20\x20\x20apiKeyEnv: BUDDY_API_KEY\n\
             \x20\x20\x20\x20\x20\x20\x20\x20baseURL: http://127.0.0.1:57892/v1\n\
             \x20\x20\x20\x20\x20\x20\x20\x20api: openai-completions\n\
             \x20\x20\x20\x20\x20\x20\x20\x20models:\n\
             \x20\x20\x20\x20\x20\x20\x20\x20\x20- id: wb-old\n\
             \x20\x20\x20\x20\x20\x20\x20\x20\x20\x20\x20name: Old\n\
             \x20\x20\x20\x20\x20\x20buddy-switch:\n\
             \x20\x20\x20\x20\x20\x20\x20\x20displayName: BuddySwitch\n\
             \x20\x20\x20\x20\x20\x20\x20\x20apiKeyEnv: BUDDY_SWITCH_DSH_KEY\n\
             \x20\x20\x20\x20\x20\x20\x20\x20baseURL: http://127.0.0.1:57892/v1\n\
             \x20\x20\x20\x20\x20\x20\x20\x20api: openai-completions\n",
        )
        .unwrap();

        // credentials：旧 refs 与新 refs 并存 + records。
        let cred = home.join(".credentials.yaml");
        std::fs::write(
            &cred,
            "version: 1\n\
             records:\n\
             \x20\x20deepseek-account-platform/default:\n\
             \x20\x20\x20\x20kind: grant\n\
             \x20\x20\x20\x20payload:\n\
             \x20\x20\x20\x20\x20\x20token: secret-oauth-token\n\
             refs:\n\
             \x20\x20BUDDY_SWITCH_API_KEY: sk-legacy-old-key\n\
             \x20\x20BUDDY_SWITCH_DSH_KEY: sk-new-key\n",
        )
        .unwrap();

        let applied = apply("dsh", &desired(), base).unwrap();
        let legacy = &applied["legacy"];
        assert_eq!(legacy["coexistence"], json!(true));
        assert_eq!(legacy["migrated"]["routes"].as_array().unwrap().len(), 0);
        assert_eq!(legacy["migrated"]["refs"], json!(false));
        assert!(legacy["hint"].as_str().unwrap_or("").contains("cleanup_legacy"));

        // 默认 apply 不删旧条目。
        let web_after = std::fs::read_to_string(&web_patch).unwrap();
        assert!(super::dsh::extract_provider(&web_after, "buddy").is_some(), "并存旧路由必须保留");
        let cred_after = std::fs::read_to_string(&cred).unwrap();
        assert!(super::dsh::extract_ref(&cred_after, "BUDDY_SWITCH_API_KEY").is_some(), "并存旧 refs 必须保留");
        assert_eq!(verify("dsh", base).unwrap()["status"], json!("wired"));

        // 显式清理：旧路由 / 旧 refs 移除，新托管条目与 records 保留。
        let cleaned = cleanup_legacy("dsh", base, LegacyCleanupScope::all()).unwrap();
        assert_eq!(cleaned["cleaned"], json!(true));
        let removed_routes: Vec<&str> = cleaned["removed"]["routes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(removed_routes.contains(&"web"));
        assert!(cleaned["removed"]["refs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str() == Some("BUDDY_SWITCH_API_KEY")));

        let web_clean = std::fs::read_to_string(&web_patch).unwrap();
        assert!(super::dsh::extract_provider(&web_clean, "buddy").is_none());
        assert!(super::dsh::extract_provider(&web_clean, MANAGED_ID).is_some(), "新路由不得被清理");
        let cred_clean = std::fs::read_to_string(&cred).unwrap();
        assert!(super::dsh::extract_ref(&cred_clean, "BUDDY_SWITCH_API_KEY").is_none());
        assert_eq!(
            super::dsh::extract_ref(&cred_clean, "BUDDY_SWITCH_DSH_KEY").as_deref(),
            Some("sk-uni-test-key")
        );
        assert!(cred_clean.contains("secret-oauth-token"), "records 不得被清理");
        assert_eq!(verify("dsh", base).unwrap()["status"], json!("wired"));

        // 幂等：再次清理无旧条目 → removedCount 0。
        let again = cleanup_legacy("dsh", base, LegacyCleanupScope::all()).unwrap();
        assert_eq!(again["removedCount"], json!(0));

        cleanup(&home);
        set_client_running_override(None);
    }

    /// v17 无旧条目：apply 报告 legacy.detected=false；cleanup 空操作；非 dsh 目标拒绝清理。
    #[test]
    fn dsh_legacy_absent_noop_and_unsupported_target() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());

        // 仅无关用户路由 + 无关 refs。
        let web_patch = home.join("profiles").join("web").join("cordis.patch.yml");
        std::fs::create_dir_all(web_patch.parent().unwrap()).unwrap();
        std::fs::write(
            &web_patch,
            "- id: llm-pi-ai\n\
             \x20\x20config:\n\
             \x20\x20\x20\x20providers:\n\
             \x20\x20\x20\x20\x20\x20user-route:\n\
             \x20\x20\x20\x20\x20\x20\x20\x20displayName: User Route\n",
        )
        .unwrap();
        let cred = home.join(".credentials.yaml");
        std::fs::write(&cred, "refs:\n  DEEPSEEK_API_KEY: keep\n").unwrap();

        let applied = apply("dsh", &desired(), base).unwrap();
        assert_eq!(applied["legacy"]["detected"], json!(false));
        assert_eq!(applied["legacy"]["migrated"]["routes"].as_array().unwrap().len(), 0);
        assert_eq!(verify("dsh", base).unwrap()["status"], json!("wired"));

        let cleaned = cleanup_legacy("dsh", base, LegacyCleanupScope::all()).unwrap();
        assert_eq!(cleaned["removedCount"], json!(0));

        // 非 dsh 目标不支持旧条目清理。
        let err = cleanup_legacy("codex", base, LegacyCleanupScope::all()).unwrap_err();
        assert!(err.contains("agent.wiring.unsupported"), "非 dsh 应返回 unsupported: {err}");

        cleanup(&home);
        set_client_running_override(None);
    }

    /// v17 home 遮蔽配置存在时，显式清理同样 fail-closed，且不改动 profile 文件。
    #[test]
    fn dsh_legacy_cleanup_home_shadow_rejected() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());

        let home_patch = home.join("cordis.patch.yml");
        std::fs::write(
            &home_patch,
            "- id: llm-pi-ai\n  config:\n    providers:\n      shadow:\n        displayName: Shadow\n",
        )
        .unwrap();
        let web_patch = home.join("profiles").join("web").join("cordis.patch.yml");
        std::fs::create_dir_all(web_patch.parent().unwrap()).unwrap();
        std::fs::write(
            &web_patch,
            "- id: llm-pi-ai\n  config:\n    providers:\n      buddy:\n        displayName: Old\n",
        )
        .unwrap();

        let err = cleanup_legacy("dsh", base, LegacyCleanupScope::all()).unwrap_err();
        assert!(err.contains("agent.wiring.parse_failed"));
        assert!(err.contains("llm-pi-ai"));
        let unchanged = std::fs::read_to_string(&web_patch).unwrap();
        assert!(unchanged.contains("buddy"), "失败回滚/拒绝时 profile 不得改动");

        cleanup(&home);
        set_client_running_override(None);
    }

    /// v17.2 只读探测：verify / list_targets 对 dsh 返回 `legacy.detected`；
    /// 无旧条目为 false，旧-only 与新旧并存均为 true（探测只读，不写盘）。
    #[test]
    fn dsh_legacy_status_detection_readonly() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());

        // 无任何 dsh 文件：detected=false / coexistence=false。
        let report = verify("dsh", base).unwrap();
        assert_eq!(report["legacy"]["detected"], json!(false));
        assert_eq!(report["legacy"]["coexistence"], json!(false));
        let listed = list_targets(base).unwrap();
        let dsh_listed = listed["targets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["target"] == json!("dsh"))
            .expect("list_targets 必须含 dsh");
        assert_eq!(dsh_listed["legacy"]["detected"], json!(false));

        // 旧-only：web 仅有旧 buddy 路由 → detected=true、coexistence=false。
        let web_patch = home.join("profiles").join("web").join("cordis.patch.yml");
        std::fs::create_dir_all(web_patch.parent().unwrap()).unwrap();
        std::fs::write(
            &web_patch,
            "- id: llm-pi-ai\n\
             \x20\x20config:\n\
             \x20\x20\x20\x20providers:\n\
             \x20\x20\x20\x20\x20\x20buddy:\n\
             \x20\x20\x20\x20\x20\x20\x20\x20displayName: Old Buddy\n\
             \x20\x20\x20\x20\x20\x20\x20\x20apiKeyEnv: BUDDY_API_KEY\n",
        )
        .unwrap();
        let report = verify("dsh", base).unwrap();
        assert_eq!(report["legacy"]["detected"], json!(true));
        assert_eq!(report["legacy"]["coexistence"], json!(false));

        // 并存：web 同时存在新 buddy-switch 路由 → coexistence=true。
        let text = std::fs::read_to_string(&web_patch).unwrap();
        let updated = text.replace(
            "apiKeyEnv: BUDDY_API_KEY\n",
            "apiKeyEnv: BUDDY_API_KEY\n\
             \x20\x20\x20\x20\x20\x20buddy-switch:\n\
             \x20\x20\x20\x20\x20\x20\x20\x20displayName: BuddySwitch\n\
             \x20\x20\x20\x20\x20\x20\x20\x20apiKeyEnv: BUDDY_SWITCH_DSH_KEY\n",
        );
        std::fs::write(&web_patch, updated).unwrap();
        let report = verify("dsh", base).unwrap();
        assert_eq!(report["legacy"]["detected"], json!(true));
        assert_eq!(report["legacy"]["coexistence"], json!(true));

        cleanup(&home);
        set_client_running_override(None);
    }

    /// v17.2 multica 固化：web/headless/acp/multica 四 profile 均含旧 buddy 路由时，
    /// 显式清理只清白名单内三处，multica 文件字节级不变（multica 不纳入 dsh 清理白名单）。
    #[test]
    fn dsh_cleanup_legacy_keeps_multica_profile_byte_unchanged() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());

        let seed_old_route = |profile: &str| {
            let path = home.join("profiles").join(profile).join("cordis.patch.yml");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                &path,
                "- id: llm-pi-ai\n\
                 \x20\x20config:\n\
                 \x20\x20\x20\x20providers:\n\
                 \x20\x20\x20\x20\x20\x20buddy:\n\
                 \x20\x20\x20\x20\x20\x20\x20\x20displayName: Old Buddy\n\
                 \x20\x20\x20\x20\x20\x20\x20\x20apiKeyEnv: BUDDY_API_KEY\n\
                 \x20\x20\x20\x20\x20\x20\x20\x20baseURL: http://127.0.0.1:57892/v1\n\
                 \x20\x20\x20\x20\x20\x20\x20\x20api: openai-completions\n",
            )
            .unwrap();
            path
        };

        let web = seed_old_route("web");
        let headless = seed_old_route("headless");
        let acp = seed_old_route("acp");
        let multica = seed_old_route("multica");
        let multica_before = std::fs::read_to_string(&multica).unwrap();

        let cleaned = cleanup_legacy("dsh", base, LegacyCleanupScope::all()).unwrap();
        let removed_routes: Vec<&str> = cleaned["removed"]["routes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(removed_routes.contains(&"web"), "{removed_routes:?}");
        assert!(removed_routes.contains(&"headless"), "{removed_routes:?}");
        assert!(removed_routes.contains(&"acp"), "{removed_routes:?}");
        assert!(
            !removed_routes.contains(&"multica"),
            "multica 不得进入清理清单: {removed_routes:?}"
        );

        for path in [&web, &headless, &acp] {
            let text = std::fs::read_to_string(path).unwrap();
            assert!(
                super::dsh::extract_provider(&text, "buddy").is_none(),
                "白名单 profile 旧路由应被清除: {path:?}"
            );
        }
        let multica_after = std::fs::read_to_string(&multica).unwrap();
        assert_eq!(multica_after, multica_before, "multica 补丁必须字节级不变");
        assert!(multica_after.contains("buddy"), "multica 旧路由应原样保留");

        cleanup(&home);
        set_client_running_override(None);
    }

    /// B7：数组目标里用户自有条目不计漂移；托管条目被识别后只比对托管字段。
    #[test]
    fn array_target_foreign_entries_not_drifted() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        let spec = spec_by_id("copilot").unwrap();
        let path = config_path(spec, base);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // 既有外部条目。
        std::fs::write(
            &path,
            json!({
                "providers": [{ "name": "foreign-provider", "type": "openai", "apiKey": "x" }]
            })
            .to_string(),
        )
        .unwrap();

        apply_and_wired("copilot", base);
        let text = primary_text("copilot", base);
        let doc: Value = serde_json::from_str(&text).unwrap();
        let providers = doc["providers"].as_array().unwrap();
        assert!(providers.iter().any(|p| {
            p.get("name").and_then(Value::as_str) == Some("foreign-provider")
        }));
        assert!(providers.iter().any(|p| {
            p.get("name").and_then(Value::as_str) == Some("buddy-switch")
        }));

        // 再追加一个外部条目（模拟用户自有配置），仍判 wired。
        let mut doc2: Value = serde_json::from_str(&text).unwrap();
        doc2["providers"].as_array_mut().unwrap().push(json!({
            "name": "another-foreign", "type": "openai", "apiKey": "y"
        }));
        std::fs::write(&path, serde_json::to_string_pretty(&doc2).unwrap()).unwrap();
        let report = verify("copilot", base).unwrap();
        assert_eq!(report["status"], json!("wired"), "外部条目不计漂移");

        restore("copilot", base).unwrap();
        let after: Value = serde_json::from_str(
            &std::fs::read_to_string(&path).unwrap(),
        )
        .unwrap();
        let providers = after["providers"].as_array().unwrap();
        assert!(providers.iter().any(|p| {
            p.get("name").and_then(Value::as_str) == Some("foreign-provider")
        }));
        assert!(providers.iter().any(|p| {
            p.get("name").and_then(Value::as_str) == Some("another-foreign")
        }));
        assert!(!providers.iter().any(|p| {
            p.get("name").and_then(Value::as_str) == Some("buddy-switch")
        }));
        cleanup(&home);
        set_client_running_override(None);
    }

    /// 标记损坏是外部修改。渲染可去重，自动重写与还原均须保留用户原文。
    #[test]
    fn marker_corrupted_reapply_stops_without_overwriting() {
        set_client_running_override(Some(false));
        let home = temp_home();
        let base = Some(home.as_path());
        apply_and_wired("grokbuild", base);
        let spec = spec_by_id("grokbuild").unwrap();
        let ctx = target_files(spec, base).remove(0);
        let text = std::fs::read_to_string(&ctx.path).unwrap();

        // 剥掉 BEGIN/END 标记（模拟标记损坏），旧表行成为残块。
        let corrupted = text
            .lines()
            .filter(|line| !line.contains(MARK_BEGIN) && !line.contains(MARK_END))
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&ctx.path, &corrupted).unwrap();
        assert!(apply("grokbuild", &desired(), base).is_err());
        assert!(restore("grokbuild", base).is_err());
        assert_eq!(std::fs::read_to_string(&ctx.path).unwrap(), corrupted);

        let blocks = managed_map(spec, &desired());
        let rewritten = render_file(&ctx, &corrupted, &blocks[&ctx.slot]).unwrap();
        assert_eq!(rewritten.matches("[model.\"buddy-switch/").count(), 1, "旧表不得残留多张");
        assert!(rewritten.contains("[model.\"buddy-switch/wb-test-model\"]"));
        cleanup(&home);
        set_client_running_override(None);
    }
}
