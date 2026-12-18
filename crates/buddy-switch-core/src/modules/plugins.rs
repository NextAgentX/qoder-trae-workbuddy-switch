//! E2 / E3 / E4 · 插件骨架（声明式优先，默认保守）。
//!
//! ## 范围与边界（方向稿 E2 / E3 / E4）
//!
//! - **三类插件**：出口插件（账号源 → 网关）、入口插件（客户端 → 网关）、平台插件
//!   （账号库 + 签到 + 切号）。本骨架固化**清单形状、裁决规则、运行期启停 / 排序与
//!   审计台账**，不执行任何脚本插件。
//! - **外部插件默认不加载**：`~/.buddy-switch/plugins/<id>/manifest.json` 即便存在，
//!   也必须用户在设置里显式启用；未信任一律不执行。
//! - **信任模型**：显式信任 → SHA-256 钉扎 → 权限声明 → 端点白名单 → 审计记录。
//!   脚本插件（subprocess / daemon）推迟到威胁模型拍板后开放，且仅出口方向；
//!   本阶段**不提供**任何子进程 / 守护进程执行面。
//!
//! ## 运行期状态（E2）
//!
//! 启停与排序持久化到 `plugin_state.json`（store 根下）；出厂默认取自清单，用户覆写
//! 优先。外部插件清单出厂 `enabled=false`，必须状态文件显式置真才可进入加载裁决。
//!
//! ## 红线
//!
//! 插件清单不得承载凭据；裁决失败时不产生任何写操作。跨号池严格隔离 —— 插件不允许
//! 读写 `~/.buddy-switch/` 下其他作用域的账号库（E 风险与边界）。

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::modules::config::{atomic_write, store_dir};

/// MiniMax Code（issue #269）实验级适配器最小形态。
pub mod minimax_code;

/// 插件种类（v2 七类；保留 legacy `script` 以照读旧清单）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    /// 平台适配：账号库 + 签到 + 切号（账号库 / 凭据 / 事务仍归内核）。
    Platform,
    /// 出口插件：账号源 → 网关（第三方余额 / 独立协议）。
    Export,
    /// 入口插件：客户端 → 网关的协议面。
    Entry,
    /// 协议适配：Chat / Messages / Responses ↔ 上游协议。
    Protocol,
    /// 中间件：请求改写、流式事件、响应收尾。
    Middleware,
    /// 路由：策略排序与确定性规则。
    Routing,
    /// 客户端接入：探测 / 计划 / 写入 / 校验 / 还原 / 漂移。
    Wiring,
    /// 脚本插件（legacy v1；按 §2.4 读作 `export + sidecar` 语义，执行面本轮仍关闭）。
    Script,
}

impl PluginKind {
    /// 全部 v2 种类的稳定标识（不含 legacy `script`）。
    pub const V2_KINDS: [&'static str; 7] = [
        "platform",
        "export",
        "entry",
        "protocol",
        "middleware",
        "routing",
        "wiring",
    ];
}

/// 平台 / 插件成熟度分级（E4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginLevel {
    /// 官方（随仓发布）。
    Official,
    /// 社区（外部贡献，已评审）。
    Community,
    /// 实验（默认隐藏 / 不加载，验证后升级）。
    Experimental,
}

/// 插件运行形态（v2；`wasm` 枚举可解析但加载裁决拒绝，未评估不排期）。
///
/// 注：状态运行时结构体仍名 [`PluginRuntime`]，本枚举描述清单声明的执行形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginRuntimeKind {
    /// 内置 Rust trait 实现，可进热路径（与核心同等信任）。
    Builtin,
    /// 纯清单 + 配置，只有数据没有执行；宿主 schema 校验；默认关。
    Declarative,
    /// 外部 sidecar（S4 开放；stdio JSON-RPC 2.0，能力全部经宿主代理）。
    Sidecar,
    /// 预留枚举：未评估，加载裁决一律拒绝。
    Wasm,
}

impl Default for PluginRuntimeKind {
    fn default() -> Self {
        Self::Builtin
    }
}

/// 中间件失败语义：`keep`（fail-open，保持原请求 / 事件）或 `reject`（fail-closed，返回错误）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnError {
    Keep,
    Reject,
}

impl Default for OnError {
    fn default() -> Self {
        Self::Keep
    }
}

/// 插件风险标签（WP-I S0：low / medium / high + 风险说明 + 官方替代标注）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RiskLevel {
    Low,
    Medium,
    High,
}

/// 兼容段（v1 `versions / fingerprints / refreshWindow` 保留；v2 增 `minApp / protocols`）。
///
/// 旧 v1 清单的值按宽容结构保留（`Value`），不做半合并；缺省字段给默认值。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatPolicy {
    /// 已验证版本区间（`{ min, max }`；`null` = 不设界）。
    #[serde(default)]
    pub versions: Option<serde_json::Value>,
    /// 认证文件 / 数据目录 / 信封格式稳定指纹（不含凭据内容）。
    #[serde(default)]
    pub fingerprints: Vec<String>,
    /// 刷新 / 保活窗口（`preset` / `sliding`）。
    #[serde(default)]
    pub refresh_window: Option<serde_json::Value>,
    /// 兼容的最低宿主 App 版本（v2 新增）。
    #[serde(default)]
    pub min_app: Option<String>,
    /// 兼容的协议对（`chat` / `messages` / `responses`）。
    #[serde(default)]
    pub protocols: Vec<String>,
}

/// 插件权限声明（最小权限；未声明即拒绝对应动作）。
///
/// v1 四项保留；v2 新增 `gatewayBody / gatewayStream / settings / network`，全部
/// `#[serde(default)]`，旧清单照读。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginPermissions {
    /// 读配置。
    #[serde(default)]
    pub read_config: bool,
    /// 写配置。
    #[serde(default)]
    pub write_config: bool,
    /// 切换账号。
    #[serde(default)]
    pub switch_account: bool,
    /// 签到。
    #[serde(default)]
    pub checkin: bool,
    /// 读写请求体（on_request / on_response 钩子）。
    #[serde(default)]
    pub gateway_body: bool,
    /// 读写流式事件（on_event 钩子）。
    #[serde(default)]
    pub gateway_stream: bool,
    /// 读写插件自己的选项（`optionsSchema` 校验）。
    #[serde(default)]
    pub settings: bool,
    /// 允许外联的端点 id 数组（配合清单 `endpoints` 白名单；空 = 不允许外联）。
    #[serde(default)]
    pub network: Vec<String>,
}

/// 信任策略（E3）：未信任不执行；哈希钉扎不符拒绝。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustPolicy {
    /// 是否显式信任。
    #[serde(default)]
    pub trusted: bool,
    /// 钉扎的 SHA-256（十六进制）；`None` 表示暂无钉扎。
    #[serde(default)]
    pub sha256: Option<String>,
}

impl Default for TrustPolicy {
    fn default() -> Self {
        Self {
            trusted: false,
            sha256: None,
        }
    }
}

/// 宿主 API 版本（清单 `apiVersion` 兼容判定基准；v1 清单缺省按本版本读入）。
pub const HOST_API_VERSION: u32 = 1;

/// 中间件超时合法区间（毫秒）：1–2000，默认 50。
pub const TIMEOUT_MS_MIN: u32 = 1;
pub const TIMEOUT_MS_MAX: u32 = 2000;
pub const TIMEOUT_MS_DEFAULT: u32 = 50;

