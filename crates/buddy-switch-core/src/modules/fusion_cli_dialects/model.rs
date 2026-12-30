//! 归一化接入模型与方言注册表（COMP-03 · 13 条 CC-CLI 尾款）。
//!
//! 本模块只做「专属字段映射 / 目标文件位置 / 还原规则」：把上游归一化的供应商卡片投影成
//! 各客户端原生配置方言的托管片段；落盘前的形状预检、托管块字节保留与 symlink 安全写入
//! 复用 `super::fusion_cfg_env`，不在此重复实现 config_io 引擎。
//!
//! 路径、环境变量名、兜底目录、托管字段路径均来自固定 SHA 上游源码核对：
//! - cc-switch `c4c6674d`：`src-tauri/src/<client>_config.rs` / `copilot_config.rs` / `qoder_models.rs`
//! - Magpie `1161d7fa`：`internal/agents/` 与 `internal/edit/` 下对应客户端方言

use std::path::{Path, PathBuf};

use super::error::DialectError;

/// 被托管配置文档格式档位（与 `fusion_cfg_env::precheck::DocKind` 对齐，本地副本避免跨模块耦合）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocFormat {
    Json,
    Toml,
    Yaml,
    DotEnv,
}

/// 被托管配置文件在客户端目录中的角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileRole {
    /// 主写入文件。
    Main,
    /// 附加联动文件（多文件客户端），同属累加写入。
    Extra,
    /// 只读边界：本工具绝不写入（官方凭据 / 会话库 / 只读 CLI settings 等）。
    ReadOnly,
}

/// 写入语义档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WritePolicy {
    /// 对象 / 标记块累加：只 upsert 托管块，块外键与字节逐字保留。
    AdditiveManagedBlock,
    /// 根级合并：把托管片段合并进文档根对象，其余根键保留。
    AdditiveRootMerge,
    /// 顶层 `providers`（或同义键）对象按 provider id 累加 / 原位替换。
    AccumulateObject,
    /// 顶层数组按 `id` / `name` 归属键原位替换、新建追加，其余条目不动。
    AccumulateArray,
    /// 官方登录卡启动式：不写任何配置文件（只拉起终端 / 透传官方登录态）。
    LauncherOnly,
    /// 附加联动文件（本层不投影正文，由专用分支消费）。
    Extra,
}

/// 单个被托管的配置文件规格。
#[derive(Debug, Clone, Copy)]
pub struct DialectFile {
    /// 相对用户主目录的路径段。
    pub rel: &'static [&'static str],
    /// 文档格式档位（预检用）。
    pub format: DocFormat,
    /// 托管块顶层键；`__root__` 表示根级合并。
    pub managed_block: &'static str,
    /// 文件角色。
    pub role: FileRole,
}

/// 一个客户端方言目标。
#[derive(Debug, Clone, Copy)]
pub struct DialectSpec {
    /// 跨子系统统一客户端键（与 `agent_wiring` / `agent_sessions` 对齐）。
    pub client_id: &'static str,
    /// 品牌展示名（不翻译）。
    pub display_name: &'static str,
    /// 主文件格式。
    pub format: DocFormat,
    /// 写入语义。
    pub write_policy: WritePolicy,
    /// 目录覆盖环境变量（按优先级从高到低；任一非空即采用）。
    pub env_vars: &'static [&'static str],
    /// 无环境变量时相对 home 的兜底目录段。
    pub fallback_rel: &'static [&'static str],
    /// 该客户端的全部配置位（主 + 附加 + 只读）。
    pub files: &'static [DialectFile],
    /// 方言边界说明（未对齐项 / 只读口径）。
    pub notes: &'static str,
}

/// 归一化的单个模型条目。
#[derive(Debug, Clone, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WireModel {
    /// 模型 id。
    pub id: String,
    /// 展示名；为空时回退 `id`。
    pub name: String,
    /// 上下文窗口；缺省不写该键。
    pub context_window: Option<u64>,
    /// 最大输出；缺省不写该键。
    pub max_tokens: Option<u64>,
    /// 推理档位 / thinking 标记（方言透传，按客户端方言投影）。
    pub reasoning: Option<serde_json::Value>,
    /// 输入模态（`text` / `image`）；空数组不写。
    pub input: Vec<String>,
}

