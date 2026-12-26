//! v14 W9：跨 Agent 上游适配注册表 + 通用签到执行器（纯决策 / 解析 + 真实 HTTP 编排）。
//!
//! # 背景
//!
//! 用户原话：「账号需要支持登录所有 agent，都需要支持转 api，能支持签到的就实现签到」。
//! 本模块把既有 6 个账号型 Agent 与图2 的 10 个客户端 Agent（Kimi / ZCode / CodeBuddy /
//! Gemini / Copilot / Pi / Grok Build / MiniMax Code / Antigravity / Oh My Pi）统一成
//! 「可登录账号 + 可转 2API 上游 + （有协议的）可签到」的适配位。
//!
//! # 诚实标注口径（W10 验收 P1）
//!
//! - `api2` 表示该 Agent 具备 2API 上游能力；`api2_status` 区分三态：`ready`（已接通可调度）、
//!   `config`（本地 CLI 配置或显式覆盖可发现 base，未发现前不可调度）、`planned`（合规阻断 / 转发待接线）。
//!   前端不得把 `config` / `planned` 呈现为已接通。
//! - 签到协议口径以 magpie `internal/provider/minimax_checkin.go` 为准；本模块只放决策 /
//!   解析纯逻辑（可单测 mock JSON），真实 HTTP 编排在 `run_minimax_checkin` 内调用
//!   `config::http_request` 完成。
//!
//! # 状态枚举
//!
//! `claimed`（本次签到成功）/ `done`（今日已签）/ `ineligible`（无资格）/
//! `inactive`（当前无可领签到日）/ `auth`（凭据失效，需重新登录）/ `failed`（接口或业务失败）/
//! `unknown`（该 Agent 暂无签到协议）。

use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use md5::{Digest as _, Md5};

use super::config;
use super::upstream_accounts;

/// 单个 Agent 的上游适配元数据（不含任何凭据）。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpstreamProviderMeta {
    /// 插件 id（与前端 agent-plugins.ts 对齐）。
    pub id: String,
    /// 展示名。
    pub name: String,
    /// `account`（既有账号型）/ `client`（图2 客户端型）。
    pub kind: String,
    /// 是否可在账号页登录。
    pub loginable: bool,
    /// 可行登录方式（机器枚举：browser-oauth / device-code / oauth-callback / sms /
    /// manual-credential / local-import / cli-signin）。
    pub login_kinds: Vec<String>,
    /// 是否可转换为 2API 上游（仅指「已接通可调度」；适配位未接线为 false）。
    pub api2: bool,
    /// 2API 真实状态：`ready`（已接通）/ `planned`（适配位，转发待接线）/ `config`（按本地配置或覆盖发现 base）/ None。
    pub api2_status: Option<String>,
    /// 上游协议：openai / anthropic / gemini / mixed。
    pub upstream_protocol: Option<String>,
    /// 上游 base URL；后端按区域覆盖时为 None。
    pub upstream_base: Option<String>,
    /// 是否存在真实可调度签到。
    pub checkin: bool,
    /// 签到真实状态：`ready` / `planned` / None。
    pub checkin_status: Option<String>,
    /// 签到端点（magpie / cc-switch 协议为准）；无签到时为 None。
    pub checkin_endpoint: Option<String>,
    /// 账号作用域。
    pub account_scopes: Vec<String>,
    /// 授权中心能力块（P0 融合）：仅 10 家接入了授权中心的服务赋值，其余为 None（不序列化）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<AgentAuthCapability>,
}

// ---------------------------------------------------------------------------
// 授权中心能力块（spec §2.2；Agent 注册表是唯一服务目录，不建第二张注册表）
// ---------------------------------------------------------------------------

/// 可行登录方式（对应 `UpstreamProviderMeta.login_kinds` 的授权中心子集）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAuthLogin {
    pub device_code: bool,
    pub browser_pkce: bool,
    pub paste_callback: bool,
    pub cli_signin: bool,
    pub snapshot_collect: bool,
    pub manual: bool,
}

/// 多账号 / 默认账号 / 原生槽位种类。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAuthAccounts {
    pub multi: bool,
    #[serde(rename = "default")]
    pub default_account: bool,
    /// `none` | `file-set` | `file-env` | `keychain`。
    pub native_slot: String,
}

/// 切换语义：需关 App / 需重登 / 终端入口。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAuthSwitch {
    pub requires_closed: bool,
    pub re_login: bool,
    pub terminal_entry: bool,
}

/// 额度能力：`windows` | `credits` | `wallet` | `none`。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAuthQuota {
    pub kind: String,
    pub reset_credits: bool,
    pub fast_mode: bool,
}

/// 网关注入位：命名空间 + injector 名（服务端字段，前端不直接使用）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAuthGateway {
    pub ns: String,
    pub injector: String,
}

/// 各平台可用度：`full` | `partial` | `browser-only` | `none`。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAuthPlatforms {
    pub win: String,
    pub macos: String,
    pub linux: String,
    pub headless: String,
}

/// Agent 目录的 `auth` 能力块（授权中心 UI / 状态机 / 网关注入的唯一能力来源）。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAuthCapability {
    /// 授权中心展示顺序（1..=10）。
    pub order: u8,
    /// 展示名词条键（`auth.service.<id>`）。
    pub label_key: String,
    /// 图标引用名（前端图标表键）。
    pub icon_ref: String,
    pub login: AgentAuthLogin,
    /// 凭据持有者：`self`（本应用刷新）| `cli`（CLI 自己持有，本应用只读 / 快照）| `app`（官方 App 持有）。
    pub credential_owner: String,
    /// 过期前提前刷新秒数（0 = 不主动刷新）。
    pub refresh_before_sec: u32,
    pub accounts: AgentAuthAccounts,
    pub switch: AgentAuthSwitch,
    pub quota: AgentAuthQuota,
    pub gateway: Option<AgentAuthGateway>,
    pub platforms: AgentAuthPlatforms,
    /// 额度 adapter 名（`codex` / `copilot` / `xai` / ...；未接线为 None）。
    pub quota_adapter: Option<String>,
}

#[allow(clippy::too_many_arguments)]
fn auth_capability(
    order: u8,
    id: &str,
    login: (bool, bool, bool, bool, bool, bool),
    credential_owner: &str,
    refresh_before_sec: u32,
    (multi, default_account, native_slot): (bool, bool, &str),
    (requires_closed, re_login, terminal_entry): (bool, bool, bool),
    (quota_kind, reset_credits, fast_mode): (&str, bool, bool),
    gateway: Option<(&str, &str)>,
    platforms: (&str, &str, &str, &str),
    quota_adapter: Option<&str>,
) -> AgentAuthCapability {
    AgentAuthCapability {
        order,
        label_key: format!("auth.service.{id}"),
        icon_ref: id.to_string(),
        login: AgentAuthLogin {
            device_code: login.0,
            browser_pkce: login.1,
            paste_callback: login.2,
            cli_signin: login.3,
            snapshot_collect: login.4,
            manual: login.5,
        },
        credential_owner: credential_owner.to_string(),
        refresh_before_sec,
        accounts: AgentAuthAccounts {
            multi,
            default_account,
            native_slot: native_slot.to_string(),
        },
        switch: AgentAuthSwitch {
            requires_closed,
            re_login,
            terminal_entry,
        },
        quota: AgentAuthQuota {
            kind: quota_kind.to_string(),
            reset_credits,
            fast_mode,
        },
        gateway: gateway.map(|(ns, injector)| AgentAuthGateway {
            ns: ns.to_string(),
            injector: injector.to_string(),
        }),
        platforms: AgentAuthPlatforms {
            win: platforms.0.to_string(),
            macos: platforms.1.to_string(),
            linux: platforms.2.to_string(),
            headless: platforms.3.to_string(),
        },
        quota_adapter: quota_adapter.map(str::to_string),
    }
}

/// 2API 上游适配器：鉴权头 / 路径 / 模型 / 错误映射的静态位。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpstreamAdapter {
    pub protocol: String,
    pub base_url: Option<String>,
    /// 鉴权头名：Authorization / x-api-key / x-goog-api-key / Cookie。
    pub auth_header: String,
    /// 鉴权方案前缀：Bearer / Token；无方案时为 None。
    pub auth_scheme: Option<String>,
    /// 已知模型；运行时由上游 `/models` 补全。
    pub models: Vec<String>,
}

/// 签到两步：先 GET 状态，满足条件再 POST 领取。
#[derive(Clone, Debug, PartialEq)]
pub struct CheckinPlan {
    pub status_url: String,
    pub claim_url: Option<String>,
}