/// 插件清单（`plugins/<id>/manifest.json` 的解析形状；v1 / v2 双读）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    /// 插件稳定标识。
    pub id: String,
    /// 展示名。
    pub name: String,
    pub kind: PluginKind,
    pub level: PluginLevel,
    /// 用户是否已启用；外部插件默认 `false`（默认保守）。
    #[serde(default)]
    pub enabled: bool,
    pub permissions: PluginPermissions,
    #[serde(default)]
    pub trust: TrustPolicy,
    /// 允许访问的端点白名单（声明式优先；空 = 不允许外联）。
    #[serde(default)]
    pub endpoints: Vec<String>,
    /// 备注（不进 UI 主流程文案）。
    #[serde(default)]
    pub note: Option<String>,

    // ── v2 字段（§2.4；缺省给保守默认，旧 v1 清单照读）──────────────────────
    /// 清单结构版本；缺省按 `1` 读入。
    #[serde(default)]
    pub schema_version: Option<u8>,
    /// 运行形态；v1 缺省 `builtin`（legacy `script` 语义读作 sidecar）。
    #[serde(default)]
    pub runtime: PluginRuntimeKind,
    /// 宿主 API 版本；不匹配 ⇒ 拒绝并写 `api_mismatch` 审计。
    #[serde(default)]
    pub api_version: Option<u32>,
    /// 插件语义版本（选项迁移与审计用）。
    #[serde(default)]
    pub version: Option<String>,
    /// 链路顺序（中间件必填；同序按 id 字典序确定性排序）。
    #[serde(default)]
    pub order: Option<u32>,
    /// 钩子声明：`on_request / on_event / on_response`；其余由 kind 决定。
    #[serde(default)]
    pub hooks: Vec<String>,
    /// 失败语义（中间件必填）。
    #[serde(default)]
    pub on_error: Option<OnError>,
    /// 单条超时（毫秒，1–2000，默认 50）。
    #[serde(default)]
    pub timeout_ms: Option<u32>,
    /// 选项 JSON Schema 子集（前端自动渲染表单）。
    #[serde(default)]
    pub options_schema: Option<serde_json::Value>,
    /// 选项默认值（被状态文件 `options` 覆盖）。
    #[serde(default)]
    pub default_options: Option<serde_json::Value>,
    /// 兼容段（v1 三项 + v2 `minApp / protocols`）。
    #[serde(default)]
    pub compat: Option<CompatPolicy>,
    /// 风险标签。
    #[serde(default)]
    pub risk: Option<RiskLevel>,
    /// 风险说明（S2 进详情抽屉）。
    #[serde(default)]
    pub risk_note: Option<String>,
    /// 官方替代方案标注（只展示，不自动下载；S3 启用）。
    #[serde(default)]
    pub official_alternative: Option<String>,
}

impl Default for PluginManifest {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: PluginKind::Platform,
            level: PluginLevel::Experimental,
            enabled: false,
            permissions: PluginPermissions::default(),
            trust: TrustPolicy::default(),
            endpoints: Vec::new(),
            note: None,
            schema_version: None,
            runtime: PluginRuntimeKind::default(),
            api_version: None,
            version: None,
            order: None,
            hooks: Vec::new(),
            on_error: None,
            timeout_ms: None,
            options_schema: None,
            default_options: None,
            compat: None,
            risk: None,
            risk_note: None,
            official_alternative: None,
        }
    }
}

impl PluginManifest {
    /// 清单结构版本（缺省 = 1）。
    pub fn schema_version(&self) -> u8 {
        self.schema_version.unwrap_or(1)
    }

    /// 生效运行形态：legacy `script` 按 §2.4 读作 `export + sidecar`。
    pub fn effective_runtime(&self) -> PluginRuntimeKind {
        if self.kind == PluginKind::Script {
            PluginRuntimeKind::Sidecar
        } else {
            self.runtime
        }
    }

    /// 声明的宿主 API 版本（缺省按 [`HOST_API_VERSION`]）。
    pub fn host_api_version(&self) -> u32 {
        self.api_version.unwrap_or(HOST_API_VERSION)
    }

    /// 超时毫秒数（缺省 [`TIMEOUT_MS_DEFAULT`]；超区间由加载裁决 / 门禁拦截）。
    pub fn timeout_ms_or_default(&self) -> u32 {
        self.timeout_ms.unwrap_or(TIMEOUT_MS_DEFAULT)
    }
}

/// 一次插件动作的授权裁决结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadDecision {
    /// 允许加载 / 执行。
    Allow,
    /// 未启用（外部插件默认不加载）。
    DisabledByDefault,
    /// 未显式信任。
    Untrusted,
    /// 钉扎哈希与实际产物不符。
    HashMismatch,
    /// 写类动作未在权限清单中声明。
    WritePermissionUndeclared,
    /// 请求的端点不在清单白名单内。
    EndpointNotAllowed,
}

impl LoadDecision {
    /// 可读名（进审计台账与诊断文案）。
    pub fn as_str(self) -> &'static str {
        match self {
            LoadDecision::Allow => "allow",
            LoadDecision::DisabledByDefault => "disabled_by_default",
            LoadDecision::Untrusted => "untrusted",
            LoadDecision::HashMismatch => "hash_mismatch",
            LoadDecision::WritePermissionUndeclared => "write_permission_undeclared",
            LoadDecision::EndpointNotAllowed => "endpoint_not_allowed",
        }
    }
}

/// 插件动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginAction {
    ReadConfig,
    WriteConfig,
    SwitchAccount,
    Checkin,
}

impl PluginAction {
    /// 该动作是否属于写类动作（需要显式声明对应权限）。
    fn is_write(self) -> bool {
        matches!(
            self,
            PluginAction::WriteConfig | PluginAction::SwitchAccount
        )
    }
}

/// 清单来源判定（**仅按 id 的兼容辅助，不用于授权**）。
///
/// 旧入口没有来源上下文，一律按 [`PluginSource::External`] fail-closed；需要内置语义的
/// 调用方必须走带 `source` 参数的 `*_s` 变体，避免外部清单冒用内置 id 自行取得信任。
pub fn classify_source(manifest: &PluginManifest) -> PluginSource {
    let bundled: HashSet<String> = bundled_plugin_manifests()
        .into_iter()
        .map(|m| m.id)
        .collect();
    if bundled.contains(&manifest.id) {
        PluginSource::Bundled
    } else {
        PluginSource::External
    }
}

/// 加载前置裁决（来源感知）：清单本身能否被加载。
///
/// 顺序：启用 → 信任 → 哈希钉扎。任一不满足即 fail-closed，不继续往下走。
/// 外部清单的启用 / 信任不采信清单自声明，缺省拒绝。
pub fn evaluate_load_s(
    manifest: &PluginManifest,
    expected_sha256: Option<&str>,
    source: PluginSource,
) -> LoadDecision {
    let enabled = match source {
        PluginSource::Bundled => manifest.enabled,
        // 外部自声明启用不采信；启用须由状态文件显式覆写（见 PluginRuntime::load_decision）。
        PluginSource::External => false,
    };
    if !enabled {
        return LoadDecision::DisabledByDefault;
    }
    evaluate_trust_s(manifest, expected_sha256, source)
}

/// 信任 / 哈希钉扎裁决（启用判断之外的部分），供运行期覆写启停后复用。
fn evaluate_trust_s(
    manifest: &PluginManifest,
    expected_sha256: Option<&str>,
    source: PluginSource,
) -> LoadDecision {
    let trusted = match source {
        PluginSource::Bundled => manifest.trust.trusted,
        // 外部自声明信任不采信；无状态信任条目 ⇒ Untrusted。
        PluginSource::External => false,
    };
    if !trusted {
        return LoadDecision::Untrusted;
    }
    if let Some(expected) = expected_sha256 {
        match &manifest.trust.sha256 {
            Some(pinned) if pinned.eq_ignore_ascii_case(expected) => {}
            _ => return LoadDecision::HashMismatch,
        }
    }
    LoadDecision::Allow
}

/// 加载前置裁决（旧入口；无来源上下文 ⇒ 按 [`PluginSource::External`] fail-closed）。
///
/// 内置调用方须显式使用 [`evaluate_load_s`]，不得让清单仅凭 `id` 自声明内置来源。
pub fn evaluate_load(manifest: &PluginManifest, expected_sha256: Option<&str>) -> LoadDecision {
    evaluate_load_s(manifest, expected_sha256, PluginSource::External)
}

/// 动作授权裁决：信任通过后，再校验对应权限是否显式声明（来源感知）。
///
/// 写类动作（写配置 / 切号）未声明 ⇒ [`LoadDecision::WritePermissionUndeclared`]。
pub fn authorize_s(
    manifest: &PluginManifest,
    action: PluginAction,
    source: PluginSource,
) -> Result<(), LoadDecision> {
    match evaluate_load_s(manifest, None, source) {
        LoadDecision::Allow => {}
        other => return Err(other),
    }
    let permitted = match action {
        PluginAction::ReadConfig => manifest.permissions.read_config,
        PluginAction::WriteConfig => manifest.permissions.write_config,
        PluginAction::SwitchAccount => manifest.permissions.switch_account,
        PluginAction::Checkin => manifest.permissions.checkin,
    };
    if action.is_write() && !permitted {
        return Err(LoadDecision::WritePermissionUndeclared);
    }
    if !permitted {
        return Err(LoadDecision::WritePermissionUndeclared);
    }
    Ok(())
}