/// 用量查询脚本元数据（对应上游 `UsageScript`；Pi 等客户端按 provider 存）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct UsageScript {
    pub enabled: bool,
    pub language: String,
    pub code: String,
    pub timeout: Option<u64>,
    #[serde(rename = "apiKey")]
    pub api_key: Option<String>,
    #[serde(rename = "baseUrl")]
    pub base_url: Option<String>,
    #[serde(rename = "accessToken")]
    pub access_token: Option<String>,
    #[serde(rename = "userId")]
    pub user_id: Option<String>,
}

/// 归一化供应商卡片（与客户端方言无关的中间表示）。
#[derive(Debug, Clone, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WireProvider {
    /// 供应商 / 卡片 id（方言内归属键）。
    pub id: String,
    /// 展示名。
    pub display_name: String,
    /// OpenAI 兼容 base（含 `/v1`，如上游要求根地址由方言层剥离）。
    pub base_url: String,
    /// 本网关 Key；只在投影时进入方言字段，错误日志不回显。
    pub api_key: String,
    /// 模型清单。
    pub models: Vec<WireModel>,
    /// 线协议：`chat` / `responses`；空串由方言层按默认落档。
    pub wire_api: Option<String>,
    /// 方言专属协议枚举（如 qoder `protocol` / copilot `type`）。
    pub protocol: Option<String>,
    /// 自定义请求头（透传给支持 headers 的方言）。
    pub headers: std::collections::BTreeMap<String, String>,
    /// 用量查询脚本元数据。
    pub usage_script: Option<UsageScript>,
    /// 推理强度（Copilot `reasoningEffort` 等启动式档位，不落盘到 providers.json）。
    pub reasoning_effort: Option<String>,
    /// 方言专属额外字段（原样透传，键名按方言白名单校验）。
    pub extra: std::collections::BTreeMap<String, serde_json::Value>,
}

/// 目录环境变量取值闭包（生产传 `std::env::var_os`，测试传固定 map）。
pub type EnvLookup = dyn Fn(&str) -> Option<String>;

/// 解析客户端配置目录：环境变量优先（非空），否则 `home.join(fallback_rel)`。
pub fn resolve_dir(
    spec: &DialectSpec,
    home: &Path,
    env: &EnvLookup,
) -> Result<PathBuf, DialectError> {
    for var in spec.env_vars {
        if let Some(value) = env(var) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Ok(PathBuf::from(trimmed));
            }
        }
    }
    Ok(home.join(PathBuf::from_iter(spec.fallback_rel.iter().copied())))
}

/// 解析单个配置文件绝对路径。
pub fn resolve_file(
    spec: &DialectSpec,
    file: &DialectFile,
    home: &Path,
    env: &EnvLookup,
) -> Result<PathBuf, DialectError> {
    Ok(resolve_dir(spec, home, env)?.join(PathBuf::from_iter(file.rel.iter().copied())))
}