/// 签到结果（与前端 `UpstreamCheckinResult` 对齐）。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckinOutcome {
    pub status: String,
    pub message: String,
    pub reward: Option<f64>,
    pub streak: Option<i64>,
}

impl CheckinOutcome {
    pub fn new(status: &str, message: &str, reward: Option<f64>, streak: Option<i64>) -> Self {
        Self {
            status: status.to_string(),
            message: message.to_string(),
            reward,
            streak,
        }
    }

    fn failed(message: impl Into<String>) -> Self {
        Self::new("failed", &message.into(), None, None)
    }
}

/// 注册表（顺序同前端 AGENT_PLUGINS）。
pub fn registry() -> Vec<UpstreamProviderMeta> {
    vec![
        UpstreamProviderMeta {
            id: "workbuddy".into(),
            name: "WorkBuddy".into(),
            kind: "account".into(),
            loginable: true,
            login_kinds: vec!["browser-oauth".into(), "manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("mixed".into()),
            upstream_base: None,
            checkin: true,
            checkin_status: Some("ready".into()),
            checkin_endpoint: None,
            account_scopes: vec!["wb-cn".into(), "wb-global".into()],
            auth: Some(auth_capability(8, "workbuddy", (false, false, false, false, true, false), "app", 0, (true, false, "file-set"), (true, true, false), ("credits", false, false), None, ("full", "full", "partial", "none"), Some("workbuddy"))),
        },
        UpstreamProviderMeta {
            id: "trae".into(),
            name: "Trae".into(),
            kind: "account".into(),
            loginable: true,
            login_kinds: vec!["browser-oauth".into(), "manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("mixed".into()),
            upstream_base: None,
            checkin: true,
            checkin_status: Some("ready".into()),
            checkin_endpoint: Some("https://api.trae.cn/trae/api/v2/ug/checkin_credits".into()),
            account_scopes: vec!["trae-cn".into(), "trae-global".into()],
            auth: None,
        },
        UpstreamProviderMeta {
            id: "qoder".into(),
            name: "Qoder".into(),
            kind: "account".into(),
            loginable: true,
            login_kinds: vec!["device-code".into(), "manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("mixed".into()),
            upstream_base: None,
            checkin: true,
            checkin_status: Some("ready".into()),
            checkin_endpoint: Some("https://openapi.qoder.com.cn/sash/api/v1/me/campaigns".into()),
            account_scopes: vec!["qoder-cn".into(), "qoder-global".into()],
            auth: Some(auth_capability(10, "qoder", (false, true, false, false, true, false), "self", 0, (true, true, "file-set"), (true, true, false), ("windows", false, false), None, ("full", "full", "partial", "browser-only"), Some("qoder"))),
        },
        UpstreamProviderMeta {
            id: "doubao".into(),
            name: "豆包".into(),
            kind: "account".into(),
            loginable: true,
            login_kinds: vec!["browser-oauth".into(), "manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: None,
            checkin: true,
            checkin_status: Some("ready".into()),
            checkin_endpoint: None,
            account_scopes: vec!["doubao-cn".into()],
            auth: None,
        },
        UpstreamProviderMeta {
            id: "loomy".into(),
            name: "Loomy".into(),
            kind: "account".into(),
            loginable: true,
            login_kinds: vec!["sms".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["loomy-cn".into()],
            auth: None,
        },
        UpstreamProviderMeta {
            id: "raccoon".into(),
            name: "小浣熊".into(),
            kind: "account".into(),
            loginable: true,
            login_kinds: vec!["oauth-callback".into(), "manual-credential".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["raccoon-cn".into()],
            auth: None,
        },
        UpstreamProviderMeta {
            id: "kimi".into(),
            name: "Kimi".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: Some("https://api.moonshot.cn/v1".into()),
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["kimi-cn".into()],
            auth: Some(auth_capability(5, "kimi", (true, false, false, false, false, false), "cli", 60, (true, false, "file-set"), (false, true, false), ("windows", false, false), None, ("full", "full", "partial", "none"), Some("kimi"))),
        },
        UpstreamProviderMeta {
            id: "zcode".into(),
            name: "ZCode".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["local-import".into(), "manual-credential".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("anthropic".into()),
            upstream_base: Some("https://api.z.ai/api/anthropic".into()),
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["zcode-cn".into()],
            auth: None,
        },
        // 证据（magpie `internal/agent/codebuddy.go:6-52`）：
        // CodeBuddy Code CLI / IDE 从 `~/.codebuddy/models.json`（或
        // `$CODEBUDDY_CONFIG_DIR/models.json`）读取用户自有模型，按条目 `url` 发请求、
        // `Authorization: Bearer apiKey`；不需要 CodeBuddy 订阅登录（订阅走 WorkBuddy 中继、
        // 已由 workbuddy 来源覆盖）。models.json 里的 url 由用户自定义，没有公开固定中继 base，
        // 故状态为 `config`：adapter 按本地配置 / 显式覆盖发现 base，未发现时不带 base。
        UpstreamProviderMeta {
            id: "codebuddy".into(),
            name: "CodeBuddy".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["cli-signin".into(), "manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("config".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["codebuddy-cn".into()],
            auth: Some(auth_capability(9, "codebuddy", (false, false, false, true, true, false), "app", 0, (true, false, "file-set"), (true, true, false), ("credits", false, false), None, ("full", "full", "partial", "none"), Some("codebuddy"))),
        },
        UpstreamProviderMeta {
            id: "gemini".into(),
            name: "Gemini".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["local-import".into(), "manual-credential".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("gemini".into()),
            upstream_base: Some("https://generativelanguage.googleapis.com/v1beta".into()),
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["gemini-cn".into()],
            auth: None,
        },
        UpstreamProviderMeta {
            id: "copilot".into(),
            name: "GitHub Copilot".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["device-code".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: Some("https://api.githubcopilot.com".into()),
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["copilot-cn".into()],
            auth: Some(auth_capability(3, "copilot", (true, false, false, false, false, false), "self", 60, (true, true, "none"), (false, true, false), ("windows", false, false), Some(("copilot", "copilot")), ("full", "full", "partial", "browser-only"), Some("copilot"))),
        },
        UpstreamProviderMeta {
            id: "pi".into(),
            name: "Pi".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["local-import".into(), "manual-credential".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: Some("https://chatgpt.com/backend-api/codex".into()),
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["pi-cn".into()],
            auth: None,
        },
        // 证据（magpie `internal/provider/grok.go:1-17`、`internal/agent/grok.go:3-9,60-69`）：
        // Grok 内置订阅已退役，登录 / 模型 / 请求签名与用量归外部插件
        // `@magpie-community/opencode-grok-auth`（参考源码未含插件实现）；遗留代码只读
        // `~/.grok/auth.json`（`key/email/expires_at`），本仓不读共享登录态。Grok Build 用户
        // 自有模型写在 `~/.grok/config.toml`（或 `$GROK_HOME/config.toml`）的 `[model."<id>"]`，
        // 字段 `base_url` / `api_key` / `api_backend`；只有自带非空 `api_key` 的条目才参与发现，
        // `api_backend = "chat_completions"` → openai、`messages` → anthropic，`responses`
        // 中继暂不支持、显式跳过。没有公开固定中继 base，状态 `config`。
        UpstreamProviderMeta {
            id: "grokbuild".into(),
            name: "Grok Build".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["cli-signin".into(), "local-import".into(), "manual-credential".into()],
            api2: true,
            api2_status: Some("config".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["grokbuild-cn".into()],
            auth: Some(auth_capability(4, "grokbuild", (true, false, false, false, false, false), "self", 60, (true, true, "none"), (false, true, false), ("windows", false, false), Some(("grokbuild", "xai_oauth")), ("full", "full", "partial", "browser-only"), Some("xai"))),
        },
        UpstreamProviderMeta {
            id: "mcode".into(),
            name: "MiniMax Code".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: Some("https://api.minimaxi.com/v1".into()),
            checkin: true,
            checkin_status: Some("ready".into()),
            checkin_endpoint: Some("https://agent.minimax.cn/minimax-cloud/api/v1/signin".into()),
            account_scopes: vec!["mcode-cn".into()],
            auth: None,
        },
        // 证据（magpie `internal/provider/google.go:84-112, 525, 1650-1730`）：
        // Antigravity 走 Google OAuth 客户端（scope `cloud-platform/cclog/experimentsandconfigs`，
        // refresh_token grant）+ 私有 `/v1internal:<method>` RPC（`cloudcode-pa.googleapis.com`
        // 生产 / `daily-cloudcode-pa.googleapis.com` 加载），请求体还要带 project / userAgent /
        // requestType / requestId / sessionId 信封。`google.go:108-112` 的 `AntigravityRisk` 明示
        // Google 会封禁在第三方 Agent 中使用 Antigravity 的账号，且本仓合规红线 G14
        // （社区插件模拟客户端封号下架先例）禁止模拟客户端类 provider。
        // 替代：用公开 `gemini` 来源 + 用户自己的 Gemini API Key；或 agy CLI 作客户端。
        UpstreamProviderMeta {
            id: "agy".into(),
            name: "Antigravity".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["oauth-callback".into(), "local-import".into()],
            api2: false,
            api2_status: Some("planned".into()),
            upstream_protocol: Some("mixed".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["agy-cn".into()],
            auth: Some(auth_capability(7, "agy", (false, true, true, true, false, false), "cli", 0, (true, false, "keychain"), (true, true, false), ("windows", false, false), None, ("full", "full", "partial", "none"), Some("agy"))),
        },
        // 证据（magpie `internal/agent/omp.go:1-10`、`internal/agent/pi_protocol.go:23-34`、
        // `internal/agent/omp_test.go:30-52`）：omp（Pi 的 fork）无自有订阅凭据 / 固定中继，
        // 供应商由用户写在 `models.yml`（`$PI_CODING_AGENT_DIR` 绝对路径；否则 profile 目录；
        // 否则 `$PI_CONFIG_DIR` / `~/.omp` 下 `agent/models.yml`，兼容旧 `models.json`）。
        // provider 字段 `baseUrl` / `api` / `apiKey` / `models`；`auth: none` 为 magpie 注入的
        // keyless 回环，跳过；缺 apiKey / baseUrl 跳过；`openai-responses` 中继暂不支持、显式跳过。
        // `api` 映射：openai-completions / openai-chat → openai，anthropic-messages → anthropic，
        // google-generative-ai → gemini。状态 `config`：未发现 base 时不带 base。
        UpstreamProviderMeta {
            id: "omp".into(),
            name: "Oh My Pi".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["manual-credential".into(), "local-import".into()],
            api2: true,
            api2_status: Some("config".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["omp-cn".into()],
            auth: None,
        },
        // ── 授权中心 P0 新增的 3 家授权服务（cc-switch 授权中心 10 家中的 3 家）──
        // 证据：cc-switch `proxy/providers/claude_auth.rs`。凭据归 Claude Code CLI 所有，本应用只
        // 存登录快照（不刷新，过期即 needsRelogin），切换时写回默认槽；终端入口是官方登录入口。
        UpstreamProviderMeta {
            id: "claude".into(),
            name: "Claude".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["cli-signin".into(), "local-import".into(), "manual-credential".into()],
            api2: false,
            api2_status: Some("planned".into()),
            upstream_protocol: Some("anthropic".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["claude-cn".into()],
            auth: Some(auth_capability(1, "claude", (false, false, true, true, true, false), "cli", 0, (true, false, "file-set"), (false, true, true), ("windows", false, false), None, ("full", "full", "partial", "none"), Some("claude"))),
        },
        // 证据：cc-switch `proxy/providers/codex_oauth_auth.rs`。本应用自持 OAuth（refresh + 注入网关
        // `codex` 命名空间）；登录支持 device / browser PKCE / 粘贴回调三条路。
        // 波次九：`api2_status` 升为 `ready`——网关统一入口已能按 `codex/<model>` 选 Codex OAuth 账号、
        // 注入 Bearer + JWT `chatgpt-account-id` 并走 `/responses`（原条目即按此接入，仅状态仍是 planned）。
        // `account_scopes` 追加 `codex` 命名空间（`codex-cn` 保持首位 ⇒ 既有默认作用域与账本零迁移）。
        UpstreamProviderMeta {
            id: "codex".into(),
            name: "Codex".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["browser-oauth".into(), "device-code".into(), "oauth-callback".into(), "manual-credential".into()],
            api2: true,
            api2_status: Some("ready".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: Some("https://chatgpt.com/backend-api/codex".into()),
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["codex-cn".into(), "codex".into()],
            auth: Some(auth_capability(2, "codex", (true, true, true, false, false, false), "self", 60, (true, true, "none"), (false, true, false), ("windows", true, true), Some(("codex", "codex_oauth")), ("full", "full", "partial", "browser-only"), Some("codex"))),
        },
        // 证据：cc-switch `proxy/providers/dsh_auth.rs`。DSH 无 OAuth：读 CLI 登录后显式收录（snapshot），
        // 不刷新、不入网关。
        UpstreamProviderMeta {
            id: "dsh".into(),
            name: "DSH".into(),
            kind: "client".into(),
            loginable: true,
            login_kinds: vec!["cli-signin".into(), "local-import".into(), "manual-credential".into()],
            api2: false,
            api2_status: Some("planned".into()),
            upstream_protocol: Some("openai".into()),
            upstream_base: None,
            checkin: false,
            checkin_status: Some("planned".into()),
            checkin_endpoint: None,
            account_scopes: vec!["dsh-cn".into()],
            auth: Some(auth_capability(6, "dsh", (false, true, true, true, true, true), "app", 0, (false, false, "file-set"), (false, true, false), ("wallet", false, false), None, ("full", "full", "partial", "none"), Some("dsh"))),
        },
    ]
}

/// 按 id 取注册表元数据。
pub fn provider(id: &str) -> Option<UpstreamProviderMeta> {
    registry().into_iter().find(|p| p.id == id)
}

/// 本地配置发现上下文（注入用；生产由 [`adapter_for`] 从真实 env / home 构造，测试可临时目录注入）。
#[derive(Default, Clone)]
struct DiscoveryCtx {
    home: PathBuf,
    env: HashMap<String, String>,
    overrides: Value,
}

/// 发现结果：协议 / base（None = 未发现）/ 模型 id 列表。
struct Discovered {
    protocol: String,
    base_url: Option<String>,
    models: Vec<String>,
}

fn env_get<'a>(env: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    env.get(key)
        .map(String::as_str)
        .filter(|v| !v.trim().is_empty())
}

fn nonempty(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.trim().is_empty())
}

/// 剥掉 OpenAI / Anthropic / Responses 路径后缀，返回干净的 base。
fn normalize_base(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let base = trimmed
        .strip_suffix("/chat/completions")
        .or_else(|| trimmed.strip_suffix("/responses"))
        .or_else(|| trimmed.strip_suffix("/messages"))
        .unwrap_or(trimmed);
    Some(base.to_string())
}

/// 显式覆盖（优先级最高）：环境变量 > `upstream_adapters.json`。
/// 返回 `(base, protocol, models)`；`protocol` 缺省为 None（由调用方回落默认协议）。
fn override_entry(id: &str, ctx: &DiscoveryCtx) -> Option<(String, Option<String>, Vec<String>)> {
    let upper = id.to_uppercase();
    let base_env = env_get(&ctx.env, &format!("BUDDY_SWITCH_UPSTREAM_{upper}_BASE_URL"));
    let proto_env = env_get(&ctx.env, &format!("BUDDY_SWITCH_UPSTREAM_{upper}_PROTOCOL"));
    let file_obj = ctx.overrides.get(id).and_then(Value::as_object);
    let base_file = file_obj
        .and_then(|o| o.get("baseUrl"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let proto_file = file_obj
        .and_then(|o| o.get("protocol"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let models_file = file_obj
        .and_then(|o| o.get("models"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|m| m.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let base = base_env.map(str::to_string).or(base_file)?;
    let protocol = proto_env.map(str::to_string).or(proto_file);
    Some((base, protocol, models_file))
}

/// CodeBuddy：`$CODEBUDDY_CONFIG_DIR/models.json` 或 `~/.codebuddy/models.json`。
/// 条目需同时有非空 `id` / `url` / `apiKey`；协议 openai Bearer。
fn discover_codebuddy(ctx: &DiscoveryCtx) -> Option<Discovered> {
    let path = match env_get(&ctx.env, "CODEBUDDY_CONFIG_DIR") {
        Some(dir) => PathBuf::from(dir).join("models.json"),
        None => ctx.home.join(".codebuddy").join("models.json"),
    };
    let text = std::fs::read_to_string(&path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let models = value.get("models").and_then(Value::as_array)?;
    let mut ids = Vec::new();
    let mut base: Option<String> = None;
    for entry in models {
        let Some(id) = nonempty(entry.get("id").and_then(|v| v.as_str())) else {
            continue;
        };
        let Some(url) = nonempty(entry.get("url").and_then(|v| v.as_str())) else {
            continue;
        };
        // 门槛：必须自带非空 apiKey（与本地 CLI 导入口径一致）；仅用于判定，不入库、不回显。
        if nonempty(entry.get("apiKey").and_then(|v| v.as_str())).is_none() {
            continue;
        }
        let Some(discovered_base) = normalize_base(url) else {
            continue;
        };
        if base.is_none() {
            base = Some(discovered_base);
        }
        ids.push(id.to_string());
    }
    Some(Discovered {
        protocol: "openai".into(),
        base_url: base,
        models: ids,
    })
}

/// Grok Build：`$GROK_HOME/config.toml` 或 `~/.grok/config.toml` 的 `[model."<id>"]`。
/// 只取 `base_url` + 自带非空 `api_key` 的条目；`responses` 后端中继暂不支持，显式跳过。
fn discover_grokbuild(ctx: &DiscoveryCtx) -> Option<Discovered> {
    let path = match env_get(&ctx.env, "GROK_HOME") {
        Some(dir) => PathBuf::from(dir).join("config.toml"),
        None => ctx.home.join(".grok").join("config.toml"),
    };
    let text = std::fs::read_to_string(&path).ok()?;
    let doc = text.parse::<toml_edit::DocumentMut>().ok()?;
    let Some(model_table) = doc.get("model").and_then(|m| m.as_table()) else {
        return Some(Discovered {
            protocol: "openai".into(),
            base_url: None,
            models: Vec::new(),
        });
    };
    let mut ids = Vec::new();
    let mut first: Option<(String, String)> = None;
    for (name, entry) in model_table.iter() {
        let backend = entry
            .get("api_backend")
            .and_then(|v| v.as_str())
            .unwrap_or("chat_completions");
        let proto = match backend {
            "chat_completions" => "openai",
            "messages" => "anthropic",
            // openai-responses / responses：中继暂不支持，显式跳过，不冒充支持。
            "responses" | "openai-responses" => continue,
            _ => continue,
        };
        let Some(base_url) = nonempty(entry.get("base_url").and_then(|v| v.as_str())) else {
            continue;
        };
        // 只接受自带非空 api_key 的条目；绝不读 ~/.grok/auth.json。
        if nonempty(entry.get("api_key").and_then(|v| v.as_str())).is_none() {
            continue;
        }
        let Some(base) = normalize_base(base_url) else {
            continue;
        };
        let model_id = entry
            .get("model")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| name.trim_matches('"').to_string());
        ids.push(model_id);
        if first.is_none() {
            first = Some((base, proto.into()));
        }
    }
    let (base_url, protocol) = first?;
    Some(Discovered {
        protocol,
        base_url: Some(base_url),
        models: ids,
    })
}

/// omp 配置目录：对齐 magpie `internal/agent/omp.go` 的 profile / 绝对路径 / root 回落口径。
fn omp_agent_dir(ctx: &DiscoveryCtx) -> PathBuf {
    if let Some(dir) = env_get(&ctx.env, "PI_CODING_AGENT_DIR") {
        let p = PathBuf::from(dir);
        if p.is_absolute() {
            return p;
        }
    }
    let root = match env_get(&ctx.env, "PI_CONFIG_DIR") {
        Some(d) => ctx.home.join(d),
        None => ctx.home.join(".omp"),
    };
    if let Some(profile) = env_get(&ctx.env, "OMP_PROFILE").or_else(|| env_get(&ctx.env, "PI_PROFILE")) {
        if !profile.is_empty() && profile != "default" {
            return root.join("profiles").join(profile).join("agent");
        }
    }
    root.join("agent")
}

/// omp provider `api` → 线协议；`responses` 中继暂不支持，返回 None 跳过。
fn omp_protocol(api: &str) -> Option<&'static str> {
    match api {
        "openai-completions" | "openai-chat" | "chat_completions" | "openai" => Some("openai"),
        "anthropic-messages" | "anthropic" | "messages" | "claude" => Some("anthropic"),
        "google-generative-ai" | "gemini" | "google" => Some("gemini"),
        "openai-responses" | "responses" => None,
        "" => Some("openai"),
        _ => None,
    }
}

/// omp：`models.yml`（兼容旧 `models.json`）的 `providers.<name>`；跳过 `auth: none` / 缺 key / 缺 base。
fn discover_omp(ctx: &DiscoveryCtx) -> Option<Discovered> {
    let agent_dir = omp_agent_dir(ctx);
    let yml = agent_dir.join("models.yml");
    let json = agent_dir.join("models.json");
    let text = std::fs::read_to_string(&yml)
        .or_else(|_| std::fs::read_to_string(&json))
        .ok()?;
    let value: Value = serde_yaml::from_str(&text)
        .or_else(|_| serde_json::from_str(&text))
        .ok()?;
    let providers = value.get("providers").and_then(Value::as_object)?;
    let mut ids = Vec::new();
    let mut first: Option<(String, String)> = None;
    for (pname, provider) in providers {
        let auth = provider.get("auth").and_then(|v| v.as_str()).unwrap_or("");
        if auth == "none" {
            // magpie 注入的 keyless 回环，跳过。
            continue;
        }
        let Some(base_url) = nonempty(provider.get("baseUrl").and_then(|v| v.as_str())) else {
            continue;
        };
        if nonempty(provider.get("apiKey").and_then(|v| v.as_str())).is_none() {
            continue;
        }
        let api = provider.get("api").and_then(|v| v.as_str()).unwrap_or("");
        let Some(proto) = omp_protocol(api) else {
            continue;
        };
        let Some(base) = normalize_base(base_url) else {
            continue;
        };
        if let Some(models) = provider.get("models").and_then(|v| v.as_array()) {
            for model in models {
                let model_id = nonempty(model.get("id").and_then(|v| v.as_str()))
                    .or_else(|| nonempty(model.get("name").and_then(|v| v.as_str())));
                if let Some(model_id) = model_id {
                    ids.push(model_id.to_string());
                }
            }
        }
        if ids.is_empty() {
            ids.push(pname.to_string());
        }
        if first.is_none() {
            first = Some((base, proto.into()));
        }
    }
    let (base_url, protocol) = first?;
    Some(Discovered {
        protocol,
        base_url: Some(base_url),
        models: ids,
    })
}

/// 读取 `upstream_adapters.json` 显式覆盖（损坏 / 缺失一律回落 Null，不 panic、不回显 key）。
fn read_override_file() -> Value {
    let path = config::store_dir().join("upstream_adapters.json");
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null)
}

/// 按注入上下文解析适配器（纯决策，便于单测隔离）。
fn adapter_for_inner(id: &str, ctx: &DiscoveryCtx) -> Option<UpstreamAdapter> {
    let meta = provider(id)?;
    match id {
        "gemini" => Some(UpstreamAdapter {
            protocol: "gemini".into(),
            base_url: meta.upstream_base,
            auth_header: "x-goog-api-key".into(),
            auth_scheme: None,
            models: Vec::new(),
        }),
        // agy：合规阻断，不发现 base；鉴权头登记 Bearer，base 留 None —— 见 [`planned_evidence`]。
        "agy" => Some(UpstreamAdapter {
            protocol: meta
                .upstream_protocol
                .clone()
                .unwrap_or_else(|| "mixed".into()),
            base_url: None,
            auth_header: "Authorization".into(),
            auth_scheme: Some("Bearer".into()),
            models: Vec::new(),
        }),
        "codebuddy" | "grokbuild" | "omp" => {
            let discovered = override_entry(id, ctx)
                .map(|(base, proto, models)| Discovered {
                    protocol: match proto.as_deref() {
                        Some("anthropic") | Some("gemini") | Some("openai") => proto.unwrap(),
                        _ => "openai".into(),
                    },
                    base_url: normalize_base(&base),
                    models,
                })
                .or_else(|| match id {
                    "codebuddy" => discover_codebuddy(ctx),
                    "grokbuild" => discover_grokbuild(ctx),
                    "omp" => discover_omp(ctx),
                    _ => None,
                });
            let (protocol, base_url, models) = match discovered {
                Some(d) => (d.protocol, d.base_url, d.models),
                None => (
                    meta
                        .upstream_protocol
                        .clone()
                        .unwrap_or_else(|| "openai".into()),
                    None,
                    Vec::new(),
                ),
            };
            Some(UpstreamAdapter {
                protocol,
                base_url,
                auth_header: "Authorization".into(),
                auth_scheme: Some("Bearer".into()),
                models,
            })
        }
        // codex：ChatGPT Codex 后端固定 base（网关拼 `/responses` + Bearer + JWT
        // `chatgpt-account-id`）。允许 env `BUDDY_SWITCH_UPSTREAM_CODEX_BASE_URL` /
        // `upstream_adapters.json` 覆盖 base（本地 mock / 自建反代离线验证），未覆盖时回落内置 base；
        // 协议固定 openai（实际线协议是 Responses）。
        "codex" => {
            let protocol = meta
                .upstream_protocol
                .clone()
                .unwrap_or_else(|| "openai".into());
            let (base_url, models) = match override_entry(id, ctx) {
                Some((base, _proto, models)) => (normalize_base(&base), models),
                None => (meta.upstream_base, Vec::new()),
            };
            Some(UpstreamAdapter {
                protocol,
                base_url,
                auth_header: "Authorization".into(),
                auth_scheme: Some("Bearer".into()),
                models,
            })
        }
        _ => Some(UpstreamAdapter {
            protocol: meta
                .upstream_protocol
                .clone()
                .unwrap_or_else(|| "openai".into()),
            base_url: meta.upstream_base,
            auth_header: "Authorization".into(),
            auth_scheme: Some("Bearer".into()),
            models: Vec::new(),
        }),
    }
}

/// 2API 适配器：按 provider 给出鉴权头 / 方案 / base / 协议。
pub fn adapter_for(id: &str) -> Option<UpstreamAdapter> {
    let ctx = DiscoveryCtx {
        home: config::home_dir(),
        env: std::env::vars().collect(),
        overrides: read_override_file(),
    };
    adapter_for_inner(id, &ctx)
}

/// 未接通（`planned` / 合规阻断）适配位保持不接入的证据与原因；已接通或 `config` 位返回 `None`。
///
/// 证据取自本机 magpie 参考源码 `internal/agent/` 与 `internal/provider/`；不编造公开固定 base。
pub fn planned_evidence(id: &str) -> Option<&'static str> {
    match id {
        "agy" => Some(
            "magpie internal/provider/google.go:84-112,525,1650-1730：Antigravity 走 Google OAuth 客户端（refresh_token grant + cloud-platform/cclog/experimentsandconfigs scopes）与私有 /v1internal: RPC（cloudcode-pa / daily-cloudcode-pa.googleapis.com），请求体需 project/userAgent/requestType/requestId/sessionId 信封；google.go:108-112 AntigravityRisk 明示 Google 会封禁在第三方 Agent 中使用 Antigravity 的账号，且触本仓合规红线 G14（模拟客户端封号下架先例）。替代：用公开 gemini 来源 + 用户自有 API Key，或 agy CLI 作客户端。",
        ),
        _ => None,
    }
}

/// `config` 位的本地配置发现规则 + magpie 源码证据 + 支持协议；未发现 base 时不应被当作可直接连。
pub fn config_evidence(id: &str) -> Option<&'static str> {
    match id {
        "codebuddy" => Some(
            "magpie internal/agent/codebuddy.go:6-52：CodeBuddy CLI/IDE 从 $CODEBUDDY_CONFIG_DIR/models.json 或 ~/.codebuddy/models.json 读取用户自有模型（id/name/vendor/apiKey/url），按 url 发请求、Authorization: Bearer apiKey，无需 CodeBuddy 订阅登录。本仓发现口径：条目需同时有非空 id/url/apiKey，base 剥 /chat/completions 后缀，协议 openai；models.json 的 url 由用户自定义，无公开固定中继 base。未在本地配置或 upstream_adapters.json / 环境变量给出 base 时，adapter 不带 base、不可直接连。",
        ),
        "grokbuild" => Some(
            "magpie internal/provider/grok.go:1-17（内置订阅已退役，登录/模型/签名/用量归外部插件 @magpie-community/opencode-grok-auth，参考源码未含插件）、internal/agent/grok.go:3-9,60-69（[model.\"<id>\"] 表字段 model/name/base_url/api_key/api_backend）。本仓发现口径：只取自带非空 api_key + base_url 的条目（绝不读 ~/.grok/auth.json）；api_backend=chat_completions → openai、messages → anthropic；responses/openai-responses 中继暂不支持、显式跳过。无公开固定中继 base。",
        ),
        "omp" => Some(
            "magpie internal/agent/omp.go:1-10、internal/agent/pi_protocol.go:23-34、internal/agent/omp_test.go:30-52：omp（Pi fork）无自有订阅凭据/固定中继，provider 由用户写在 models.yml（PI_CODING_AGENT_DIR 绝对路径；否则 profile 目录；否则 $PI_CONFIG_DIR / ~/.omp 下 agent/models.yml，兼容旧 models.json）。本仓发现口径：跳过 auth:none 的 magpie keyless 回环、缺 apiKey、缺 baseUrl；api 映射 openai-completions/openai-chat → openai、anthropic-messages → anthropic、google-generative-ai → gemini；openai-responses/responses 中继暂不支持、显式跳过。",
        ),
        _ => None,
    }
}

/// `config` / `planned` 适配位的可执行替代路径（与证据函数配套，供管理面/前端直接展示）。
pub fn alternative_for(id: &str) -> Option<&'static str> {
    match id {
        "codebuddy" => Some(
            "在 ~/.codebuddy/models.json（或 $CODEBUDDY_CONFIG_DIR/models.json）配置带 url + apiKey 的模型，或写入 upstream_adapters.json / 设置 BUDDY_SWITCH_UPSTREAM_CODEBUDDY_BASE_URL；也可用 workbuddy 来源承接 CodeBuddy 自有模型。",
        ),
        "grokbuild" => Some(
            "在 ~/.grok/config.toml（或 $GROK_HOME/config.toml）的 [model.\"<id>\"] 写 base_url + 自带 api_key + api_backend=chat_completions/messages；或写入 upstream_adapters.json / 设置 BUDDY_SWITCH_UPSTREAM_GROKBUILD_BASE_URL。",
        ),
        "agy" => Some(
            "改用公开 gemini 来源 + 用户自己的 Gemini API Key；或运行官方 agy CLI 作为客户端。",
        ),
        "omp" => Some(
            "在 omp 的 models.yml provider 配 baseUrl + apiKey + api（openai-completions/anthropic-messages/google-generative-ai）；或写入 upstream_adapters.json / 设置 BUDDY_SWITCH_UPSTREAM_OMP_BASE_URL。",
        ),
        _ => None,
    }
}

/// 签到计划：状态端点 + 领取端点。
pub fn checkin_plan(id: &str) -> Option<CheckinPlan> {
    let meta = provider(id)?;
    if !meta.checkin {
        return None;
    }
    let base = meta.checkin_endpoint?;
    Some(CheckinPlan {
        status_url: format!("{base}/status"),
        claim_url: Some(format!("{base}/claim")),
    })
}

/* ------------------------------------------------------------------ */
/* MiniMax Code 签到协议（对齐 magpie `minimax_checkin.go`）             */
/* ------------------------------------------------------------------ */

/// 页面签名密钥（magpie 常量；MiniMax 当前不校验签名，仍按页面口径带上）。
const MM_SIGN_SECRET: &str = "I*7Cf%WZ#S&%1RlZJ&C2";

/// 面板日状态：1 未开始 / 2 可领取 / 3 已领取 / 4 已关闭。
const MM_DAY_CLAIMED: i64 = 3;
const MM_DAY_DISABLED: i64 = 4;

fn mm_headers(token: &str, body: &str) -> HashMap<String, String> {
    let ts = chrono::Utc::now().timestamp().to_string();
    let mut hasher = Md5::new();
    hasher.update(format!("{}{}{}", ts, MM_SIGN_SECRET, body).as_bytes());
    let signature = format!("{:x}", hasher.finalize());
    let mut headers = HashMap::new();
    headers.insert("Accept".into(), "application/json".into());
    headers.insert("Authorization".into(), format!("Bearer {token}"));
    headers.insert("x-timestamp".into(), ts);
    headers.insert("x-signature".into(), signature);
    headers
}

fn mm_base_code(value: &Value) -> Option<(i64, String)> {
    let base = value.get("base_resp")?;
    let code = base.get("status_code").and_then(|v| v.as_i64())?;
    let msg = base.get("status_msg").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    Some((code, msg))
}

/// 401 / 403（或登录头过期）判为凭据失效。
fn mm_is_auth_envelope(value: &Value) -> bool {
    matches!(value.get("code").and_then(|v| v.as_u64()), Some(401) | Some(403))
}

/// 解析 MiniMax `/status` 响应（纯 JSON 决策，可单测）。
pub fn parse_minimax_status(value: &Value) -> CheckinOutcome {
    if mm_is_auth_envelope(value) {
        return CheckinOutcome::new("auth", "登录凭据已失效，请重新登录", None, None);
    }
    if let Some((code, msg)) = mm_base_code(value) {
        if code != 0 {
            return CheckinOutcome::failed(format!("code {code}: {msg}"));
        }
    }
    let days = value
        .get("data")
        .and_then(|d| d.get("days"))
        .and_then(|d| d.as_array());
    let today = days.and_then(|arr| arr.iter().find(|d| d.get("is_today").and_then(|v| v.as_bool()).unwrap_or(false)));
    let Some(today) = today else {
        return CheckinOutcome::new("inactive", "当前无可领取的签到日", None, None);
    };
    let status = today.get("status").and_then(|v| v.as_i64()).unwrap_or(0);
    let points = today.get("points").and_then(|v| v.as_f64());
    let day_no = today.get("day_no").and_then(|v| v.as_i64());
    match status {
        MM_DAY_CLAIMED => CheckinOutcome::new("done", "今日已签到", points, day_no),
        MM_DAY_DISABLED => CheckinOutcome::new("ineligible", "今日签到对该账号未开放", None, None),
        _ => CheckinOutcome::new("claimable", "可领取今日签到奖励", points, day_no),
    }
}

/// 解析 MiniMax `/claim` 响应（纯 JSON 决策，可单测）。
pub fn parse_minimax_claim(value: &Value) -> CheckinOutcome {
    if mm_is_auth_envelope(value) {
        return CheckinOutcome::new("auth", "登录凭据已失效，请重新登录", None, None);
    }
    if let Some((code, msg)) = mm_base_code(value) {
        if code != 0 {
            return CheckinOutcome::failed(format!("code {code}: {msg}"));
        }
    }
    let data = value.get("data");
    let claim_result = data.and_then(|d| d.get("claim_result")).and_then(|v| v.as_i64()).unwrap_or(0);
    let points = data.and_then(|d| d.get("points")).and_then(|v| v.as_f64());
    let day_no = data.and_then(|d| d.get("day_no")).and_then(|v| v.as_i64());
    match claim_result {
        1 => CheckinOutcome::new("claimed", "签到成功", points, day_no),
        2 => CheckinOutcome::new("done", "今日已签到", points, day_no),
        other => CheckinOutcome::failed(format!("claim_result {other}")),
    }
}

/// 通用签到入口：按 provider 分派。非 MiniMax Code 返回结构化 unknown，不伪造成功。
pub async fn run_checkin(provider_id: &str, access_token: &str) -> CheckinOutcome {
    if provider_id != "mcode" {
        return CheckinOutcome::new("unknown", "该 Agent 暂无签到协议", None, None);
    }
    run_minimax_checkin(access_token).await
}

/// 遍历账本内未停用、且有签到协议的账号执行一次签到（供每日调度通道接入）。
/// 无协议 / 凭据缺失的账号跳过；返回结构化结果列表（与 checkin.rs 既有账号结果同形）。
pub async fn run_ledger_checkins() -> Vec<Value> {
    let mut out = Vec::new();
    for (id, agent_id, token) in upstream_accounts::list_enabled_credentials() {
        let Some(meta) = provider(&agent_id) else {
            continue;
        };
        if !meta.checkin || token.is_empty() {
            continue;
        }
        let outcome = run_checkin(&agent_id, &token).await;
        out.push(json!({
            "accountId": id,
            "agentId": agent_id,
            "result": outcome.status,
            "message": outcome.message,
            "reward": outcome.reward,
            "streak": outcome.streak,
        }));
    }
    out
}

/// MiniMax Code 真实 HTTP 编排：GET `/status` → 可领取则 POST `/claim`。
async fn run_minimax_checkin(access_token: &str) -> CheckinOutcome {
    let base = match provider("mcode").and_then(|m| m.checkin_endpoint) {
        Some(base) => base,
        None => return CheckinOutcome::failed("MiniMax Code 未配置签到端点"),
    };
    let status_url = format!("{base}/status?timezone_id=Asia%2FShanghai");
    let status_headers = mm_headers(access_token, "");
    let status = config::http_request(&status_url, "GET", None, Some(&status_headers)).await;
    let parsed = parse_minimax_status(&status);
    match parsed.status.as_str() {
        "done" | "ineligible" | "inactive" | "auth" | "failed" => parsed,
        _ => {
            let claim_url = format!("{base}/claim?timezone_id=Asia%2FShanghai");
            let claim_body = json!({});
            let claim_headers = mm_headers(access_token, "{}");
            let claim = config::http_request(&claim_url, "POST", Some(claim_body), Some(&claim_headers)).await;
            parse_minimax_claim(&claim)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn registry_covers_all_loginable_agents() {
        let all = registry();
        let ids: Vec<&str> = all.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "workbuddy", "trae", "qoder", "doubao", "loomy", "raccoon",
                "kimi", "zcode", "codebuddy", "gemini", "copilot", "pi", "grokbuild",
                "mcode", "agy", "omp", "claude", "codex", "dsh"
            ]
        );
        for p in &all {
            assert!(p.loginable);
            assert!(!p.login_kinds.is_empty());
        }
        // 6 个账号型 2API 已接通；客户端里 6 家固定 base 标 ready，3 家按本地配置发现标 config，
        // agy 合规阻断保持 planned。
        for p in all.iter().filter(|p| p.kind == "account") {
            assert!(p.api2);
            assert_eq!(p.api2_status.as_deref(), Some("ready"));
        }
        let ready_clients: Vec<&str> = all
            .iter()
            .filter(|p| p.kind == "client" && p.api2_status.as_deref() == Some("ready"))
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(
            ready_clients,
            vec!["kimi", "zcode", "gemini", "copilot", "pi", "mcode", "codex"]
        );
        let config_clients: Vec<&str> = all
            .iter()
            .filter(|p| p.kind == "client" && p.api2_status.as_deref() == Some("config"))
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(config_clients, vec!["codebuddy", "grokbuild", "omp"]);
        let planned_clients: Vec<&str> = all
            .iter()
            .filter(|p| p.kind == "client" && !p.api2)
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(planned_clients, vec!["agy", "claude", "dsh"]);
        let checkin: Vec<&str> = all.iter().filter(|p| p.checkin).map(|p| p.id.as_str()).collect();
        assert_eq!(checkin, vec!["workbuddy", "trae", "qoder", "doubao", "mcode"]);
    }

    /// 授权中心能力块：恰好 10 家服务带 auth；order 1..=10 不重复；三家网关注入；claude 终端入口；agy 仅本地。
    #[test]
    fn auth_capability_covers_ten_services() {
        let all = registry();
        let mut with_auth: Vec<&UpstreamProviderMeta> =
            all.iter().filter(|p| p.auth.is_some()).collect();
        // 授权中心投影按 auth.order 升序展示（registry 行序不强制等于 order）。
        with_auth.sort_by_key(|p| p.auth.as_ref().unwrap().order);
        let ids: Vec<&str> = with_auth.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "claude", "codex", "copilot", "grokbuild", "kimi", "dsh", "agy", "workbuddy",
                "codebuddy", "qoder"
            ]
        );
        let mut orders: Vec<u8> = with_auth.iter().map(|p| p.auth.as_ref().unwrap().order).collect();
        orders.sort_unstable();
        assert_eq!(orders, (1..=10).collect::<Vec<u8>>());
        let gateways: Vec<(&str, &str, &str)> = with_auth
            .iter()
            .filter_map(|p| p.auth.as_ref().unwrap().gateway.as_ref().map(|g| (p.id.as_str(), g.ns.as_str(), g.injector.as_str())))
            .collect();
        assert_eq!(
            gateways,
            vec![
                ("codex", "codex", "codex_oauth"),
                ("copilot", "copilot", "copilot"),
                ("grokbuild", "grokbuild", "xai_oauth"),
            ]
        );
        let claude = provider("claude").unwrap().auth.unwrap();
        assert!(claude.switch.terminal_entry);
        // 账号级终端入口只有 claude（对齐 cc-switch：只有 Claude 账号快照按账号开终端；codex 只有
        // provider 级终端启动，不按账号，故 codex 的 terminal_entry 必须为 false）。
        let terminal_services: Vec<&str> = with_auth
            .iter()
            .filter(|p| p.auth.as_ref().unwrap().switch.terminal_entry)
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(terminal_services, vec!["claude"]);
        let codex = provider("codex").unwrap().auth.unwrap();
        assert!(!codex.switch.terminal_entry, "codex 不应声明账号级终端入口");
        let agy = provider("agy").unwrap().auth.unwrap();
        assert!(agy.gateway.is_none(), "agy 仅本地，不入网关");
        // P1 已接入：每家服务声明的前端可选登录方式（AUTH_LOGIN_METHODS）都必须被 auth.login 放行。
        let dsh = provider("dsh").unwrap().auth.unwrap();
        assert!(dsh.login.browser_pkce, "dsh 的登录入口是 browser（授权页 + 回调兑换）");
        assert!(dsh.login.paste_callback);
        assert!(dsh.quota_adapter.as_deref() == Some("dsh"));
        // 10 家都已接线额度 adapter（P0 三家 + P1 七家）。
        for meta in &with_auth {
            let auth = meta.auth.as_ref().unwrap();
            assert!(
                auth.quota_adapter.is_some(),
                "{} 缺 quota_adapter",
                meta.id
            );
            assert!(
                auth.switch.re_login,
                "{} 应支持 relogin",
                meta.id
            );
        }
        // 未接入授权中心的既有行不序列化 auth 字段。
        let trae = provider("trae").unwrap();
        assert!(trae.auth.is_none());
        let trae_json = serde_json::to_value(&trae).unwrap();
        assert!(trae_json.get("auth").is_none());
    }

    #[test]
    fn adapter_maps_protocol_and_auth_header() {
        let gemini = adapter_for("gemini").expect("gemini adapter");
        assert_eq!(gemini.protocol, "gemini");
        assert_eq!(gemini.auth_header, "x-goog-api-key");
        assert!(gemini.auth_scheme.is_none());

        let zcode = adapter_for("zcode").expect("zcode adapter");
        assert_eq!(zcode.protocol, "anthropic");
        assert_eq!(zcode.auth_header, "Authorization");
        assert_eq!(zcode.auth_scheme, Some("Bearer".into()));

        assert!(adapter_for("not-an-agent").is_none());
    }

    #[test]
    fn planned_client_agy_has_no_relay_base_and_bearer_auth() {
        let adapter = adapter_for("agy").expect("agy adapter 应存在");
        assert!(adapter.base_url.is_none(), "agy 不得编造公开固定 base");
        assert_eq!(adapter.auth_header, "Authorization");
        assert_eq!(adapter.auth_scheme, Some("Bearer".into()));
        assert!(adapter.models.is_empty());
        let evidence = planned_evidence("agy").expect("agy 必须带阻断证据");
        assert!(!evidence.is_empty());
        assert!(config_evidence("agy").is_none(), "agy 不属于 config 位");
    }

    #[test]
    fn config_clients_have_no_base_without_local_config() {
        // 隔离空 home：三家 config 位未发现本地配置 / 覆盖时不带 base，不得编造固定中继。
        let ctx = DiscoveryCtx::default();
        for id in ["codebuddy", "grokbuild", "omp"] {
            let adapter = adapter_for_inner(id, &ctx).expect("config adapter 应存在");
            assert!(adapter.base_url.is_none(), "{id} 未配置时不得有 base");
            assert_eq!(adapter.auth_header, "Authorization");
            assert_eq!(adapter.auth_scheme, Some("Bearer".into()));
            assert!(adapter.models.is_empty());
            assert!(planned_evidence(id).is_none(), "{id} 不属于 planned 位");
            assert!(config_evidence(id).is_some(), "{id} 必须带配置发现证据");
            assert!(alternative_for(id).is_some_and(|alt| !alt.is_empty()));
        }
    }

    #[test]
    fn evidence_is_split_between_planned_and_config() {
        for id in ["kimi", "zcode", "gemini", "copilot", "pi", "mcode", "codex", "workbuddy"] {
            assert!(planned_evidence(id).is_none(), "{id} 已接通，不应再有 planned 证据");
            assert!(config_evidence(id).is_none(), "{id} 已接通，不应再有 config 证据");
            assert!(alternative_for(id).is_none());
        }
    }

    /// 波次九：codex 升为 ready 并同时注册 `codex-cn`（首位，兼容既有账本/默认作用域）与 `codex`
    /// 两个作用域；adapter 默认 base 仍是内置 Responses 端点，仅 env / override 文件可重定向。
    #[test]
    fn codex_is_ready_with_codex_namespace_and_overridable_base() {
        let meta = provider("codex").expect("codex 元数据");
        assert!(meta.api2, "codex 应声明 2API 可接入");
        assert_eq!(meta.api2_status.as_deref(), Some("ready"), "codex 应为 ready 来源");
        assert_eq!(
            meta.account_scopes,
            vec!["codex-cn".to_string(), "codex".to_string()],
            "codex-cn 保持首位（默认作用域不变），追加 codex 命名空间"
        );
        assert!(planned_evidence("codex").is_none());
        assert!(config_evidence("codex").is_none());

        let ctx = DiscoveryCtx::default();
        let default_adapter = adapter_for_inner("codex", &ctx).expect("codex adapter");
        assert_eq!(default_adapter.protocol, "openai");
        assert_eq!(
            default_adapter.base_url.as_deref(),
            Some("https://chatgpt.com/backend-api/codex"),
            "未覆盖时回落内置 base，不编造"
        );
        assert_eq!(default_adapter.auth_header, "Authorization");
        assert_eq!(default_adapter.auth_scheme, Some("Bearer".into()));

        // env 覆盖优先于内置 base，并剥掉尾随 `/responses`。
        let mut env = HashMap::new();
        env.insert(
            "BUDDY_SWITCH_UPSTREAM_CODEX_BASE_URL".to_string(),
            "http://127.0.0.1:18080/codex/responses".to_string(),
        );
        let env_ctx = DiscoveryCtx {
            home: std::env::temp_dir(),
            env,
            overrides: Value::Null,
        };
        let env_adapter = adapter_for_inner("codex", &env_ctx).expect("codex adapter env");
        assert_eq!(env_adapter.protocol, "openai");
        assert_eq!(env_adapter.base_url.as_deref(), Some("http://127.0.0.1:18080/codex"));

        // upstream_adapters.json 覆盖。
        let file_ctx = DiscoveryCtx {
            home: std::env::temp_dir(),
            env: HashMap::new(),
            overrides: json!({"codex": {"baseUrl": "https://codex.example.com/backend-api/codex"}}),
        };
        let file_adapter = adapter_for_inner("codex", &file_ctx).expect("codex adapter file");
        assert_eq!(
            file_adapter.base_url.as_deref(),
            Some("https://codex.example.com/backend-api/codex")
        );
        assert_eq!(file_adapter.protocol, "openai");
    }

    #[test]
    fn evidence_cites_exact_magpie_mechanism() {
        let codebuddy = config_evidence("codebuddy").unwrap();
        assert!(codebuddy.contains("codebuddy.go") && codebuddy.contains("models.json"));
        let grok = config_evidence("grokbuild").unwrap();
        assert!(grok.contains("opencode-grok-auth") && grok.contains("auth.json"));
        let agy = planned_evidence("agy").unwrap();
        assert!(agy.contains("v1internal") && agy.contains("AntigravityRisk"));
        let omp = config_evidence("omp").unwrap();
        assert!(omp.contains("omp.go") && omp.contains("models.yml"));
    }

    #[test]
    fn discover_codebuddy_local_models_json() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join(".codebuddy")).expect("dir");
        let models = json!({
            "models": [
                { "id": "deepseek/pro", "name": "DeepSeek", "vendor": "x", "apiKey": "sk-cc", "url": "https://api.example.com/v1/chat/completions" },
                { "id": "skip/no-key", "name": "No Key", "url": "https://no-key.example.com/v1" }
            ]
        });
        std::fs::write(dir.path().join(".codebuddy/models.json"), models.to_string()).expect("write");
        let ctx = DiscoveryCtx {
            home: dir.path().to_path_buf(),
            env: HashMap::new(),
            overrides: Value::Null,
        };
        let adapter = adapter_for_inner("codebuddy", &ctx).expect("adapter");
        assert_eq!(adapter.base_url.as_deref(), Some("https://api.example.com/v1"));
        assert_eq!(adapter.protocol, "openai");
        assert_eq!(adapter.models, vec!["deepseek/pro"]);
        assert_eq!(adapter.auth_header, "Authorization");
        assert_eq!(adapter.auth_scheme, Some("Bearer".into()));
    }

    #[test]
    fn discover_grokbuild_maps_protocols_and_skips_responses_and_missing_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join(".grok")).expect("dir");
        let toml = r#"
[model."magpie/a"]
model = "grok-4"
base_url = "https://grok.example.com/v1/chat/completions"
api_key = "sk-grok"
api_backend = "chat_completions"

[model."magpie/b"]
model = "claude-like"
base_url = "https://anthropic.example.com/messages"
api_key = "sk-grok-2"
api_backend = "messages"

[model."magpie/c"]
base_url = "https://responses.example.com/v1/responses"
api_key = "sk-grok-3"
api_backend = "responses"

[model."magpie/d"]
base_url = "https://nokey.example.com/v1"
api_backend = "chat_completions"
"#;
        std::fs::write(dir.path().join(".grok/config.toml"), toml).expect("write");
        let ctx = DiscoveryCtx {
            home: dir.path().to_path_buf(),
            env: HashMap::new(),
            overrides: Value::Null,
        };
        let adapter = adapter_for_inner("grokbuild", &ctx).expect("adapter");
        // 第一个受支持条目（文件序）决定协议 / base。
        assert_eq!(adapter.base_url.as_deref(), Some("https://grok.example.com/v1"));
        assert_eq!(adapter.protocol, "openai");
        assert!(adapter.models.contains(&"grok-4".to_string()));
        assert!(adapter.models.contains(&"claude-like".to_string()));
        // responses 条目与缺 api_key 条目必须跳过。
        assert!(!adapter.models.iter().any(|m| m == "c"));
    }

    #[test]
    fn discover_omp_models_yml_maps_protocols_and_skips_keyless() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join(".omp/agent")).expect("dir");
        let yml = r#"
providers:
  magpie:
    auth: none
    baseUrl: "http://127.0.0.1:3425/v1"
  openai-like:
    baseUrl: "https://omp.example.com/v1/chat/completions"
    apiKey: "sk-omp"
    api: "openai-completions"
    models:
      - id: "omp-1"
        name: "OMP One"
  anthropic-like:
    baseUrl: "https://anth.example.com/messages"
    apiKey: "sk-omp-2"
    api: "anthropic-messages"
  resp-like:
    baseUrl: "https://resp.example.com/v1/responses"
    apiKey: "sk-omp-3"
    api: "openai-responses"
"#;
        std::fs::write(dir.path().join(".omp/agent/models.yml"), yml).expect("write");
        let ctx = DiscoveryCtx {
            home: dir.path().to_path_buf(),
            env: HashMap::new(),
            overrides: Value::Null,
        };
        let adapter = adapter_for_inner("omp", &ctx).expect("adapter");
        // YAML 映射按 provider 名排序（确定性）：anthropic-like 在 openai-like 之前。
        assert_eq!(adapter.base_url.as_deref(), Some("https://anth.example.com"));
        assert_eq!(adapter.protocol, "anthropic");
        assert!(adapter.models.contains(&"omp-1".to_string()));
    }

    #[test]
    fn override_env_wins_over_local_config() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join(".codebuddy")).expect("dir");
        std::fs::write(
            dir.path().join(".codebuddy/models.json"),
            json!({"models":[{"id":"local","url":"https://local.example.com/v1","apiKey":"sk-local"}]}).to_string(),
        )
        .expect("write");
        let mut env = HashMap::new();
        env.insert(
            "BUDDY_SWITCH_UPSTREAM_CODEBUDDY_BASE_URL".into(),
            "https://override.example.com/openai".into(),
        );
        env.insert(
            "BUDDY_SWITCH_UPSTREAM_CODEBUDDY_PROTOCOL".into(),
            "anthropic".into(),
        );
        let ctx = DiscoveryCtx {
            home: dir.path().to_path_buf(),
            env,
            overrides: Value::Null,
        };
        let adapter = adapter_for_inner("codebuddy", &ctx).expect("adapter");
        assert_eq!(adapter.base_url.as_deref(), Some("https://override.example.com/openai"));
        assert_eq!(adapter.protocol, "anthropic");
    }

    #[test]
    fn override_file_entry_is_used() {
        let dir = tempfile::tempdir().expect("tempdir");
        let overrides = json!({
            "omp": { "baseUrl": "https://file.example.com/v1", "protocol": "gemini", "models": ["file-model"] }
        });
        let ctx = DiscoveryCtx {
            home: dir.path().to_path_buf(),
            env: HashMap::new(),
            overrides,
        };
        let adapter = adapter_for_inner("omp", &ctx).expect("adapter");
        assert_eq!(adapter.base_url.as_deref(), Some("https://file.example.com/v1"));
        assert_eq!(adapter.protocol, "gemini");
        assert_eq!(adapter.models, vec!["file-model"]);
    }

    #[test]
    fn checkin_plan_returns_status_and_claim_urls_for_mcode() {
        let plan = checkin_plan("mcode").expect("mcode plan");
        assert_eq!(plan.status_url, "https://agent.minimax.cn/minimax-cloud/api/v1/signin/status");
        assert_eq!(plan.claim_url, Some("https://agent.minimax.cn/minimax-cloud/api/v1/signin/claim".into()));
        assert!(checkin_plan("kimi").is_none());
    }

    #[test]
    fn mcode_status_auth_when_unauthorized() {
        let outcome = parse_minimax_status(&json!({ "code": 401 }));
        assert_eq!(outcome.status, "auth");
    }

    #[test]
    fn mcode_status_done_when_today_already_claimed() {
        let outcome = parse_minimax_status(
            &json!({
                "base_resp": { "status_code": 0, "status_msg": "ok" },
                "data": { "days": [
                    { "day_no": 3, "points": 100, "status": 3, "is_today": true }
                ] }
            }),
        );
        assert_eq!(outcome.status, "done");
        assert_eq!(outcome.reward, Some(100.0));
        assert_eq!(outcome.streak, Some(3));
    }

    #[test]
    fn mcode_status_ineligible_when_day_closed() {
        let outcome = parse_minimax_status(
            &json!({
                "base_resp": { "status_code": 0, "status_msg": "ok" },
                "data": { "days": [
                    { "day_no": 4, "points": 0, "status": 4, "is_today": true }
                ] }
            }),
        );
        assert_eq!(outcome.status, "ineligible");
    }

    #[test]
    fn mcode_status_claimable_when_reward_open() {
        let outcome = parse_minimax_status(
            &json!({
                "base_resp": { "status_code": 0, "status_msg": "ok" },
                "data": { "days": [
                    { "day_no": 2, "points": 120, "status": 2, "is_today": true }
                ] }
            }),
        );
        assert_eq!(outcome.status, "claimable");
        assert_eq!(outcome.reward, Some(120.0));
    }

    #[test]
    fn mcode_status_inactive_when_no_today_day() {
        let outcome = parse_minimax_status(
            &json!({ "base_resp": { "status_code": 0, "status_msg": "ok" }, "data": { "days": [] } }),
        );
        assert_eq!(outcome.status, "inactive");
    }

    #[test]
    fn mcode_claim_success_and_already_today() {
        let ok = parse_minimax_claim(
            &json!({ "base_resp": { "status_code": 0 }, "data": { "claim_result": 1, "day_no": 4, "points": 120 } }),
        );
        assert_eq!(ok.status, "claimed");
        assert_eq!(ok.reward, Some(120.0));
        assert_eq!(ok.streak, Some(4));

        let done = parse_minimax_claim(
            &json!({ "base_resp": { "status_code": 0 }, "data": { "claim_result": 2, "day_no": 4, "points": 120 } }),
        );
        assert_eq!(done.status, "done");
    }

    #[test]
    fn mcode_claim_failed_on_business_code() {
        let bad = parse_minimax_claim(
            &json!({ "base_resp": { "status_code": 1001, "status_msg": "no quota" } }),
        );
        assert_eq!(bad.status, "failed");
    }

    #[test]
    fn non_mcode_status_parser_is_inactive() {
      let outcome = parse_minimax_status(&json!({}));
      assert_eq!(outcome.status, "inactive");
    }

    #[tokio::test]
    async fn non_mcode_provider_has_no_checkin() {
      // 非 mcode 走通用入口返回 unknown（纯分支，不触网）。
      let unknown = run_checkin("kimi", "tok").await;
      assert_eq!(unknown.status, "unknown");
    }
}