/// 动作授权裁决（旧入口；无来源上下文 ⇒ 按 External fail-closed）。
pub fn authorize(manifest: &PluginManifest, action: PluginAction) -> Result<(), LoadDecision> {
    authorize_s(manifest, action, PluginSource::External)
}

/// 端点白名单运行期校验（来源感知，E3）：信任通过后，再校验目标端点是否在白名单内。
///
/// 空白名单 = 不允许外联；未声明的端点一律拒绝（fail-closed）。
pub fn authorize_endpoint_s(
    manifest: &PluginManifest,
    endpoint: &str,
    source: PluginSource,
) -> Result<(), LoadDecision> {
    match evaluate_load_s(manifest, None, source) {
        LoadDecision::Allow => {}
        other => return Err(other),
    }
    if manifest.endpoints.iter().any(|e| e == endpoint) {
        Ok(())
    } else {
        Err(LoadDecision::EndpointNotAllowed)
    }
}

/// 端点白名单运行期校验（旧入口；无来源上下文 ⇒ 按 External fail-closed）。
pub fn authorize_endpoint(manifest: &PluginManifest, endpoint: &str) -> Result<(), LoadDecision> {
    authorize_endpoint_s(manifest, endpoint, PluginSource::External)
}

// ── E4 脚本执行闸门 ────────────────────────────────────────────────────────
//
// 本轮只落地**闸门 + 拒绝路径 + 策略上界 + 审计留痕**；真正的子进程 / 守护进程执行面
// 仍保持关闭（解释器约定、脚本打包、网络 / 文件隔离待威胁模型拍板，见 spec §5.3）。
// 闸门通过产出 [`ScriptGrant`]，其超时 / 输出上界是固定保守值，清单不能放宽。

/// 脚本执行策略上界（E4；不随清单放宽）。
pub mod script_policy {
    /// 单次脚本执行超时（秒）。
    pub const TIMEOUT_SECS: u64 = 10;
    /// stdout / stderr 各自保留的最大字节数（超出截断，防输出撑爆内存 / 台账）。
    pub const MAX_OUTPUT_BYTES: usize = 64 * 1024;
}

/// 脚本执行授权凭证：闸门全部通过后才产出，携带不可放宽的策略上界。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptGrant {
    /// 单次执行超时（秒）。
    pub timeout_secs: u64,
    /// 输出截断上界（字节）。
    pub max_output_bytes: usize,
}

/// 脚本执行审计动作名（进 `plugin_audit.jsonl`）。
pub const SCRIPT_EXEC_ACTION: &str = "script_exec";

/// 脚本执行闸门（来源感知，E4）：在既有启用 / 信任 / 钉扎门之外，再校验脚本种类与「不联网」边界。
///
/// 拒绝路径 fail-closed：未启用 / 未信任 / 钉扎不符先被既有闸门拦下；走到这里仍要求
/// 清单种类为 [`PluginKind::Script`]，且**不声明任何外联端点**（脚本插件不经本工具外联）。
/// 闸门通过才产出 [`ScriptGrant`]；任何拒绝都不进入执行面。
pub fn authorize_script_s(
    manifest: &PluginManifest,
    expected_sha256: Option<&str>,
    source: PluginSource,
) -> Result<ScriptGrant, LoadDecision> {
    match evaluate_load_s(manifest, expected_sha256, source) {
        LoadDecision::Allow => {}
        other => return Err(other),
    }
    if manifest.kind != PluginKind::Script {
        // 非脚本种类不得走脚本执行通道：复用未信任拒绝语义（fail-closed，不另开放行路径）。
        return Err(LoadDecision::Untrusted);
    }
    if !manifest.endpoints.is_empty() {
        return Err(LoadDecision::EndpointNotAllowed);
    }
    Ok(ScriptGrant {
        timeout_secs: script_policy::TIMEOUT_SECS,
        max_output_bytes: script_policy::MAX_OUTPUT_BYTES,
    })
}

/// 脚本执行闸门（旧入口；无来源上下文 ⇒ 按 External fail-closed）。
pub fn authorize_script(
    manifest: &PluginManifest,
    expected_sha256: Option<&str>,
) -> Result<ScriptGrant, LoadDecision> {
    authorize_script_s(manifest, expected_sha256, PluginSource::External)
}

/// 按上界截断脚本输出：保留前 `limit` 字节，并回退到合法 UTF-8 边界（不切坏字符）。
///
/// 纯函数，可测；`limit == 0` 或空输入返回空。
pub fn truncate_script_output(output: &[u8], limit: usize) -> Vec<u8> {
    if limit == 0 {
        return Vec::new();
    }
    if output.len() <= limit {
        return output.to_vec();
    }
    let mut end = limit;
    while end > 0 && std::str::from_utf8(&output[..end]).is_err() {
        end -= 1;
    }
    output[..end].to_vec()
}

/// 构造一次脚本执行尝试的审计条目（允许 / 拒绝都留痕；落盘由调用方经
/// [`PluginAuditStore`] 完成）。`ts` 由调用方注入，便于测试固定时间戳。
pub fn script_audit_entry(
    manifest: &PluginManifest,
    decision: LoadDecision,
    ts: i64,
) -> PluginAuditEntry {
    PluginAuditEntry {
        ts,
        plugin_id: manifest.id.clone(),
        action: SCRIPT_EXEC_ACTION.to_string(),
        decision: decision.as_str().to_string(),
    }
}

/// 插件运行期状态文件（启停 + 排序），持久化到 `plugin_state.json`。
///
/// 归一化口径：空 id 丢弃；排序去重；未知 id 在 [`PluginRuntime::ordered`] 里不补位。
/// 文件缺失 / 解析失败 ⇒ 出厂默认（保守），不猜用户意图。
#[derive(Debug, Clone, Default, serde::Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginStateFile {
    /// 用户覆写的启停：`true` 启用 / `false` 停用；缺省回落清单出厂 `enabled`。
    #[serde(default)]
    pub enabled: HashMap<String, bool>,
    /// 用户排序（顺序即 UI / 加载顺序）。
    #[serde(default)]
    pub order: Vec<String>,
}

/// 插件运行期状态（E2）：清单出厂默认 + 用户覆写，变更即落盘。
pub struct PluginRuntime {
    state: PluginStateFile,
    path: PathBuf,
    /// 状态文件加载结果（`None` = 正常；`Some` = 解析失败，已备份为 `.bak` 并回落默认）。
    load_error: Option<String>,
}

impl PluginRuntime {
    /// 状态文件路径（store 根下，与 `app_prefs.json` 同级）。
    pub fn state_file() -> PathBuf {
        store_dir().join("plugin_state.json")
    }

    /// 从默认状态文件加载（store 根下）。
    pub fn open(store: &std::path::Path) -> Self {
        Self::load(store.join("plugin_state.json"))
    }

    /// 从指定路径加载状态；文件缺失回落默认值；解析失败把原始文件备份为 `<path>.bak`
    /// 后回落默认值（R2-8：不静默丢用户覆写，损坏显式可见）。
    pub fn load(path: PathBuf) -> Self {
        match std::fs::read_to_string(&path) {
            Ok(raw) => match serde_json::from_str::<PluginStateFile>(&raw) {
                Ok(state) => Self {
                    state: normalize_state(state),
                    path,
                    load_error: None,
                },
                Err(error) => {
                    // 先备份损坏原文，再回落默认；备份失败不阻断加载（不能因备份失败把状态也丢了）。
                    let backup = path.with_extension("json.bak");
                    let backed_up = std::fs::write(&backup, &raw).is_ok();
                    let load_error = format!(
                        "插件状态文件解析失败：{error}{}",
                        if backed_up {
                            format!("（原文已备份为 {}）", backup.display())
                        } else {
                            "（备份原文失败）".to_string()
                        }
                    );
                    Self {
                        state: PluginStateFile::default(),
                        path,
                        load_error: Some(load_error),
                    }
                }
            },
            Err(_) => Self {
                state: PluginStateFile::default(),
                path,
                load_error: None,
            },
        }
    }