pub(crate) const CLAUDE: DialectFile = DialectFile {
    rel: &[".claude", "settings.json"],
    format: DocFormat::Json,
    managed_block: "env",
    role: FileRole::Main,
};
const CLAUDE_MCP: DialectFile = DialectFile {
    rel: &[".claude.json"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::ReadOnly,
};

pub(crate) const CODEX_CONFIG: DialectFile = DialectFile {
    rel: &[".codex", "config.toml"],
    format: DocFormat::Toml,
    managed_block: "model_providers.<id>",
    role: FileRole::Main,
};
pub(crate) const CODEX_AUTH: DialectFile = DialectFile {
    rel: &[".codex", "auth.json"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::ReadOnly,
};
pub(crate) const CODEX_CATALOG: DialectFile = DialectFile {
    rel: &[".codex", "cc-switch-model-catalog.json"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::Extra,
};

pub(crate) const GEMINI_ENV: DialectFile = DialectFile {
    rel: &[".gemini", ".env"],
    format: DocFormat::DotEnv,
    managed_block: "buddy-switch",
    role: FileRole::Main,
};
pub(crate) const GEMINI_SETTINGS: DialectFile = DialectFile {
    rel: &[".gemini", "settings.json"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::Extra,
};

pub(crate) const PI_MODELS: DialectFile = DialectFile {
    rel: &[".pi", "agent", "models.json"],
    format: DocFormat::Json,
    managed_block: "providers",
    role: FileRole::Main,
};
pub(crate) const PI_SETTINGS: DialectFile = DialectFile {
    rel: &[".pi", "agent", "settings.json"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::Extra,
};
pub(crate) const PI_AUTH: DialectFile = DialectFile {
    rel: &[".pi", "agent", "auth.json"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::ReadOnly,
};

pub(crate) const MCODE_CONFIG: DialectFile = DialectFile {
    rel: &[".minimax", "config.yaml"],
    format: DocFormat::Yaml,
    managed_block: "custom_provider",
    role: FileRole::Main,
};

pub(crate) const KIMI_CONFIG: DialectFile = DialectFile {
    rel: &[".kimi-code", "config.toml"],
    format: DocFormat::Toml,
    managed_block: "providers.<id>",
    role: FileRole::Main,
};
pub(crate) const KIMI_CREDENTIAL: DialectFile = DialectFile {
    rel: &["credentials", "kimi-code.json"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::ReadOnly,
};

pub(crate) const DSH_PATCH: DialectFile = DialectFile {
    rel: &[".dsh", "profiles", "<profile>", "cordis.patch.yml"],
    format: DocFormat::Yaml,
    managed_block: "providers",
    role: FileRole::Main,
};
pub(crate) const DSH_CREDENTIALS: DialectFile = DialectFile {
    rel: &[".dsh", ".credentials.yaml"],
    format: DocFormat::Yaml,
    managed_block: "__root__",
    role: FileRole::Extra,
};
pub(crate) const DSH_ENV: DialectFile = DialectFile {
    rel: &[".dsh", ".env"],
    format: DocFormat::DotEnv,
    managed_block: "buddy-switch",
    role: FileRole::Extra,
};

pub(crate) const AGY_CONFIG: DialectFile = DialectFile {
    rel: &[".gemini", "config", "config.json"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::Main,
};
pub(crate) const AGY_CLI_SETTINGS: DialectFile = DialectFile {
    rel: &[".gemini", "antigravity-cli", "settings.json"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::ReadOnly,
};

pub(crate) const OMP_MODELS: DialectFile = DialectFile {
    rel: &[".omp", "agent", "models.yml"],
    format: DocFormat::Yaml,
    managed_block: "providers",
    role: FileRole::Main,
};
pub(crate) const OMP_CONFIG: DialectFile = DialectFile {
    rel: &[".omp", "agent", "config.yml"],
    format: DocFormat::Yaml,
    managed_block: "__root__",
    role: FileRole::Extra,
};
pub(crate) const OMP_MCP: DialectFile = DialectFile {
    rel: &[".omp", "agent", "mcp.json"],
    format: DocFormat::Json,
    managed_block: "mcp",
    role: FileRole::Extra,
};

pub(crate) const COPILOT_PROVIDERS: DialectFile = DialectFile {
    rel: &[".copilot", "providers.json"],
    format: DocFormat::Json,
    managed_block: "providers",
    role: FileRole::Main,
};
pub(crate) const COPILOT_SETTINGS: DialectFile = DialectFile {
    rel: &[".copilot", "settings.json"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::Extra,
};
pub(crate) const COPILOT_MCP: DialectFile = DialectFile {
    rel: &[".copilot", "mcp-config.json"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::Extra,
};

pub(crate) const CODEBUDDY_MODELS: DialectFile = DialectFile {
    rel: &[".codebuddy", "models.json"],
    format: DocFormat::Json,
    managed_block: "models",
    role: FileRole::Main,
};
pub(crate) const CODEBUDDY_SETTINGS: DialectFile = DialectFile {
    rel: &[".codebuddy", "settings.json"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::ReadOnly,
};

pub(crate) const ZCODE_PROVIDER: DialectFile = DialectFile {
    rel: &[".zcode", "v2", "provider_config.json"],
    format: DocFormat::Json,
    managed_block: "provider",
    role: FileRole::Main,
};
pub(crate) const ZCODE_CLI_CONFIG: DialectFile = DialectFile {
    rel: &[".zcode", "cli", "config.json"],
    format: DocFormat::Json,
    managed_block: "mcp",
    role: FileRole::Extra,
};
pub(crate) const ZCODE_DB: DialectFile = DialectFile {
    rel: &[".zcode", "cli", "db", "db.sqlite"],
    format: DocFormat::Json,
    managed_block: "__root__",
    role: FileRole::ReadOnly,
};

pub(crate) const QODER_SETTINGS: DialectFile = DialectFile {
    rel: &["settings.json"],
    format: DocFormat::Json,
    managed_block: "providers",
    role: FileRole::Main,
};

/// COMP-03 全部 13 条客户端方言（顺序与规格 `cc_ids` 一致）。
pub const REGISTRY: &[DialectSpec] = &[
    DialectSpec {
        client_id: "claude",
        display_name: "Claude Code",
        format: DocFormat::Json,
        write_policy: WritePolicy::AdditiveManagedBlock,
        env_vars: &[],
        fallback_rel: &[".claude"],
        files: &[CLAUDE, CLAUDE_MCP],
        notes: "官方 OAuth 凭据保留不吊销；MCP 段独立；settings 顶层 env 托管。",
    },
    DialectSpec {
        client_id: "codex",
        display_name: "Codex",
        format: DocFormat::Toml,
        write_policy: WritePolicy::AdditiveManagedBlock,
        env_vars: &[],
        fallback_rel: &[".codex"],
        files: &[CODEX_CONFIG, CODEX_AUTH, CODEX_CATALOG],
        notes: "config.toml `[model_providers.<id>]` 原位 upsert；auth.json 官方凭据按策略保留/删除；模型目录逐字镜像；reasoning 档位元数据。",
    },
    DialectSpec {
        client_id: "gemini",
        display_name: "Gemini CLI",
        format: DocFormat::DotEnv,
        write_policy: WritePolicy::AdditiveManagedBlock,
        env_vars: &[],
        fallback_rel: &[".gemini"],
        files: &[GEMINI_ENV, GEMINI_SETTINGS],
        notes: ".env 标记块 + settings.json 根级双文件联动；`.env` 块外字节不动。",
    },
    DialectSpec {
        client_id: "pi",
        display_name: "Pi",
        format: DocFormat::Json,
        write_policy: WritePolicy::AccumulateObject,
        env_vars: &["PI_CODING_AGENT_DIR"],
        fallback_rel: &[".pi", "agent"],
        files: &[PI_MODELS, PI_SETTINGS, PI_AUTH],
        notes: "models.json `providers.<id>` 累加；usageScript 与 thinking profile 元数据随 provider 落盘；auth.json 官方凭据不读不写。",
    },
    DialectSpec {
        client_id: "mcode",
        display_name: "MiniMax Code",
        format: DocFormat::Yaml,
        write_policy: WritePolicy::AccumulateObject,
        env_vars: &["MINIMAX_DATA_DIR", "MAVIS_DATA_DIR"],
        fallback_rel: &[".minimax"],
        files: &[MCODE_CONFIG],
        notes: "config.yaml `custom_provider.<id>` 结构化 YAML 合并；先备份后 commit、失败回滚由调用方事务层保证。",
    },
    DialectSpec {
        client_id: "kimi",
        display_name: "Kimi Code",
        format: DocFormat::Toml,
        write_policy: WritePolicy::AdditiveManagedBlock,
        env_vars: &["KIMI_CODE_HOME"],
        fallback_rel: &[".kimi-code"],
        files: &[KIMI_CONFIG, KIMI_CREDENTIAL],
        notes: "config.toml `[providers.<id>]`；`credentials/kimi-code.json` 官方凭据独立保留，快照不覆盖。",
    },
    DialectSpec {
        client_id: "dsh",
        display_name: "DeepSeek Harness",
        format: DocFormat::Yaml,
        write_policy: WritePolicy::AccumulateObject,
        env_vars: &["DSH_HOME"],
        fallback_rel: &[".dsh"],
        files: &[DSH_PATCH, DSH_CREDENTIALS, DSH_ENV],
        notes: "web/desktop/headless/acp 四 profile 补丁序列 + refs + .env 联动；legacy 临时 home 与旧命名条目清理由调用方显式触发。",
    },
    DialectSpec {
        client_id: "agy",
        display_name: "Antigravity",
        format: DocFormat::Json,
        write_policy: WritePolicy::AdditiveRootMerge,
        env_vars: &[],
        fallback_rel: &[".gemini"],
        files: &[AGY_CONFIG, AGY_CLI_SETTINGS],
        notes: "只写 `config/config.json` 顶层 `gateway`/`models`；`antigravity-cli/settings.json` 只读不污染。",
    },
    DialectSpec {
        client_id: "omp",
        display_name: "Oh My Pi",
        format: DocFormat::Yaml,
        write_policy: WritePolicy::AccumulateObject,
        env_vars: &["PI_CONFIG_DIR", "PI_CODING_AGENT_DIR", "OMP_PROFILE", "PI_PROFILE"],
        fallback_rel: &[".omp"],
        files: &[OMP_MODELS, OMP_CONFIG, OMP_MCP],
        notes: "models.yml/models.yaml 优先既有文件；config.yml 默认模型；mcp.json 多文件联动；provider 条目字段对齐 omp v18.12 schema。",
    },
    DialectSpec {
        client_id: "copilot",
        display_name: "GitHub Copilot",
        format: DocFormat::Json,
        write_policy: WritePolicy::AccumulateArray,
        env_vars: &["COPILOT_HOME"],
        fallback_rel: &[".copilot"],
        files: &[COPILOT_PROVIDERS, COPILOT_SETTINGS, COPILOT_MCP],
        notes: "混合语义：官方登录卡启动式不写盘；BYOK 卡累加 providers.json 供应商/模型条目；settings.json 仅模型/env；VSCode chatLanguageModels.json 同步目标由调用方接线。",
    },
    DialectSpec {
        client_id: "codebuddy",
        display_name: "CodeBuddy",
        format: DocFormat::Json,
        write_policy: WritePolicy::AccumulateArray,
        env_vars: &["CODEBUDDY_CONFIG_DIR"],
        fallback_rel: &[".codebuddy"],
        files: &[CODEBUDDY_MODELS, CODEBUDDY_SETTINGS],
        notes: "models.json 严格 JSON（注释/尾逗号整体拒绝）；全局登录独立文件，live 写入跳过；配置目录可 override。",
    },
    DialectSpec {
        client_id: "zcode",
        display_name: "ZCode",
        format: DocFormat::Json,
        write_policy: WritePolicy::AdditiveManagedBlock,
        env_vars: &[],
        fallback_rel: &[".zcode"],
        files: &[ZCODE_PROVIDER, ZCODE_CLI_CONFIG, ZCODE_DB],
        notes: "v2/provider_config.json 个人规则层；cli/config.json 仅 MCP 联动；cli/db/db.sqlite 会话库只读。",
    },
    DialectSpec {
        client_id: "qoder",
        display_name: "Qoder",
        format: DocFormat::Json,
        write_policy: WritePolicy::AccumulateObject,
        env_vars: &["QODER_CONFIG_DIR", "QODERCN_CONFIG_DIR"],
        fallback_rel: &[".qoder"],
        files: &[QODER_SETTINGS],
        notes: "BYOK provider 累加进所选版本 settings.json 的 `providers`；保留用户已有非本仓字段；官方 OAuth 设备登录凭据独立只读导入。",
    },
];

/// 按 client_id 取方言规格；未知 id 返回带码错误。
pub fn spec_for(client_id: &str) -> Result<&'static DialectSpec, DialectError> {
    REGISTRY
        .iter()
        .find(|spec| spec.client_id == client_id)
        .ok_or_else(|| DialectError::invalid(format!("未知的客户端方言：{client_id}")))
}

/// 全部方言规格（测试 / 报告用）。
pub fn all_specs() -> &'static [DialectSpec] {
    REGISTRY
}