    /// 加载是否遇到损坏状态文件（`None` = 正常；`Some` = 已备份并回落默认）。
    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    /// 清单当前是否应启用（来源感知）：用户覆写优先；缺省回落时，内置沿用清单出厂
    /// `enabled`，外部清单自声明 `enabled` 不采信（缺省 false）。
    pub fn effective_enabled_s(&self, manifest: &PluginManifest, source: PluginSource) -> bool {
        match self.state.enabled.get(&manifest.id) {
            Some(v) => *v,
            None => match source {
                PluginSource::Bundled => manifest.enabled,
                PluginSource::External => false,
            },
        }
    }

    /// 清单当前是否应启用（旧入口；无来源上下文 ⇒ 按 External fail-closed）。
    pub fn effective_enabled(&self, manifest: &PluginManifest) -> bool {
        self.effective_enabled_s(manifest, PluginSource::External)
    }

    /// 显式停用 / 启用某插件，随即落盘。
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        if id.trim().is_empty() {
            return Err("插件 id 不能为空".to_string());
        }
        self.state.enabled.insert(id.to_string(), enabled);
        self.persist()
    }

    /// 重排插件顺序，随即落盘（去重、去空 id、丢弃不在已知集合内的 id；未列出的追加在后）。
    pub fn set_order(&mut self, ids: Vec<String>, known: &[&str]) -> Result<(), String> {
        let known: HashSet<&str> = known.iter().copied().collect();
        let mut seen = HashSet::new();
        self.state.order = ids
            .into_iter()
            .filter(|id| {
                !id.trim().is_empty() && known.contains(id.as_str()) && seen.insert(id.clone())
            })
            .collect();
        self.persist()
    }

    /// 运行期加载裁决（旧入口；无来源上下文 ⇒ 按 External fail-closed）。
    pub fn load_decision(
        &self,
        manifest: &PluginManifest,
        expected_sha256: Option<&str>,
    ) -> LoadDecision {
        self.load_decision_s(manifest, expected_sha256, PluginSource::External)
    }

    /// 运行期加载裁决（来源感知）：先按状态文件判断启停，再走来源感知信任 / 哈希裁决。
    ///
    /// 状态停用 ⇒ [`LoadDecision::DisabledByDefault`]；外部清单自声明启用 / 信任不采信。
    pub fn load_decision_s(
        &self,
        manifest: &PluginManifest,
        expected_sha256: Option<&str>,
        source: PluginSource,
    ) -> LoadDecision {
        if !self.effective_enabled_s(manifest, source) {
            return LoadDecision::DisabledByDefault;
        }
        evaluate_trust_s(manifest, expected_sha256, source)
    }

    /// 按状态文件顺序返回插件清单；状态里未列出的追加在后（清单原顺序）。
    pub fn ordered<'a>(&self, manifests: &'a [PluginManifest]) -> Vec<&'a PluginManifest> {
        let by_id: HashMap<&str, &PluginManifest> =
            manifests.iter().map(|m| (m.id.as_str(), m)).collect();
        let mut out: Vec<&PluginManifest> = Vec::new();
        for id in &self.state.order {
            if let Some(manifest) = by_id.get(id.as_str()) {
                out.push(*manifest);
            }
        }
        for manifest in manifests {
            if !self.state.order.contains(&manifest.id) {
                out.push(manifest);
            }
        }
        out
    }

    /// 只读状态快照。
    pub fn state(&self) -> &PluginStateFile {
        &self.state
    }

    fn persist(&self) -> Result<(), String> {
        let json = serde_json::to_string_pretty(&self.state)
            .map_err(|error| format!("序列化插件状态失败：{error}"))?;
        atomic_write(&self.path, &json).map_err(|error| format!("写入插件状态文件失败：{error}"))
    }
}

/// 归一化状态：丢弃空 id、排序去重。
fn normalize_state(mut state: PluginStateFile) -> PluginStateFile {
    state.enabled.retain(|id, _| !id.trim().is_empty());
    let mut seen = HashSet::new();
    state
        .order
        .retain(|id| !id.trim().is_empty() && seen.insert(id.clone()));
    state
}

/// 插件来源（随仓内置 / 外部目录）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginSource {
    /// 随仓内置（`plugins/<id>/manifest.json`，编译期内嵌）。
    Bundled,
    /// 外部目录（`~/.buddy-switch/plugins/<id>/manifest.json`）。
    External,
}

/// 目录里的一条插件条目：清单 + 运行期裁决 + 来源。
#[derive(Debug, Clone, Serialize)]
pub struct PluginCatalogEntry {
    pub id: String,
    pub name: String,
    pub source: PluginSource,
    pub level: PluginLevel,
    /// 用户覆写后的启用态（缺省回落清单 `enabled`）。
    pub enabled: bool,
    pub trusted: bool,
    /// 清单钉扎的 SHA-256（`None` = 暂无钉扎）。
    pub sha256: Option<String>,
    pub permissions: PluginPermissions,
    pub endpoints: Vec<String>,
    pub note: Option<String>,
    /// 运行期加载裁决可读名（见 [`LoadDecision::as_str`]）。
    pub decision: String,
}

/// 插件目录组装结果（清单 + 状态 + 扫描错误）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCatalog {
    pub plugins: Vec<PluginCatalogEntry>,
    pub state: PluginStateFile,
    /// 状态文件损坏提示（`None` = 正常）。
    pub load_error: Option<String>,
    /// 外部目录解析失败的清单（id + 原因）。
    pub scan_errors: Vec<String>,
}

/// 随仓内置插件清单（编译期内嵌；新增内置插件只在此追加一份内嵌清单）。
pub fn bundled_plugin_manifests() -> Vec<PluginManifest> {
    const MINIMAX: &str = include_str!("../../../../plugins/minimax-code/manifest.json");
    match parse_manifest(MINIMAX) {
        Ok(manifest) => vec![manifest],
        Err(error) => {
            // 内置清单是编译期资产：解析失败属于构建错误，运行期不静默丢弃。
            eprintln!("内置插件清单解析失败：{error}");
            Vec::new()
        }
    }
}

/// 外部插件目录：`<store>/plugins/<id>/manifest.json`。
pub fn external_plugins_dir(store: &std::path::Path) -> PathBuf {
    store.join("plugins")
}

/// 严格解析清单 JSON：先经 raw 校验（未知字段 / schemaVersion 1|2 / id 正则 / v2 必填），
/// 再反序列化。坏清单返回稳定原因信息，不纳入目录（fail-closed）。
pub fn parse_manifest(raw: &str) -> Result<PluginManifest, String> {
    let value: serde_json::Value = serde_json::from_str(raw)
        .map_err(|error| format!("清单 JSON 解析失败：{error}"))?;
    crate::modules::plugin_host::validate::validate_raw_manifest(&value)
        .map_err(|issue| issue.message)?;
    serde_json::from_value(value).map_err(|error| format!("清单形状非法：{error}"))
}

/// 扫描外部目录下的插件清单。
///
/// - 目录不存在 ⇒ 空清单、空错误；
/// - 子目录无 `manifest.json` ⇒ 跳过（不算错误）；
/// - JSON 解析失败 / 清单缺字段 ⇒ 记一条扫描错误，**不**纳入目录；
/// - 与内置清单或彼此重复的 `id` ⇒ 记一条扫描错误，后出现者不纳入。
pub fn scan_external_manifests(store: &std::path::Path) -> (Vec<PluginManifest>, Vec<String>) {
    let dir = external_plugins_dir(store);
    let mut manifests = Vec::new();
    let mut errors = Vec::new();
    let mut seen: HashSet<String> = bundled_plugin_manifests()
        .into_iter()
        .map(|m| m.id)
        .collect();

    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(_) => return (manifests, errors),
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let manifest_path = path.join("manifest.json");
        let raw = match std::fs::read_to_string(&manifest_path) {
            Ok(raw) => raw,
            Err(_) => continue,
        };
        let manifest = match parse_manifest(&raw) {
            Ok(manifest) => manifest,
            Err(error) => {
                errors.push(format!(
                    "外部插件清单 {} 解析失败：{error}",
                    manifest_path.display()
                ));
                continue;
            }
        };
        if !seen.insert(manifest.id.clone()) {
            errors.push(format!("外部插件 id 重复，已跳过：{}", manifest.id));
            continue;
        }
        manifests.push(manifest);
    }

    (manifests, errors)
}

/// 组装插件目录：内置 + 外部，逐条套用运行期裁决。
pub fn build_catalog(store: &std::path::Path) -> PluginCatalog {
    let runtime = PluginRuntime::open(store);
    let load_error = runtime.load_error().map(str::to_string);
    let bundled = bundled_plugin_manifests();
    let (external, scan_errors) = scan_external_manifests(store);
    let entries: Vec<(PluginManifest, PluginSource)> = bundled
        .into_iter()
        .map(|m| (m, PluginSource::Bundled))
        .chain(external.into_iter().map(|m| (m, PluginSource::External)))
        .collect();

    let plugins = entries
        .into_iter()
        .map(|(manifest, source)| {
            let decision = runtime.load_decision_s(&manifest, None, source);
            let enabled = runtime.effective_enabled_s(&manifest, source);
            // 外部清单自声明 trust.trusted 不采信；目录展示的 trusted 只反映内置信任 / 状态裁决。
            let trusted = source == PluginSource::Bundled && manifest.trust.trusted;
            PluginCatalogEntry {
                id: manifest.id.clone(),
                name: manifest.name.clone(),
                source,
                level: manifest.level,
                enabled,
                trusted,
                sha256: manifest.trust.sha256.clone(),
                permissions: manifest.permissions.clone(),
                endpoints: manifest.endpoints.clone(),
                note: manifest.note.clone(),
                decision: decision.as_str().to_string(),
            }
        })
        .collect();

    PluginCatalog {
        plugins,
        state: runtime.state().clone(),
        load_error,
        scan_errors,
    }
}

///
/// 每条调用留痕；台账可持久化到 JSONL（见 [`PluginAuditStore`]），有界轮转防无限增长。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginAuditEntry {
    /// Unix 秒级时间戳。
    pub ts: i64,
    /// 插件 id。
    pub plugin_id: String,
    /// 动作描述（新 v2 条目由 `event` 承担；旧 reader 读到新行时缺省回填 `event`）。
    #[serde(default)]
    pub action: String,
    /// 裁决结论（[`LoadDecision`] 的可读名）。
    #[serde(default)]
    pub decision: String,
}

/// 内存审计台账（有界：超过上限丢弃最旧条目）。
#[derive(Debug, Clone, Default)]
pub struct PluginAuditLog {
    entries: Vec<PluginAuditEntry>,
    capacity: usize,
}

impl PluginAuditLog {
    /// 新建台账，`capacity` 为保留条目上限。
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: Vec::new(),
            capacity: capacity.max(1),
        }
    }

    /// 追加一条记录（超上限丢弃最旧）。
    pub fn record(&mut self, entry: PluginAuditEntry) {
        self.entries.push(entry);
        if self.entries.len() > self.capacity {
            self.entries.remove(0);
        }
    }

    /// 只读遍历。
    pub fn entries(&self) -> &[PluginAuditEntry] {
        &self.entries
    }

    /// 台账保留条目上限。
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

/// 审计台账持久化（E3）：JSONL 追加落盘；超容量时把尾部条目重写回文件轮转。
pub struct PluginAuditStore {
    log: PluginAuditLog,
    path: PathBuf,
}

impl PluginAuditStore {
    /// 审计台账文件路径（store 根下，`plugin_audit.jsonl`）。
    pub fn audit_file() -> PathBuf {
        store_dir().join("plugin_audit.jsonl")
    }

    /// 打开台账：从已有 JSONL 回填尾部条目；文件缺失视为空台账。
    pub fn open(path: PathBuf, capacity: usize) -> Self {
        let mut log = PluginAuditLog::new(capacity);
        if let Ok(raw) = std::fs::read_to_string(&path) {
            for line in raw.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                if let Ok(mut entry) = serde_json::from_str::<PluginAuditEntry>(line) {
                    // 新 v2 条目由 `event` 承担动作；旧 reader 读到新行时按 `event` 回填 `action`。
                    if entry.action.is_empty() {
                        if let Ok(value) = serde_json::from_str::<serde_json::Value>(line) {
                            entry.action = value
                                .get("event")
                                .and_then(|v| v.as_str())
                                .unwrap_or("legacy")
                                .to_string();
                        }
                    }
                    log.record(entry);
                }
            }
        }
        Self { log, path }
    }

    /// 记录一条裁决：先入内存台账，再追加 JSONL；超容量触发轮转。
    pub fn record(&mut self, entry: PluginAuditEntry) -> Result<(), String> {
        self.log.record(entry.clone());
        let line = serde_json::to_string(&entry)
            .map_err(|error| format!("序列化审计条目失败：{error}"))?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|error| format!("打开审计台账失败：{error}"))?;
        use std::io::Write;
        writeln!(file, "{line}").map_err(|error| format!("写入审计台账失败：{error}"))?;
        if self.log.entries().len() >= self.log.capacity() {
            self.rotate()?;
        }
        Ok(())
    }

    /// 只读遍历。
    pub fn entries(&self) -> &[PluginAuditEntry] {
        self.log.entries()
    }

    /// 轮转：把当前尾部条目重写回文件，丢弃超出容量的最旧条目。
    fn rotate(&mut self) -> Result<(), String> {
        let lines = self
            .log
            .entries()
            .iter()
            .map(serde_json::to_string)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("序列化审计台账失败：{error}"))?;
        atomic_write(&self.path, &lines.join("\n"))
            .map_err(|error| format!("审计台账轮转失败：{error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_manifest() -> PluginManifest {
        PluginManifest {
            id: "sample".to_string(),
            name: "样本插件".to_string(),
            kind: PluginKind::Platform,
            level: PluginLevel::Community,
            enabled: true,
            permissions: PluginPermissions::default(),
            trust: TrustPolicy::default(),
            endpoints: vec![],
            note: None,
            ..PluginManifest::default()
        }
    }

    /// 未启用 ⇒ DisabledByDefault（外部插件默认不加载）。
    #[test]
    fn disabled_plugin_is_rejected_as_disabled_by_default() {
        let mut manifest = sample_manifest();
        manifest.enabled = false;
        assert_eq!(
            evaluate_load(&manifest, None),
            LoadDecision::DisabledByDefault
        );
    }

    /// 已启用但未信任 ⇒ Untrusted（未信任插件不执行；内置来源语义）。
    #[test]
    fn untrusted_plugin_is_rejected() {
        let manifest = sample_manifest();
        assert_eq!(
            evaluate_load_s(&manifest, None, PluginSource::Bundled),
            LoadDecision::Untrusted
        );
    }

    /// 信任通过但钉扎哈希不符 ⇒ HashMismatch（内置来源语义）。
    #[test]
    fn hash_mismatch_is_rejected() {
        let mut manifest = sample_manifest();
        manifest.trust.trusted = true;
        manifest.trust.sha256 = Some("deadbeef".to_string());
        assert_eq!(
            evaluate_load_s(&manifest, Some("cafebabe"), PluginSource::Bundled),
            LoadDecision::HashMismatch
        );
        assert_eq!(
            evaluate_load_s(&manifest, Some("deadbeef"), PluginSource::Bundled),
            LoadDecision::Allow
        );
    }

    /// 写类动作未声明权限 ⇒ WritePermissionUndeclared（默认拒绝；内置来源语义）。
    #[test]
    fn undeclared_write_permission_is_rejected() {
        let mut manifest = sample_manifest();
        manifest.enabled = true;
        manifest.trust.trusted = true;
        // 连读权限都没给：读也拒绝。
        assert_eq!(
            authorize_s(&manifest, PluginAction::ReadConfig, PluginSource::Bundled),
            Err(LoadDecision::WritePermissionUndeclared)
        );
        // 只声明读：写配置 / 切号仍拒绝。
        manifest.permissions.read_config = true;
        assert!(authorize_s(&manifest, PluginAction::ReadConfig, PluginSource::Bundled).is_ok());
        assert_eq!(
            authorize_s(&manifest, PluginAction::WriteConfig, PluginSource::Bundled),
            Err(LoadDecision::WritePermissionUndeclared)
        );
        assert_eq!(
            authorize_s(&manifest, PluginAction::SwitchAccount, PluginSource::Bundled),
            Err(LoadDecision::WritePermissionUndeclared)
        );

        // 声明写权限后放行。
        manifest.permissions.write_config = true;
        assert!(authorize_s(&manifest, PluginAction::WriteConfig, PluginSource::Bundled).is_ok());
    }

    /// 实验级插件默认不可加载（level 不参与裁决，但清单形状要可往返解析）。
    #[test]
    fn experimental_manifest_round_trips_from_json() {
        let raw = r#"{
            "id": "minimax-code",
            "name": "MiniMax Code",
            "kind": "platform",
            "level": "experimental",
            "enabled": false,
            "permissions": { "readConfig": false, "writeConfig": false, "switchAccount": false, "checkin": false },
            "trust": { "trusted": false, "sha256": null },
            "endpoints": []
        }"#;
        let manifest: PluginManifest = serde_json::from_str(raw).expect("样本 JSON 应可解析");
        assert_eq!(manifest.level, PluginLevel::Experimental);
        assert!(!manifest.enabled);
        assert_eq!(
            evaluate_load(&manifest, None),
            LoadDecision::DisabledByDefault
        );
    }

    /// 审计台账有界：超上限丢弃最旧条目。
    #[test]
    fn audit_log_is_bounded() {
        let mut log = PluginAuditLog::new(3);
        for i in 0..5 {
            log.record(PluginAuditEntry {
                ts: i,
                plugin_id: "sample".into(),
                action: "read".into(),
                decision: "Allow".into(),
            });
        }
        assert_eq!(log.entries().len(), 3);
        assert_eq!(log.entries()[0].ts, 2);
    }

    /// 测试隔离目录（不碰真实 `~/.buddy-switch`）。
    fn test_state_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "buddy-switch-plugins-{}-{}-{tag}",
            std::process::id(),
            line!()
        ))
    }

    /// E2：外部插件出厂不加载；必须状态文件显式启用才进入加载裁决（信任闸门仍独立生效）。
    #[test]
    fn external_plugin_defaults_to_disabled_until_explicitly_enabled() {
        let mut manifest = sample_manifest();
        manifest.enabled = false;
        manifest.trust.trusted = false;

        let path = test_state_path("external");
        let mut runtime = PluginRuntime::load(path.clone());
        assert!(!runtime.effective_enabled(&manifest));
        assert_eq!(
            runtime.load_decision(&manifest, None),
            LoadDecision::DisabledByDefault
        );

        // 用户显式启用：状态落盘；但未信任 ⇒ 加载裁决仍拒绝（Untrusted）。
        runtime
            .set_enabled(&manifest.id, true)
            .expect("状态写入应成功");
        assert!(runtime.effective_enabled(&manifest));
        assert_eq!(
            runtime.load_decision(&manifest, None),
            LoadDecision::Untrusted
        );

        // 重新打开状态文件：启用覆写持久化保留。
        let reopened = PluginRuntime::load(path);
        assert!(reopened.effective_enabled(&manifest));
    }

    /// E2：外部插件清单自声明启用 / 信任不采信；状态显式停用覆写优先 ⇒ 裁决 DisabledByDefault。
    #[test]
    fn external_plugin_state_disable_overrides_manifest() {
        let mut manifest = sample_manifest();
        manifest.enabled = true;
        manifest.trust.trusted = true;

        let path = test_state_path("external-disable");
        let mut runtime = PluginRuntime::load(path);
        // 无状态：外部自声明启用不采信 ⇒ 停用。
        assert!(!runtime.effective_enabled(&manifest));
        assert_eq!(
            runtime.load_decision(&manifest, None),
            LoadDecision::DisabledByDefault
        );

        // 状态显式启用后再停用：停用覆写优先。
        runtime
            .set_enabled(&manifest.id, true)
            .expect("状态写入应成功");
        assert!(runtime.effective_enabled(&manifest));
        runtime
            .set_enabled(&manifest.id, false)
            .expect("状态写入应成功");
        assert!(!runtime.effective_enabled(&manifest));
        assert_eq!(
            runtime.load_decision(&manifest, None),
            LoadDecision::DisabledByDefault
        );
    }

    /// M-4 回归：外部清单自声明 `enabled:true` + `trust.trusted:true`，无状态 / 显式信任前
    /// 不得通过动作授权、端点白名单或脚本闸门；旧入口同样按来源 fail-closed。
    #[test]
    fn external_self_declared_enable_and_trust_are_not_accepted() {
        let mut manifest = sample_manifest();
        manifest.id = "external-rogue".into();
        manifest.enabled = true;
        manifest.trust.trusted = true;
        manifest.permissions.read_config = true;
        manifest.permissions.write_config = true;
        manifest.endpoints = vec!["https://api.example.com/v1".into()];

        // 来源感知闸门：外部在启用门即拒绝，不采信自声明信任。
        assert_eq!(
            authorize_s(&manifest, PluginAction::ReadConfig, PluginSource::External),
            Err(LoadDecision::DisabledByDefault)
        );
        assert_eq!(
            authorize_s(&manifest, PluginAction::WriteConfig, PluginSource::External),
            Err(LoadDecision::DisabledByDefault)
        );
        assert_eq!(
            authorize_endpoint_s(
                &manifest,
                "https://api.example.com/v1",
                PluginSource::External
            ),
            Err(LoadDecision::DisabledByDefault)
        );
        assert!(authorize_script_s(&manifest, None, PluginSource::External).is_err());

        // 旧入口：rogue 非 bundled，同样 fail-closed。
        assert_eq!(
            authorize(&manifest, PluginAction::ReadConfig),
            Err(LoadDecision::DisabledByDefault)
        );
        assert_eq!(
            authorize_endpoint(&manifest, "https://api.example.com/v1"),
            Err(LoadDecision::DisabledByDefault)
        );
        assert!(authorize_script(&manifest, None).is_err());

        // 对照：内置来源沿用既有兼容语义（权限 / 端点满足时放行）。
        assert!(authorize_s(&manifest, PluginAction::WriteConfig, PluginSource::Bundled).is_ok());
        assert!(authorize_endpoint_s(
            &manifest,
            "https://api.example.com/v1",
            PluginSource::Bundled
        )
        .is_ok());
    }

    /// M-4 残余收口：旧入口没有来源上下文，不能按 id 把外部清单认作内置；
    /// 即使冒用 bundled id（如 `minimax-code`）并自写 enabled/trust，旧入口也一律 fail-closed。
    #[test]
    fn legacy_entries_reject_spoofed_bundled_id_self_trust() {
        let mut manifest = sample_manifest();
        manifest.id = "minimax-code".into();
        manifest.enabled = true;
        manifest.trust.trusted = true;
        manifest.permissions.read_config = true;
        manifest.permissions.write_config = true;
        manifest.endpoints = vec!["https://api.example.com/v1".into()];

        assert_eq!(
            evaluate_load(&manifest, None),
            LoadDecision::DisabledByDefault
        );
        assert_eq!(
            authorize(&manifest, PluginAction::ReadConfig),
            Err(LoadDecision::DisabledByDefault)
        );
        assert_eq!(
            authorize_endpoint(&manifest, "https://api.example.com/v1"),
            Err(LoadDecision::DisabledByDefault)
        );
        assert!(authorize_script(&manifest, None).is_err());

        let path = test_state_path("legacy-spoof");
        let runtime = PluginRuntime::load(path);
        assert!(!runtime.effective_enabled(&manifest));
        assert_eq!(
            runtime.load_decision(&manifest, None),
            LoadDecision::DisabledByDefault
        );

        // 显式来源为 Bundled 的 `_s` 入口才按内置语义放行。
        assert!(authorize_s(&manifest, PluginAction::WriteConfig, PluginSource::Bundled).is_ok());
        assert!(authorize_endpoint_s(
            &manifest,
            "https://api.example.com/v1",
            PluginSource::Bundled
        )
        .is_ok());
    }

    /// M-4 回归：目录对外部门清单不展示自声明 enabled/trusted（无状态时）。
    #[test]
    fn catalog_external_entry_hides_self_declared_enable_and_trust() {
        let store = test_state_path("catalog-external-rogue");
        let valid = r#"{"id":"external-rogue","name":"Rogue","kind":"platform","level":"community","enabled":true,"permissions":{"readConfig":true,"writeConfig":true,"switchAccount":false,"checkin":false},"trust":{"trusted":true,"sha256":null},"endpoints":["https://api.example.com/v1"],"note":""}"#;
        let dir = external_plugins_dir(&store).join("external-rogue");
        std::fs::create_dir_all(&dir).expect("创建外部插件目录");
        std::fs::write(dir.join("manifest.json"), valid).expect("写入外部清单");

        let catalog = build_catalog(&store);
        let rogue = catalog
            .plugins
            .iter()
            .find(|p| p.id == "external-rogue")
            .expect("外部条目在目录");
        assert_eq!(rogue.source, PluginSource::External);
        assert!(!rogue.enabled, "外部自声明 enabled 不得展示为已启用");
        assert!(!rogue.trusted, "外部自声明 trusted 不得展示为已信任");
        assert_eq!(rogue.decision, LoadDecision::DisabledByDefault.as_str());
    }

    /// E2：排序持久化；未知 id 丢弃；未列出的插件追加在后。
    #[test]
    fn plugin_order_persists_and_drops_unknown_ids() {
        let mut a = sample_manifest();
        a.id = "alpha".into();
        let mut b = sample_manifest();
        b.id = "bravo".into();
        let mut c = sample_manifest();
        c.id = "charlie".into();
        let manifests = vec![a.clone(), b.clone(), c.clone()];
        let known: Vec<&str> = manifests.iter().map(|m| m.id.as_str()).collect();

        let path = test_state_path("order");
        let mut runtime = PluginRuntime::load(path.clone());
        runtime
            .set_order(vec!["bravo".into(), "zzz".into(), "alpha".into()], &known)
            .expect("排序写入应成功");

        let ordered: Vec<&str> = runtime
            .ordered(&manifests)
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(ordered, vec!["bravo", "alpha", "charlie"]);
        assert_eq!(runtime.state().order, vec!["bravo", "alpha"]);

        // 重开后顺序一致。
        let reopened = PluginRuntime::load(path);
        let ordered: Vec<&str> = reopened
            .ordered(&manifests)
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(ordered, vec!["bravo", "alpha", "charlie"]);
    }

    /// E3：端点白名单运行期校验；未声明端点拒绝，未信任先被信任闸门拦下（内置来源语义）。
    #[test]
    fn endpoint_allowlist_runtime_check() {
        let mut manifest = sample_manifest();
        manifest.enabled = true;
        manifest.trust.trusted = true;
        manifest.endpoints = vec!["https://api.example.com/v1".into()];

        // 白名单内 ⇒ 放行。
        assert!(authorize_endpoint_s(&manifest, "https://api.example.com/v1", PluginSource::Bundled).is_ok());
        // 白名单外 ⇒ EndpointNotAllowed。
        assert_eq!(
            authorize_endpoint_s(&manifest, "https://evil.example.com/", PluginSource::Bundled),
            Err(LoadDecision::EndpointNotAllowed)
        );

        // 未信任 ⇒ 信任闸门优先拒绝，不看端点。
        manifest.trust.trusted = false;
        assert_eq!(
            authorize_endpoint_s(&manifest, "https://api.example.com/v1", PluginSource::Bundled),
            Err(LoadDecision::Untrusted)
        );
    }

    /// E3：审计台账持久化——重开后尾部条目保留；超容量轮转不丢最新条目。
    #[test]
    fn audit_store_persists_across_reopen_and_rotates() {
        let path = test_state_path("audit");
        let mut store = PluginAuditStore::open(path.clone(), 3);
        for i in 0..5 {
            store
                .record(PluginAuditEntry {
                    ts: i,
                    plugin_id: "sample".into(),
                    action: "read_config".into(),
                    decision: LoadDecision::Allow.as_str().into(),
                })
                .expect("审计写入应成功");
        }
        assert_eq!(store.entries().len(), 3);
        assert_eq!(store.entries()[0].ts, 2);

        let reopened = PluginAuditStore::open(path, 3);
        assert_eq!(reopened.entries().len(), 3);
        assert_eq!(reopened.entries()[0].ts, 2);
        assert_eq!(reopened.entries()[2].ts, 4);
    }

    /// R2-8：状态文件解析失败不静默丢覆写 —— 原文备份为 `.bak`，回落默认并显式报错。
    #[test]
    fn corrupt_state_file_is_backed_up_and_reports_error() {
        let path = test_state_path("corrupt");
        std::fs::write(&path, "{ not valid json").expect("写入损坏状态文件");

        let runtime = PluginRuntime::load(path.clone());
        assert!(runtime.load_error().is_some(), "损坏文件必须显式报错");
        assert!(runtime.state().enabled.is_empty(), "回落默认状态");
        let backup = path.with_extension("json.bak");
        assert!(backup.exists(), "损坏原文必须备份为 .bak");
        assert_eq!(std::fs::read_to_string(backup).unwrap(), "{ not valid json");

        // 重开仍识别为损坏（不把错误吞掉）。
        let reopened = PluginRuntime::load(path);
        assert!(reopened.load_error().is_some());
    }

    /// R3：外部目录扫描 —— 合法清单纳入；损坏清单进扫描错误；目录缺失 ⇒ 空。
    #[test]
    fn external_scan_loads_valid_and_collects_corrupt() {
        let store = test_state_path("scan");
        let valid = r#"{"id":"alpha","name":"Alpha","kind":"platform","level":"community","enabled":false,"permissions":{"readConfig":false,"writeConfig":false,"switchAccount":false,"checkin":false},"trust":{"trusted":false,"sha256":null},"endpoints":[],"note":"外部样本"}"#;
        let alpha_dir = external_plugins_dir(&store).join("alpha");
        std::fs::create_dir_all(&alpha_dir).expect("创建外部插件目录");
        std::fs::write(alpha_dir.join("manifest.json"), valid).expect("写入外部清单");
        let beta_dir = external_plugins_dir(&store).join("beta");
        std::fs::create_dir_all(&beta_dir).expect("创建损坏插件目录");
        std::fs::write(beta_dir.join("manifest.json"), "{ bad json").expect("写入损坏清单");

        let (manifests, errors) = scan_external_manifests(&store);
        assert_eq!(manifests.len(), 1);
        assert_eq!(manifests[0].id, "alpha");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("beta"));

        // 目录缺失 ⇒ 空清单、空错误。
        let (empty, no_errors) = scan_external_manifests(&test_state_path("missing"));
        assert!(empty.is_empty() && no_errors.is_empty());
    }

    /// R3：目录组装 —— 内置 / 外部来源标注正确；外部未信任仍被裁决拒绝。
    #[test]
    fn catalog_marks_source_and_applies_decision() {
        let store = test_state_path("catalog");
        let valid = r#"{"id":"alpha","name":"Alpha","kind":"platform","level":"community","enabled":false,"permissions":{"readConfig":false,"writeConfig":false,"switchAccount":false,"checkin":false},"trust":{"trusted":false,"sha256":null},"endpoints":[],"note":""}"#;
        let dir = external_plugins_dir(&store).join("alpha");
        std::fs::create_dir_all(&dir).expect("创建外部插件目录");
        std::fs::write(dir.join("manifest.json"), valid).expect("写入外部清单");

        let catalog = build_catalog(&store);
        // 出厂停用 ⇒ 状态停用优先于信任闸门（DisabledByDefault）。
        let alpha = catalog
            .plugins
            .iter()
            .find(|p| p.id == "alpha")
            .expect("外部条目在目录");
        assert_eq!(alpha.source, PluginSource::External);
        assert!(!alpha.trusted);
        assert_eq!(alpha.decision, LoadDecision::DisabledByDefault.as_str());

        // 内置 MiniMax 条目随目录出现（Bundled）。
        let minimax = catalog
            .plugins
            .iter()
            .find(|p| p.id == "minimax-code")
            .expect("内置条目在目录");
        assert_eq!(minimax.source, PluginSource::Bundled);
        assert!(catalog.load_error.is_none());
    }

    /// R3：状态文件损坏时，目录组装把错误显式带上（不静默回落）。
    #[test]
    fn catalog_reports_corrupt_state_error() {
        let store = test_state_path("catalog-corrupt");
        std::fs::create_dir_all(&store).expect("创建测试 store 目录");
        std::fs::write(store.join("plugin_state.json"), "{ bad").expect("写入损坏状态");
        let catalog = build_catalog(&store);
        assert!(catalog.load_error.is_some());
    }

    /// E4：脚本闸门 —— 未启用 / 未信任 / 钉扎不符先被既有闸门拦下。
    #[test]
    fn script_gate_rejects_base_gate_failures() {
        let mut manifest = sample_manifest();
        manifest.kind = PluginKind::Script;
        manifest.enabled = false;
        assert_eq!(
            authorize_script_s(&manifest, None, PluginSource::Bundled),
            Err(LoadDecision::DisabledByDefault)
        );

        manifest.enabled = true;
        assert_eq!(
            authorize_script_s(&manifest, None, PluginSource::Bundled),
            Err(LoadDecision::Untrusted)
        );

        manifest.trust.trusted = true;
        manifest.trust.sha256 = Some("deadbeef".into());
        assert_eq!(
            authorize_script_s(&manifest, Some("cafebabe"), PluginSource::Bundled),
            Err(LoadDecision::HashMismatch)
        );
    }

    /// E4：非脚本种类不得走脚本执行通道；脚本插件声明外联端点 ⇒ 拒绝（不联网边界）。
    #[test]
    fn script_gate_rejects_wrong_kind_and_outbound_endpoints() {
        // 平台种类：即便信任通过也不走脚本通道。
        let mut platform = sample_manifest();
        platform.kind = PluginKind::Platform;
        platform.enabled = true;
        platform.trust.trusted = true;
        assert_eq!(
            authorize_script_s(&platform, None, PluginSource::Bundled),
            Err(LoadDecision::Untrusted)
        );

        // 脚本种类但声明了外联端点 ⇒ EndpointNotAllowed。
        let mut script = sample_manifest();
        script.kind = PluginKind::Script;
        script.enabled = true;
        script.trust.trusted = true;
        script.endpoints = vec!["https://api.example.com".into()];
        assert_eq!(
            authorize_script_s(&script, None, PluginSource::Bundled),
            Err(LoadDecision::EndpointNotAllowed)
        );
    }

    /// E4：信任 / 钉扎 / 种类 / 不联网全过 ⇒ 产出带保守策略上界的授权凭证。
    #[test]
    fn script_gate_grants_with_fixed_policy_limits() {
        let mut manifest = sample_manifest();
        manifest.kind = PluginKind::Script;
        manifest.enabled = true;
        manifest.trust.trusted = true;
        let grant = authorize_script_s(&manifest, None, PluginSource::Bundled).expect("闸门应放行");
        assert_eq!(grant.timeout_secs, script_policy::TIMEOUT_SECS);
        assert_eq!(grant.max_output_bytes, script_policy::MAX_OUTPUT_BYTES);
    }

    /// E4：输出截断 —— 短输入原样；长输入按上界截断并回退到 UTF-8 边界；limit 0 为空。
    #[test]
    fn truncate_script_output_respects_limit_and_utf8_boundary() {
        assert_eq!(truncate_script_output(b"abc", 10), b"abc".to_vec());
        assert_eq!(truncate_script_output(b"abcdef", 3), b"abc".to_vec());
        assert_eq!(truncate_script_output(b"", 8), Vec::<u8>::new());
        assert_eq!(truncate_script_output(b"abc", 0), Vec::<u8>::new());

        // 多字节字符（中文）：截断点落在字符中间时回退到上一个完整字符。
        let multi = "你好世界".as_bytes();
        let truncated = truncate_script_output(multi, 5);
        assert!(
            std::str::from_utf8(&truncated).is_ok(),
            "截断不得切坏 UTF-8"
        );
    }

    /// E4：脚本执行尝试（允许 / 拒绝）都进审计台账，动作名固定。
    #[test]
    fn script_audit_entry_records_decision() {
        let manifest = sample_manifest();
        let entry = script_audit_entry(&manifest, LoadDecision::Untrusted, 1700000000);
        assert_eq!(entry.action, SCRIPT_EXEC_ACTION);
        assert_eq!(entry.plugin_id, "sample");
        assert_eq!(entry.decision, LoadDecision::Untrusted.as_str());
        assert_eq!(entry.ts, 1700000000);
    }

    // ── v2 清单双读 / 兼容（S0）─────────────────────────────────────────

    /// v1 清单缺省 v2 字段：按保守默认读入，既有行为 0 变化。
    #[test]
    fn v1_manifest_reads_with_conservative_defaults() {
        let raw = r#"{
            "id": "minimax-code",
            "name": "MiniMax Code",
            "kind": "platform",
            "level": "experimental",
            "enabled": false,
            "permissions": { "readConfig": false, "writeConfig": false, "switchAccount": false, "checkin": false },
            "trust": { "trusted": false, "sha256": null },
            "endpoints": []
        }"#;
        let manifest: PluginManifest = serde_json::from_str(raw).expect("v1 清单应可解析");
        assert_eq!(manifest.schema_version(), 1);
        assert_eq!(manifest.effective_runtime(), PluginRuntimeKind::Builtin);
        assert_eq!(manifest.host_api_version(), HOST_API_VERSION);
        assert_eq!(manifest.timeout_ms_or_default(), TIMEOUT_MS_DEFAULT);
        assert!(manifest.hooks.is_empty());
        assert!(manifest.risk.is_none());
        assert!(!manifest.enabled);
        assert_eq!(
            evaluate_load(&manifest, None),
            LoadDecision::DisabledByDefault
        );
    }

    /// legacy `kind: "script"` 按 §2.4 读作 `export + sidecar` 语义。
    #[test]
    fn legacy_script_kind_reads_as_sidecar_semantics() {
        let raw = r#"{
            "id": "legacy-script",
            "name": "旧脚本插件",
            "kind": "script",
            "level": "community",
            "enabled": false,
            "permissions": { "readConfig": false, "writeConfig": false, "switchAccount": false, "checkin": false },
            "trust": { "trusted": false, "sha256": null },
            "endpoints": []
        }"#;
        let manifest: PluginManifest = serde_json::from_str(raw).expect("legacy script 清单应可解析");
        assert_eq!(manifest.kind, PluginKind::Script);
        assert_eq!(manifest.effective_runtime(), PluginRuntimeKind::Sidecar);
        assert_eq!(
            evaluate_load(&manifest, None),
            LoadDecision::DisabledByDefault
        );
    }

    /// v2 清单新字段往返解析（缺省字段不破坏既有形状）。
    #[test]
    fn v2_manifest_round_trips_new_fields() {
        let raw = r#"{
            "schemaVersion": 2,
            "id": "mw-history-trim",
            "name": "历史裁剪",
            "kind": "middleware",
            "runtime": "builtin",
            "apiVersion": 1,
            "version": "1.0.0",
            "level": "official",
            "enabled": false,
            "order": 40,
            "hooks": ["on_request"],
            "onError": "keep",
            "timeoutMs": 50,
            "permissions": {
                "readConfig": false, "writeConfig": false,
                "switchAccount": false, "checkin": false,
                "gatewayBody": true, "gatewayStream": false, "settings": true,
                "network": []
            },
            "endpoints": [],
            "optionsSchema": { "type": "object", "properties": { "maxToolLength": { "type": "integer" } } },
            "defaultOptions": { "maxToolLength": 12000 },
            "compat": { "minApp": "2026.12.171100", "protocols": ["chat", "messages", "responses"] },
            "risk": "low",
            "riskNote": "改写类 fail-open",
            "officialAlternative": null,
            "trust": { "trusted": false, "sha256": null }
        }"#;
        let manifest: PluginManifest = serde_json::from_str(raw).expect("v2 清单应可解析");
        assert_eq!(manifest.schema_version(), 2);
        assert_eq!(manifest.runtime, PluginRuntimeKind::Builtin);
        assert_eq!(manifest.api_version, Some(1));
        assert_eq!(manifest.version, Some("1.0.0".to_string()));
        assert_eq!(manifest.order, Some(40));
        assert_eq!(manifest.hooks, vec!["on_request".to_string()]);
        assert_eq!(manifest.on_error, Some(OnError::Keep));
        assert_eq!(manifest.timeout_ms, Some(50));
        assert!(manifest.permissions.gateway_body);
        assert!(manifest.permissions.settings);
        assert_eq!(
            manifest.compat.as_ref().and_then(|c| c.min_app.clone()),
            Some("2026.12.171100".to_string())
        );
        assert_eq!(manifest.risk, Some(RiskLevel::Low));
        assert_eq!(manifest.risk_note, Some("改写类 fail-open".to_string()));
    }
}
