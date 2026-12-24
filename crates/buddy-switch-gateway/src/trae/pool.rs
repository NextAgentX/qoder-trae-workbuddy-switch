//! Trae 网关账号池：从**磁盘上的账号库/冷却/积分缓存**派生可路由账号。
//!
//! ## 为什么池不自己存状态
//!
//! 参考实现的池把 `credits` / `cooldown_until` / `disabled` 全放在内存里，只在启动
//! 时同步一次。在本仓库里这会立刻出问题：Trae 的签到页与网关页读的是**同一批账号**，
//! 若网关只在启动时同步，用户在签到页手动「解除冷却」后网关仍会认为该账号冷却中，
//! 两个页面互相打脸。
//!
//! 因此本池的取值原则是：**每次选号都重新从磁盘派生**，唯一的例外是「选号结果」
//! 这种纯计算产物。写回也走既有通道——
//! [`buddy_switch_core::modules::trae::credits::save_cooldown_for`]，于是冷却状态的
//! 唯一真相是**该产品线自己的**冷却文件（`account_cooldowns.json` /
//! `account_cooldowns.trae_cn.json`），签到页与网关页看到的是同一份。
//!
//! **写读同源**：池构造期固化所属变体（[`TraePool::for_variant`]），写回冷却必须用
//! 该变体选文件——若写成恒定默认变体，CN 账号的冷却会落进 Work 文件、CN 池却读 CN 文件，
//! 死号永不被冷却且被反复选中（「读侧改了、写侧没改」的半成品缺陷）。
//!
//! 代价是每个请求要读 3 个小 JSON（账号库 / 冷却 / 剩余积分）。对本机单用户工具
//! 这是可接受的，且与 WorkBuddy 网关「每请求 `load_accounts_for`」的既有做法一致。

use std::collections::{BTreeMap, HashSet};

use serde_json::{json, Value};

use buddy_switch_core::modules::trae::variant::TraeVariant;
use buddy_switch_core::modules::trae::{account, credits, device};
use buddy_switch_core::modules::upstream::SESSION_DEAD_MARKERS;

use crate::pool::entry::CoolKind;
use crate::pool::entry_like::PoolEntryLike;
use crate::pool::pick::{pick_with_preference, PickPolicy};
use crate::pool::{PoolSummary, UpstreamEvent};

/// 上游错误的治理类别。
///
/// 取值字符串与 [`credits::classify_error`] 的词汇表**逐字一致**，因此可以直接
/// 落进 `account_cooldowns.json`，被签到页原样展示。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraeErrKind {
    /// 不归因于账号（例如「模型配置为空」），不冷却。
    None,
    /// 套餐额度用尽。
    PlanLimit,
    /// 触发限流。
    SoftRate,
    /// 会话失效（上游**真的**作废了会话：`12153` / `Offline user session not found`）。
    ///
    /// 永久禁用。**只有**带作废标记时才该落到这里（见 [`TraeErrKind::AuthRejected`]）。
    SessionDead,
    /// **凭据被拒**（401/403，但响应体里**没有**会话作废标记）。
    ///
    /// ## 为什么必须与 `SessionDead` 分开（issue #108 §P0-B）
    ///
    /// 改造前 401 一律判 `SessionDead` ⇒ `until = 9999999999`（永久）+ 派生 `disabled`
    /// ⇒ 账号进入**静默终态**：不路由、不签到、不解冻、不探测回填。而 401 的绝大多数
    /// 成因是 **access token 过期**，保活刷新一轮就能自愈 —— 把可自愈的问题打成终态，
    /// 用户看到的是「号没坏却再也用不了」，而且重新登录也救不回来（冷却表没人清）。
    ///
    /// 本档的处置与 WorkBuddy 侧 `UpstreamEvent::AuthRejected` **同一口径**：
    /// 换号 + 浅冷却 60 秒，**不计数、不禁用**。
    AuthRejected,
    /// 接口不存在。
    NotFound,
    /// 上游 5xx。
    Server,
    /// 上游 4xx。
    Client,
    /// **调用方**请求体非法（工具定义不合 JSON Schema 等），换号与冷却都没有意义。
    ///
    /// ## 为什么必须与 [`TraeErrKind::Business`] 分开
    ///
    /// Trae 用 `4027` 报「工具定义不是 `type: object` 的 JSON Schema」：
    /// `tool call failed: tools.N.function.parameters must be a JSON Schema of type object`。
    /// 这是**请求体**的问题 —— 换一个账号重发同一个请求体，仍然会拿到同一个 `4027`。
    ///
    /// 改造前它落进 `Business` 兜底档 ⇒ `client_error_of` 归成 `SoftRate` ⇒ 对外
    /// **429 `rate_limit_error`「账号不可用…网关已尝试其它账号」**。客户端把 429 当
    /// 可重试，于是拿着同一个坏 schema 无限重试，用户看到的是「发什么都 429」；
    /// 同时 `cooldown_of(Business)` 还会把好账号冷 5 分钟，把假象放大成「全池不可用」。
    ///
    /// 本档处置：对外 400 `invalid_request_error`（**不可重试**，契约见
    /// `docs/specs/ACCOUNT-FAILOVER.md` §2），并且**不写冷却** —— 账号本身没有错。
    BadRequest,
    /// 会话过期（`1001` / `20101`，issue #154 D5）。
    ///
    /// 对外**默认仍是 429**（与其它「这个号不行了」同口径，见 issue #129），
    /// 但会带 `relogin_required` 标记，让用户知道该重新登录而不是等冷却。
    /// 只有 `api_gateway.json` 显式打开 `auth_401` 时才对外改报 401 —— 401 在客户端
    /// 是**终态**（`AUTH`，渲染成「API 密钥无效」），对 `TraeMerged` 的多号池是错误语义。
    AuthExpired,
    /// 工具历史非法（`11148`，issue #154 D6）。
    ///
    /// 上游报「tool result / tool_call 对不上」—— 这类请求换号重发必然复现，
    /// 所以对外 400 `tool_history_invalid`（不可重试）、**不冷却账号**。
    ToolHistory,
    /// 模型不在当前套餐内（`1005` + `extra.plan`，issue #154 D7）。
    ///
    /// 开关 `plan_limit_model_scope` 打开后才可达：对外 403，**账号不冷却**，
    /// 只把该账号的**这个模型**罚 6 小时（模型级冷却，见 `model_cooldowns`）。
    PlanLimitModel,
    /// **端点级拒绝**（`403 {"code":4011,"message":"access_rejected [U002]"}`，issue #347 第二轮）。
    ///
    /// Trae CN 网关 2026-12-21 起对 `llm_utils_chat` 做端点级拒绝：同一账号的官方客户端
    /// 与 `create_agent_task`（agent v3）仍正常。**不是账号凭据问题** —— 不能归
    /// `AuthRejected` 去 `pause_account`（那会把健康账号判成凭据被拒），也不冷却账号；
    /// 对外 403 `permission_error`（不可重试），请求侧由 `routes` 自动回退 agent v3。
    AccessRejected,
    /// 业务错误码。
    Business,
}

/// 上游 `(code, message)` → **对外**错误形状（issue #129）。
///
/// ## 为什么对外必须换一套形状
///
/// 客户端（DeepSeek Harness 的 `openai-completions` 适配器）**只做文本正则**：
/// `429` / `rate limit` → `RATE_LIMIT`（可重试），`5\d\d` → `SERVER`（可重试），
/// `401|403` → `AUTH`（**终态**，且 UI 渲染成「API 密钥无效」）。
///
/// Trae 的上游码（`1005` 套餐限额、`4008` 限流、`12153` 会话失效）一个都命中不了，
/// 原样透出只会让客户端归成 `PI_AI_ERROR` —— 一次终态，连重试的机会都没有。
/// 而流中途的凭据/额度问题本来可以靠「换号 + 重跑」救回来。
///
/// 因此这里把内部类别**收敛**成三种对外形状（口径与 WorkBuddy 侧
/// [`crate::failover::client_error`] 一致，两处不许分家）。
pub fn client_error_of(code: i64, message: &str) -> crate::failover::ClientError {
    client_error_of_with(code, message, false)
}

/// 带**对外策略**的版本（issue #154 D5）：`auth_401 = true` 时把会话过期改报 401。
///
/// 默认 `false`（见 [`client_error_of`]）—— 401 在客户端是终态，多号池应保持 429 可重试。
pub fn client_error_of_with(
    code: i64,
    message: &str,
    auth_401: bool,
) -> crate::failover::ClientError {
    client_error_of_kind(classify_solo(code, message), auth_401)
}

/// 对外错误策略（issue #154 D5 / D7）。
///
/// 两个开关都来自 `api_gateway.json`，**默认全关**；在入口处取一次快照，
/// 让「HTTP 状态码」「流内错误帧」「请求日志」三处用同一份策略 —— 否则同一个失败
/// 会出现「响应 403、日志记 429」这类自相矛盾。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClientPolicy {
    /// 会话过期是否对外报 401（默认 `false` ⇒ 维持 429 + `relogin_required`）。
    pub auth_401: bool,
    /// 是否按 `extra.plan` 把 `1005` 判成「模型不在套餐」（默认 `false`）。
    pub plan_model_scope: bool,
}

impl ClientPolicy {
    /// 从网关配置取快照。
    pub fn of(config: &super::TraeGatewayConfig) -> Self {
        Self {
            auth_401: config.auth_401,
            plan_model_scope: config.plan_limit_model_scope,
        }
    }
}

/// 带**完整策略**的对外错误（`plan` 是上游 `extra.plan` 的原始证据）。
pub fn client_error_of_plan(
    code: i64,
    message: &str,
    plan: Option<&str>,
    policy: ClientPolicy,
) -> crate::failover::ClientError {
    let kind = classify_solo_with_plan(code, message, plan, policy.plan_model_scope);
    client_error_of_kind(kind, policy.auth_401)
}

/// 带**完整策略**的对外状态码（口径同 [`outward_status`]：`code == 0` 且认不出 ⇒ 502）。
pub fn outward_status_plan(
    code: i64,
    message: &str,
    plan: Option<&str>,
    policy: ClientPolicy,
) -> u16 {
    status_of_kind(
        classify_solo_with_plan(code, message, plan, policy.plan_model_scope),
        code,
        policy,
    )
}

/// 已经分好类时的状态码换算（流式收尾用：类别只算一次）。
pub fn status_of_kind(kind: TraeErrKind, code: i64, policy: ClientPolicy) -> u16 {
    if kind == TraeErrKind::None && code == 0 {
        // 上游没给任何可用信号（典型是空事件流）⇒ 链路故障，让客户端可重试。
        return 502;
    }
    client_error_of_kind(kind, policy.auth_401).status
}

/// [`TraeErrKind`] → **对外**错误形状（[`client_error_of`] 的分类后半段）。
///
/// 单独抽出来，是为了让**已经分好类**的调用方（流式收尾、请求日志）不必
/// 再拿 `(code, message)` 重算一遍 —— 重算时如果丢了 `message`，结果就会和
/// 真正发给客户端的那条不一致。
fn client_error_of_kind(kind: TraeErrKind, auth_401: bool) -> crate::failover::ClientError {
    // ★ 会话过期 + 显式开关：改报 401，并在文案里写明「需重新登录」。
    if auth_401 && kind == TraeErrKind::AuthExpired {
        return crate::failover::ClientError {
            status: 401,
            kind: "authentication_error",
            message: "上游拒绝了凭据：HTTP 401（需重新登录 Trae 客户端 relogin_required）"
                .to_string(),
        };
    }
    // ★ 模型不在套餐内：403 权限域，**不可重试**（换号也没用，要换模型或升级套餐）。
    if kind == TraeErrKind::PlanLimitModel {
        return crate::failover::ClientError {
            status: 403,
            kind: "permission_error",
            message: "该模型不在当前账号的套餐内：HTTP 403".to_string(),
        };
    }
    // ★ issue #347：端点级拒绝（access_rejected）—— 账号没错，换号也没用，不可重试。
    if kind == TraeErrKind::AccessRejected {
        return crate::failover::ClientError {
            status: 403,
            kind: "permission_error",
            message: "上游拒绝了该请求（access_rejected）：请求被端点级拦截，非账号凭据问题"
                .to_string(),
        };
    }
    let event = match kind {
        // 额度/限流/会话失效/凭据被拒/会话过期 ⇒ 统一 429：
        // 对客户端都是「这个号不行了，换一个」。
        // ★ `SessionDead` 也走 429 而不是 401 —— 见 issue #129 §5.2 改动 2。
        TraeErrKind::PlanLimit
        | TraeErrKind::SoftRate
        | TraeErrKind::SessionDead
        | TraeErrKind::AuthRejected
        | TraeErrKind::AuthExpired
        // 未知业务码：换号也可能救（`should_rotate` 对它为真），给可重试更安全。
        | TraeErrKind::Business => UpstreamEvent::SoftRate {
            reset_at_ms: None,
            model_scoped: false,
        },
        TraeErrKind::Server => UpstreamEvent::Server,
        // ★ `BadRequest` / `ToolHistory` 与 `Client` 同档：**调用方**的请求体有问题，
        //   换号救不回来。落到 400 `invalid_request_error`（不可重试）才对，
        //   绝不能伪装成 429。
        TraeErrKind::BadRequest
        | TraeErrKind::ToolHistory
        | TraeErrKind::AccessRejected
        | TraeErrKind::NotFound
        | TraeErrKind::Client
        | TraeErrKind::None => UpstreamEvent::Client,
        // 上面已提前返回。
        TraeErrKind::PlanLimitModel => UpstreamEvent::Client,
    };
    crate::failover::client_error(&event, "", "")
}

/// 流内错误 → **对外** HTTP 状态码。
///
/// 与 [`client_error_of`] 同源，只多一条：`code == 0` 表示「上游没给错误码」
/// （典型是空事件流），它不可能是调用方参数错，只能按链路故障报 502 —— 否则
/// `classify_solo(0, …)` 落到 `None` ⇒ 400，客户端会当成终态不再重试。
///
/// ★ `message` **必须走 [`classify_solo`]**，不能再退化成 `client_error_of(code, "")`：
/// 那样只有 `code` 参与判读，文案兜底分支（如 `must be a json schema` ⇒ `BadRequest`、
/// `quota` ⇒ `SoftRate`）全部失效，同一个失败在 HTTP 响应与请求日志里会给出两个
/// 不同状态码（4027 文案 + `code=0` 时响应 400、日志却记 502）。
pub fn outward_status(code: i64, message: &str) -> u16 {
    outward_status_with(code, message, false)
}

/// 带对外策略的版本（issue #154 D5）：`auth_401 = true` 时会话过期报 401。
pub fn outward_status_with(code: i64, message: &str, auth_401: bool) -> u16 {
    match classify_solo(code, message) {
        // code 0 且文案也认不出类别：上游没给任何可用信号（典型是空事件流），
        // 按链路故障报 502，否则客户端会当成终态不再重试。
        TraeErrKind::None if code == 0 => 502,
        kind => client_error_of_kind(kind, auth_401).status,
    }
}

impl TraeErrKind {
    /// 落盘用的类型名。
    pub fn as_str(self) -> &'static str {
        match self {
            TraeErrKind::None => "None",
            TraeErrKind::PlanLimit => "PlanLimit",
            TraeErrKind::SoftRate => "SoftRate",
            TraeErrKind::SessionDead => "SessionDead",
            TraeErrKind::AuthRejected => "AuthRejected",
            TraeErrKind::NotFound => "NotFound",
            TraeErrKind::Server => "Server",
            TraeErrKind::Client => "Client",
            TraeErrKind::BadRequest => "BadRequest",
            TraeErrKind::AuthExpired => "AuthExpired",
            // 对外 `error.code` 用的就是这个名字：客户端/前端按它显示「工具历史非法」。
            TraeErrKind::ToolHistory => "tool_history_invalid",
            TraeErrKind::PlanLimitModel => "PlanLimitModel",
            TraeErrKind::AccessRejected => "AccessRejected",
            TraeErrKind::Business => "BusinessError",
        }
    }

    /// 是否需要在对外错误里带 `relogin_required` 标记（issue #154 D5）。
    pub fn relogin_required(self) -> bool {
        matches!(self, TraeErrKind::AuthExpired)
    }

    /// 是否永久禁用该账号（只有会话失效如此）。
    pub fn is_permanent(self) -> bool {
        matches!(self, TraeErrKind::SessionDead)
    }
}

/// 按 HTTP 状态码 + **响应体**分类（上游在**建立连接阶段**就失败时使用）。
///
/// ## 为什么必须带 body（issue #108 §P0-B）
///
/// 判定顺序不能反：**先**看 body 里有没有会话作废标记（`12153` /
/// `Offline user session not found`，与 WB 侧同一常量来源
/// [`SESSION_DEAD_MARKERS`]），**再**按状态码归类。
///
/// - 有标记 ⇒ `SessionDead`（永久，需重新登录）；
/// - 裸 401/403（无标记）⇒ `AuthRejected`（浅冷却 60s，可自愈）。
///
/// 改造前 Trae 侧**完全不识别 `12153`**，所以「真正的作废」与「token 过期」只能共用
/// 裸 401 这一个判据 —— 怎么选都错。先补识别，才有资格降级。
/// 端点级拒绝判据（issue #347 第二轮）：`access_rejected`（`4011` / `[U002]`）。
fn is_access_rejected(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("access_rejected") || lower.contains("\"code\":4011")
}

pub fn classify_http(status: u16, body: &str) -> TraeErrKind {
    if SESSION_DEAD_MARKERS
        .iter()
        .any(|marker| body.contains(marker))
    {
        return TraeErrKind::SessionDead;
    }
    // ★ issue #347 第二轮：Trae CN 对 `llm_utils_chat` 的端点级拒绝 ——
    //   `403 {"code":4011,"message":"access_rejected [U002]"}`。账号本身没坏
    //   （官方客户端 / agent v3 同账号可通），不能归 `AuthRejected` 去暂停账号。
    if status == 403 && is_access_rejected(body) {
        return TraeErrKind::AccessRejected;
    }
    match status {
        // 403 与 401 同族：凭据被拒，但未必是终态。
        401 | 403 => TraeErrKind::AuthRejected,
        429 => TraeErrKind::SoftRate,
        404 => TraeErrKind::NotFound,
        code if code >= 500 => TraeErrKind::Server,
        code if code >= 400 => TraeErrKind::Client,
        _ => TraeErrKind::None,
    }
}

/// 按 SOLO 业务错误码 + 文案分类（上游在 **SSE 流内**报错时使用）。
///
/// 顺序有讲究：先看业务码，再看文案兜底，最后才按数字区间归类。把 `1005`（套餐额度）
/// 误判成 `Client` 会让一个额度耗尽的账号在 10 分钟后被反复重试。
pub fn classify_solo(code: i64, message: &str) -> TraeErrKind {
    // ★ issue #108：会话作废标记优先于一切业务码判读 —— 它是**唯一**能把
    //   「真作废」与「token 过期」区分开的证据，放在后面会被 code 分支吞掉。
    if SESSION_DEAD_MARKERS
        .iter()
        .any(|marker| message.contains(marker))
    {
        return TraeErrKind::SessionDead;
    }
    let lower = message.to_lowercase();
    // ★ issue #347 第二轮：端点级拒绝（`4011 access_rejected [U002]`）—— 账号没错，
    //   不冷却、不暂停；单列一档，避免落 `Business` 冷 5 分钟。
    if is_access_rejected(&lower) || code == 4011 {
        return TraeErrKind::AccessRejected;
    }
    // ★ issue #154 D5：会话过期（不是「作废」）—— 浅冷却 + `relogin_required` 标记。
    //   文案兜底只认明确措辞，避免把 `login rate limit` 之类误判成过期。
    if code == 1001
        || code == 20101
        || lower.contains("token expired")
        || lower.contains("session expired")
    {
        return TraeErrKind::AuthExpired;
    }
    // ★ issue #154 D6：工具历史非法（tool call / result 对不上）。换号救不回来。
    if code == 11148
        || lower.contains("tool history")
        || lower.contains("tool_history")
        || lower.contains("tool result not found")
    {
        return TraeErrKind::ToolHistory;
    }
    if code == 1005 || lower.contains("plan") {
        return TraeErrKind::PlanLimit;
    }
    // 模型配置为空是**模型**问题而非账号问题，冷却账号没有意义。
    if code == 4001 || lower.contains("model config is empty") {
        return TraeErrKind::None;
    }
    // ★ 调用方请求体非法：工具定义不是 `type: object` 的 JSON Schema。
    //   换号重发同一个请求体必然复现，因此既不能当限流（会诱导客户端无限重试），
    //   也不能冷却账号（账号没错）。文案兜底是防上游换码，`4027` 才是稳定判据。
    if code == 4027 || lower.contains("must be a json schema") || lower.contains("tool call failed")
    {
        return TraeErrKind::BadRequest;
    }
    if code == 4008
        || lower.contains("quota")
        || lower.contains("exceeded")
        || lower.contains("rate")
    {
        return TraeErrKind::SoftRate;
    }
    match code {
        // 与 `classify_http` 同口径：裸 401/403 是「凭据被拒」，不是「会话作废」。
        401 | 403 => TraeErrKind::AuthRejected,
        429 => TraeErrKind::SoftRate,
        404 => TraeErrKind::NotFound,
        // **只有真正的 HTTP 状态码区间**才映射为 Client / Server。
        // 必须显式写区间上界：`code >= 500` 会把业务码（1005 / 4001 / 1234…）
        // 一并吞成 Server，而业务码恰恰是最需要被单独识别的一类。
        value if (400..500).contains(&value) => TraeErrKind::Client,
        value if (500..600).contains(&value) => TraeErrKind::Server,
        0 => TraeErrKind::None,
        // 4245（企业 console 不可聊 → consumer 回退）默认仍落此兜底档；开关打开后由
        // [`enterprise_4245_consumer_fallback`] 在 routes 侧独立接管，见该函数文档。
        _ => TraeErrKind::Business,
    }
}

/// 带 `extra.plan` 的分类（issue #154 D7）。
///
/// 只有「`1005` 类套餐错误 + 上游明确给了 `extra.plan` + 开关打开」才升级为
/// [`TraeErrKind::PlanLimitModel`]（403 + 模型级 6h）。任一条件缺失都保持原判 ——
/// 没有 `plan` 证据时，`1005` 仍可能是**整号**额度用尽，只罚模型会漏掉死号。
pub fn classify_solo_with_plan(
    code: i64,
    message: &str,
    plan: Option<&str>,
    model_scope: bool,
) -> TraeErrKind {
    let kind = classify_solo(code, message);
    if kind == TraeErrKind::PlanLimit
        && model_scope
        && plan.is_some_and(|plan| !plan.trim().is_empty())
    {
        return TraeErrKind::PlanLimitModel;
    }
    kind
}

// ===========================================================================
// B04（docs/history/trae-plugin-audit-2026-12-07.md §B04）：上游业务码 4245
// 「企业 console 不能聊 → 回退 consumer」的**分类层**。
//
// 为什么是独立类别而不是给 [`TraeErrKind`] 加变体
// ------------------------------------------------
// 本任务约束「只改 pool.rs」。`TraeErrKind` 在仓库里有多处**穷尽 match、无通配臂**：
//   - 本文件 `client_error_of_kind` / `as_str` / `cooldown_of`；
//   - `crates/buddy-switch-gateway/src/model_probe.rs` 的 `probe_state_of_trae`
//     （约 636–665 行，`match kind { ... }` 无 `_` 臂）。
// 新增枚举变体会让这些 match 全部编译失败，而改 model_probe.rs 超出本轮范围。
// 因此这里用**独立类型** [`EnterpriseConsoleFallback`] 承载 4245，不碰 `TraeErrKind`。
// 日后若决定并入 `TraeErrKind`，必须同步给上述所有穷尽 match（至少 model_probe.rs）补臂。
//
// 默认关闭（env 开关）
// --------------------
// `BUDDY_SWITCH_TRAE_4245_CONSUMER_FALLBACK` 取 `1/on/true/yes`（trim + ASCII 小写）才开启，
// 默认 off。**off 时 [`classify_enterprise_4245`] 恒返回 `None`**，routes 侧继续走
// `classify_solo_with_plan`：4245 不命中任何显式分支，落到 `TraeErrKind::Business`
// （`cooldown_of(Business) = ("BusinessError", 300)`），与改造前**逐字一致**。
// 开关只决定「分类器是否识别 4245」；真正的跨池 consumer 重放还要 routes 侧钩子
// （见 [`EnterpriseConsoleFallback`] 文档），本轮不改 routes.rs。
//
// 不猜上游报文
// ------------
// 本机没有 4245 的真实响应样本（是否 `code=4245`、message 文案、是否带 model/plan 字段
// 均未知）。因此识别**只认稳定数字码 `code == 4245`**，`message` 保留入参但显式忽略，
// 不做文案猜测；也**绝不写死任何企业 host**（回退目标由 routes 侧从现有
// [`TraeVariant`] / 区域与配置派生）。
// ===========================================================================

/// 打开 4245 → consumer 回退分类的环境变量（默认关，理由见上方模块注释）。
pub const ENV_ENTERPRISE_4245_CONSUMER_FALLBACK: &str = "BUDDY_SWITCH_TRAE_4245_CONSUMER_FALLBACK";

/// B04 记录的上游业务码：企业 console 不可聊（真机报文形态待验证，见上方模块注释）。
pub const ENTERPRISE_CONSOLE_UNAVAILABLE_CODE: i64 = 4245;

/// 4245 归出的**独立错误类别**（不并入 [`TraeErrKind`]，理由见上方模块注释）。
///
/// 目前只有一个语义：**该账号/变体走的是企业 console，当前不能聊，应回退到 consumer 池**。
///
/// # routes 侧需要的钩子（本轮**不改 routes.rs**，仅在此固化契约）
///
/// pool.rs 只提供「可复算的分类 + 冷却契约 + 单测」。要让 consumer 回退真正闭环，
/// `crates/buddy-switch-gateway/src/trae/routes.rs` 还需要以下钩子（行号以 2026-12-07
/// 并行 WIP 为准，后续可能移动，按函数名定位）：
///
/// 1. **分类点（两处，与 `classify_solo_with_plan` 并列调用）**
///    - `settle`（流式收尾，约 1816 行；分类在约 1846 行）：在现有
///      `let kind = classify_solo_with_plan(...)` 之后再调
///      [`enterprise_4245_consumer_fallback`]。命中 `Some` 时：
///      - **不要**走 `apply_error(.., TraeErrKind::Business, ..)` 的 300s 账号冷却
///        （[`enterprise_4245_cooldown_pair`] 给出 0 秒契约）；
///      - 可把 `UpstreamFailure.code` 标成 [`EnterpriseConsoleFallback::as_str`]
///        （`UpstreamFailure` 是 routes 私有结构，pool.rs 无法直接构造）。
///    - `record_stream_error`（流内失败构造 `UpstreamFailure`，约 1928 行；分类约 1937 行）：
///      同样并列调用；命中时 `status_of_kind` 仍可按原 `kind` 给对外状态，
///      但 `code` 应带上本类别稳定串，供轮换循环识别。
///    - `settle_failure`（非流式失败日志，约 1978 行）**仅落日志**，不分类、不冷却，无需改动。
///
/// 2. **轮换循环的跨池重放分支（在现有 terminal 判定**之前**）**
///    - 流式预检循环 `stream_chat`（约 1046 行；`AttemptResult::Failed` 与 terminal
///      判定在约 1091–1102 行）；
///    - 非流式循环 `aggregate_payload`（约 1214 行；预检 terminal 约 1249–1257 行，
///      流内失败 terminal 名单约 1294–1299 行）。
///    命中本类别时，**不要**像 `BadRequest` / `ToolHistory` / `PlanLimitModel` 那样
///    `break`，也不要只在同一 `variant` 池内换号；而应：
///    - 从 `state.pools`（`HashMap<TraeVariant, TraePool>`）中选**另一个 consumer 变体池**
///      重放同一请求体；目标变体由现有 [`TraeVariant`] / 区域与网关配置派生
///      （例如企业 console 变体 → 对应 consumer/国际变体），**禁止在 pool.rs/routes.rs
///      写死企业 host 或域名**；
///    - 重放前按 consumer 变体改写 `model` / function 名等变体相关字段（沿用现有
///      payload 适配层，不新增硬编码）；
///    - 每个请求**最多一次**跨池跳变（带 `consumer_fallback_attempted` 哨兵），
///      防止企业 ↔ consumer 之间来回跳变形成循环；跳变后仍失败则按普通失败收尾。
///
/// 3. **SSE 首字节时序（流式透明重放的硬约束）**
///    - `stream_chat` 在 `AttemptResult::Ok` 后立即 `tokio::spawn(sse::stream_convert …)`
///      并把 `rx` 交给 `sse_response`（约 1123–1182 行），首字节发出后无法透明重放；
///      流中途的 4245 只会在 `settle` 里被事后分类。
///    - 因此流式 consumer 回退必须在**首事件之前**判定：放在 `attempt_once`
///      （约 1517 行）/ `chat_once_for_account`（约 1696 行）的出站阶段，或在
///      `sse::stream_convert`（`crates/buddy-switch-gateway/src/trae/sse.rs`）里缓冲
///      首个错误帧再决定。后者需要改 `sse.rs`，**超出本轮「只改 pool.rs」范围**，
///      需另开任务。非流式 `aggregate_payload` 在响应头发出前即可重放，闭环成本最低。
///
/// 4. **若日后把本类别并入 [`TraeErrKind`]**：必须同步给 `model_probe.rs` 的
///    `probe_state_of_trae` 穷尽 match，以及本文件 `client_error_of_kind` / `as_str` /
///    `cooldown_of` 补臂；在那之前保持独立类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnterpriseConsoleFallback {
    /// 企业 console 不可聊 → 回退到 consumer 变体池。
    ConsumerFallback,
}

impl EnterpriseConsoleFallback {
    /// 稳定类别串（可进 `UpstreamFailure.code` / 日志 / 前端识别）。
    pub fn as_str(self) -> &'static str {
        match self {
            EnterpriseConsoleFallback::ConsumerFallback => "enterprise_console_consumer_fallback",
        }
    }

    /// 是否需要 routes 侧执行 consumer 跨池回退。
    pub fn needs_consumer_fallback(self) -> bool {
        matches!(self, EnterpriseConsoleFallback::ConsumerFallback)
    }
}

/// 读取 env 开关（`1/on/true/yes`，trim + ASCII 小写；默认关）。
///
/// 布尔解析与 `effort::injection_enabled`（`crates/buddy-switch-gateway/src/trae/effort.rs`）
/// 同形。
pub fn enterprise_4245_consumer_fallback_enabled() -> bool {
    enterprise_4245_enabled_from(
        std::env::var(ENV_ENTERPRISE_4245_CONSUMER_FALLBACK)
            .ok()
            .as_deref(),
    )
}

/// 纯函数版开关解析，便于单测：`None` / 空串 / 非真值一律 `false`。
pub fn enterprise_4245_enabled_from(raw: Option<&str>) -> bool {
    matches!(
        raw.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1" | "on" | "true" | "yes")
    )
}

/// 4245 分类核心（纯函数，不读 env）。
///
/// - `enabled == false`：恒返回 `None`（默认关，行为与改造前一致）；
/// - `enabled == true` 且 `code == 4245`：返回 [`EnterpriseConsoleFallback::ConsumerFallback`]；
/// - 其余 code（含 4244 / 4246 / 0 / 1005 等）一律 `None`。
///
/// `message` **保留但显式忽略**：本机无 4245 真机报文样本，不猜文案、不做子串匹配；
/// 待样本到位后若确有稳定文案特征，再在本函数内以「code 优先 + 文案佐证」的方式扩展。
pub fn classify_enterprise_4245(
    code: i64,
    message: &str,
    enabled: bool,
) -> Option<EnterpriseConsoleFallback> {
    // 显式忽略 message：见函数文档（无样本，不猜上游语义）。
    let _ = message;
    if enabled && code == ENTERPRISE_CONSOLE_UNAVAILABLE_CODE {
        Some(EnterpriseConsoleFallback::ConsumerFallback)
    } else {
        None
    }
}

/// 读 env 的便捷入口：开关打开且 `code == 4245` 时返回类别，否则 `None`。
///
/// routes 侧在 `settle` / `record_stream_error` 与 `classify_solo_with_plan` 并列调用即可；
/// 分类结果只代表「该走 consumer 回退」，**不直接触发任何冷却或换池动作**（钩子见
/// [`EnterpriseConsoleFallback`] 文档）。
pub fn enterprise_4245_consumer_fallback(
    code: i64,
    message: &str,
) -> Option<EnterpriseConsoleFallback> {
    classify_enterprise_4245(code, message, enterprise_4245_consumer_fallback_enabled())
}

/// 4245 的冷却契约：**账号级 0 秒、不做模型级冷却**。
///
/// 返回 `(落盘类型名, 冷却秒数)`，形状与 [`cooldown_of`] 对齐，便于 routes 侧在需要时
/// 复用 `apply_error` / `save_cooldown` 通道。
///
/// ## 为什么是 0 秒（不做账号级冷却）
///
/// 4245 的语义是「**企业 console 这条产品线当前不能聊，应回退 consumer**」，它既不是
/// 凭据失效（区别于 401 / `12153` 的 [`TraeErrKind::AuthRejected`] /
/// [`TraeErrKind::SessionDead`]），也不是该账号在所有模型上额度耗尽（区别于 `1005` 的
/// [`TraeErrKind::PlanLimit`]）。对账号写冷却会：
/// 1. 误伤该账号在**其他模型 / consumer 变体**上的可用性（企业 console 不可聊 ≠ 账号坏了）；
/// 2. 冷却本身**无法触发跨池回退**——回退必须由 routes 轮换循环显式跳变到另一个
///    consumer 变体池（见 [`EnterpriseConsoleFallback`] 文档第 2 点）。
///
/// 因此 0 秒。在 `apply_error` → `save_cooldown_with_credential_for` 路径里，0 秒等价于
/// 「**不新增冷却，并清掉该账号此前残留的同类型记录**」（与 [`TraeErrKind::BadRequest`]、
/// [`TraeErrKind::ToolHistory`] 同机制，见 [`cooldown_of`]）。**不要**复用
/// `cooldown_of(TraeErrKind::Business)` 的 300 秒——那会把「企业 console 不可用」误判成
/// 账号业务错误并冷 5 分钟，且同样不会触发 consumer 回退。
///
/// ## 为什么暂不做模型级冷却
///
/// 模型级冷却依赖稳定的「账号 + 模型」键：[`TraePool::limit_model`] 对空 `model` 直接
/// `return`，且只在 `model_cooldowns` 里按模型落盘。但 4245 真机报文（是否带 `model` /
/// `extra.plan`、是否绑定特定模型）**本机无样本**；在没有证据证明 4245 绑定某个模型前，
/// 写模型级 6h 冷却属于无证据猜测，可能把该账号在其他模型上的正常服务误罚。
///
/// 待真机样本证明「4245 稳定绑定某模型」后，可再评估「**模型级短冷却 + 跨池 consumer
/// 回退**」的组合；在此之前保持 0 秒、不写模型冷却。
pub fn enterprise_4245_cooldown_pair() -> (&'static str, i64) {
    ("EnterpriseConsole", 0)
}

/// 池中一个账号的可路由视图。
#[derive(Debug, Clone)]
pub struct TraePoolEntry {
    pub uid: String,
    pub name: String,
    /// 已剥离 `Cloud-IDE-JWT ` 前缀的裸令牌。
    pub jwt: String,
    pub device_id: String,
    pub machine_id: String,
    pub credits: Option<f64>,
    pub credits_expire_at: Option<i64>,
    /// 会话失效 → 永久禁用（与签到侧 `SessionDead` 语义一致）。
    pub disabled: bool,
    pub cooldown_until: i64,
    pub cooldown_reason: String,
    /// **模型级**冷却（issue #154 D7）：`model → until(毫秒)`。
    ///
    /// 与账号级冷却分开：套餐限的是「这个模型」，整号仍能用别的模型 ——
    /// 用账号级 6h 会把一个好号白关半天。持久化在冷却文件的 `model_cooldowns` 键
    /// （见 [`credits::save_model_cooldown_for`]），池每次重建时按 uid 继承。
    pub model_cooldowns: std::collections::HashMap<String, i64>,
    /// 冷却类别（供共用选号内核判定「硬冷却不兜底」）。
    ///
    /// 由冷却文件的 `type` 映射：`PlanLimit`（套餐额度用尽）⇒ `Hard`，
    /// 其余（限流 / 4xx / 5xx）⇒ `Soft`，`SessionDead` ⇒ `None`
    /// （它已由 `disabled` 表达为终态，再算冷却会重复计数）。
    ///
    /// 与 WorkBuddy 的语义对齐：额度类冷却期间强试**必然再失败**且浪费一次上游调用，
    /// 因此不参与「全冷却兜底」。
    pub cool_kind: Option<CoolKind>,
    /// 最近被选中时刻（毫秒；`0` = 从未）。
    ///
    /// ★ 安全审计 P1-5：**现在跨请求保留**（[`TraePool::sync_for`] 会按 uid 继承）。
    /// 改造前每次重建都归零，于是「顺序」档退化成「永远选 uid 最小的那个」。
    pub last_used_ms: i64,
    /// 选中单调序号（**跨请求保留**，理由同上）。
    pub used_seq: u64,
}

impl TraePoolEntry {
    /// 该账号在 `now` 时刻是否可用。
    pub fn healthy(&self, now: i64) -> bool {
        !self.disabled && (self.cooldown_until == 0 || now >= self.cooldown_until)
    }

    /// 积分是否已过期（`expire_at` 缺失或为 0 视为「无过期时间」，不算过期）。
    pub fn credits_expired(&self, now: i64) -> bool {
        self.credits_expire_at
            .map(|expire| expire > 0 && expire < now)
            .unwrap_or(false)
    }

    /// 是否零积分（`None` 表示未知，不因此排除）。
    pub fn no_credits(&self) -> bool {
        self.credits.map(|value| value <= 0.0).unwrap_or(false)
    }

    /// 不可路由的原因；`None` 表示可用。
    pub fn rejection(&self, now: i64) -> Option<&'static str> {
        if self.disabled {
            Some("会话失效（需重新登录）")
        } else if self.cooldown_until > now {
            Some("冷却中")
        } else if self.credits_expired(now) {
            Some("积分已过期")
        } else if self.no_credits() {
            Some("零积分")
        } else {
            None
        }
    }
}

/// 选中的账号（携带出站所需的全部凭据）。
#[derive(Debug, Clone)]
pub struct PickedTraeAccount {
    pub uid: String,
    pub name: String,
    pub jwt: String,
    pub device_id: String,
    pub machine_id: String,
}

/// 账号池。
///
/// 每个池**绑定唯一的产品线变体**（[`Self::variant`]）：账号库 / 冷却 / 剩余积分
/// 都按该变体分家。变体在构造期固化（[`Self::for_variant`]），并在 [`Self::sync_for`]
/// 中以入参校正一次——因此「池的变体」只有一个来源，**不可能**出现「池是 CN、
/// 写盘却是 Work」这种读写分离。
#[derive(Debug, Default)]
pub struct TraePool {
    entries: Vec<TraePoolEntry>,
    /// 本池所属的产品线变体。冷却写回（[`Self::apply_error`]）据此选文件。
    variant: TraeVariant,
    /// 选号单调序号（供共用内核的 LRU 语义使用）。
    ///
    /// ⚠️ 池每次 `sync_for` 重建条目，但 `pick_seq` **不重置** —— 它是进程内的
    /// 单调计数，重置会让 LRU 比较失去意义。
    pick_seq: u64,
}

/// 把上一轮条目的选号序号继承到新条目上，并返回**对齐后的 `pick_seq`**。
///
/// ## 为什么必须独立成纯函数（可单测）
///
/// `sync_for` 需要读账号库（文件），而这条继承逻辑是最容易被「重建时忘了带」的地方 ——
/// 出错的症状是「顺序档又退回按 uid 升序」，且只有连发两个请求才看得出来。
/// 抽出来之后单测能直接钉住它，不必搭文件夹具。
///
/// `pick_seq` 必须**不小于**任何已用序号：共用内核的 `mark_selected` 会
/// `pick_seq += 1` 再写进条目，若起点落后于历史值，新选中的号会与历史条目并列。
fn inherit_order(
    entries: &mut [TraePoolEntry],
    previous: &std::collections::HashMap<String, (u64, i64)>,
) -> u64 {
    for entry in entries.iter_mut() {
        if let Some((seq, at)) = previous.get(&entry.uid) {
            entry.used_seq = *seq;
            entry.last_used_ms = *at;
        }
    }
    entries
        .iter()
        .map(|entry| entry.used_seq)
        .max()
        .unwrap_or(0)
}

impl TraePool {
    /// 新建空池（默认变体；首次 [`Self::sync_for`] 前为空）。
    pub fn new() -> Self {
        Self::for_variant(TraeVariant::default())
    }

    /// 新建属于**指定变体**的空池。
    ///
    /// 变体在构造期固化：`apply_error` 依据它选冷却文件。配合 `sync_for` 的校正，
    /// 保证写入侧（冷却落哪个文件）与读取侧（`entries_for` / `load_*_for`）永远同源。
    pub fn for_variant(variant: TraeVariant) -> Self {
        Self {
            entries: Vec::new(),
            variant,
            pick_seq: 0,
        }
    }

    /// 从**指定变体**的磁盘数据重建池。返回条目数。
    ///
    /// 顺序沿用账号库顺序（用户可见顺序），不排序——`pick` 的择优逻辑与顺序无关。
    ///
    /// ## 为什么必须带 `variant`
    ///
    /// 两条产品线的账号库 / 冷却 / 剩余积分**各自分家**（`*_for(variant)`）。
    /// 改造前这里只读默认变体（`account::entries()` = `entries_for(TraeWork)`），
    /// 于是**只装 Trae CN 账号的用户网关池恒为空、`pick` 永远返回 `None`、调用必然失败**——
    /// 这就是本次「池按变体分家」要修掉的既有功能洞。
    ///
    /// **设备标识不需要分家**：`device::derive(uid)` 是 uid 的纯函数、与变体无关，
    /// 因此这里直接用 `device::derive`，无需 `ensure_for_variant`。
    pub fn sync_for(&mut self, variant: TraeVariant) -> usize {
        // 以入参校正本池变体：即使该池此前由别的路径以默认值创建，这里也保证
        // 「读哪条线」与「写哪条线」一致（`apply_error` 依据 `self.variant` 落盘）。
        self.variant = variant;
        let remaining = credits::load_remaining_for(variant);
        let cooldowns = credits::load_cooldowns_for(variant);

        // ★★ 安全审计 P1-5：**选号序号必须跨请求保留**。
        //
        // `sync_for` 每个请求都会整体重建 `entries`。改造前重建时把 `used_seq` 一律
        // 置 0 ⇒ 共用内核的「顺序」档（`PickMode::Sequential`，语义是「粘住最近用过的
        // 那个号」）在 Trae 侧退化成「永远选 uid 最小的那个」—— 而 Trae 页面上
        // 摆着这一档（issue #102 的功能在这里名不副实）。
        //
        // 按 uid 继承，与 Qoder 侧的做法一致（`qoder/pool.rs::sync_for`）。
        let previous_order: std::collections::HashMap<String, (u64, i64)> = self
            .entries
            .iter()
            .map(|entry| (entry.uid.clone(), (entry.used_seq, entry.last_used_ms)))
            .collect();

        // 账号库按**区域**分家（见 `core::modules::trae::region`）：国内两个产品线标识
        // 读到的是**同一本**库。这里显式传 `variant.region()`，让"按区域取号"这件事
        // 在调用点就看得见，而不是靠 `*_for(variant)` 内部的隐式折算。
        self.entries = account::entries_for_region(variant.region())
            .into_iter()
            .map(|(uid, raw)| {
                // ★★ issue #108 §P0-A：冷却记录必须**自证它判的是哪一份凭据**。
                //
                // 否则会出现最坏的一种不一致：卡片（走 `account_view`）已经因指纹不符而
                // 显示正常，池这边却仍把它 `disabled` ⇒ 界面说「可用」、网关永远不选它。
                // 判定与视图必须同源，故这里用同一个 `matches_credential`。
                let credential_exp =
                    buddy_switch_core::modules::trae::jwt::parse(&raw.jwt).exp_timestamp;
                let cooldown = cooldowns
                    .cooldowns
                    .get(&uid)
                    .filter(|entry| entry.matches_credential(credential_exp));
                let device = device::derive(&uid);
                TraePoolEntry {
                    jwt: clean_jwt(&raw.jwt),
                    device_id: device.device_id,
                    // `x-machine-id` 用与 session-id 不同的 salt 派生，避免两个字段撞车。
                    machine_id: device::rand_hex_salted(64, "mach", Some(&uid)),
                    name: if raw.name.trim().is_empty() {
                        uid.clone()
                    } else {
                        raw.name.clone()
                    },
                    credits: remaining.credits.get(&uid).copied(),
                    credits_expire_at: remaining.expire_times.get(&uid).copied(),
                    disabled: cooldown
                        .map(|entry| entry.error_type == "SessionDead")
                        .unwrap_or(false),
                    // ★ issue #270：`RefreshDead` 是「续期凭据死了」，**不是**「现在别打
                    // 上游」—— 这份 JWT 在 `exp` 之前照常可用，网关没理由放弃它。
                    // 因此既不派 `disabled`（只认 `SessionDead`），也不把 until 带进来：
                    // 否则 `until = 9999999999` 会被共用选号内核当成永久冷却，
                    // 界面说「可用」、网关永远不选它（与 issue #108 同一类不一致）。
                    cooldown_until: cooldown
                        .filter(|entry| entry.error_type != credits::REFRESH_DEAD)
                        .map(|entry| entry.until)
                        .unwrap_or(0),
                    cooldown_reason: cooldown
                        .map(|entry| entry.reason.clone())
                        .unwrap_or_default(),
                    // 模型级冷却按 uid 从冷却文件继承；**落盘是 Unix 秒**，
                    // 池内统一用毫秒（见 `model_cool_expiry_ms`）⇒ 这里换算一次。
                    model_cooldowns: cooldowns
                        .model_cooldowns
                        .get(&uid)
                        .map(|models| {
                            models
                                .iter()
                                .map(|(model, until)| (model.clone(), until.saturating_mul(1000)))
                                .collect()
                        })
                        .unwrap_or_default(),
                    cool_kind: cooldown.and_then(|entry| match entry.error_type.as_str() {
                        // 会话失效已由 `disabled` 表达为终态，再标冷却会重复计数。
                        "SessionDead" => None,
                        // 续期凭据失效不影响本轮请求（JWT 还有效），不能算冷却。
                        credits::REFRESH_DEAD => None,
                        // 套餐额度用尽：强试必然再失败且浪费一次上游调用 ⇒ 硬冷却。
                        "PlanLimit" => Some(CoolKind::Hard),
                        // 限流 / 4xx / 5xx：值得再试一次 ⇒ 软冷却。
                        _ => Some(CoolKind::Soft),
                    }),
                    // 默认 0（从未用过）；若池里已有同 uid 的历史条目，
                    // 下面会按 uid 继承 —— 见本函数开头的说明。
                    last_used_ms: 0,
                    used_seq: 0,
                    uid,
                }
            })
            .filter(|entry| !entry.jwt.is_empty())
            .collect();

        // 继承历史选号序号（见本函数开头的说明）。
        self.pick_seq = inherit_order(&mut self.entries, &previous_order);

        // 惰性清理已过期的模型级冷却：冷却文件只增不清，不在这里修剪的话，
        // 每次 `sync_for` 都会把早已解冻的模型再读回来（只是不会拦住选号）。
        let now_ms = buddy_switch_core::modules::config::now_ms();
        for entry in &mut self.entries {
            entry.prune_model_cooldowns(now_ms);
        }

        self.entries.len()
    }

    /// 当前条目（只读）。
    pub fn entries(&self) -> &[TraePoolEntry] {
        &self.entries
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 选号：走**共用选号内核**（与 WorkBuddy 同一套算法），并支持「指定账号」。
    ///
    /// ## 与旧实现的语义对齐
    ///
    /// 旧实现是「**积分到期时间最近的优先**，同到期则积分多的优先」。共用内核的四因子
    /// 权重里没有「到期时间」这一维，因此由 [`TraePoolEntry::expiring_credits`] 把它
    /// 映射成「到期紧迫度」喂给 `expiring_weight` 项 —— 映射规则见该方法文档。
    ///
    /// ★ 这是**降级映射，不是等价替换**：紧迫度高的账号权重更大，但短名单内仍有
    /// 加权抽签的随机性，因此不再是旧实现那种严格字典序。
    ///
    /// ## 已知降级（缺数据走中性默认，见 [`crate::pool::entry_like`]）
    ///
    /// - `in_flight` 恒 0 ⇒ 在途限流不生效；
    /// - 无成本观测 ⇒ 成本分层恒为 `Unknown`（不产生过滤）。
    ///
    /// ## 指定账号
    ///
    /// 本池的排除表作用域键（`trae:<variant>`）。
    fn exclusion_scope(&self) -> String {
        format!("trae:{}", self.variant.as_str())
    }

    /// 用户显式排除的 uid 集合（管理面视图与选号共用同一份读口）。
    fn excluded_map(&self) -> std::collections::BTreeMap<String, String> {
        crate::pool::exclusions::load_for(&self.exclusion_scope())
    }

    /// `preferred_uid` 可用则优先选中；**不可用则回落到通用选号** ——
    /// 偏好是优化而非约束，绝不因为偏好账号不可用就拒绝服务。
    pub fn pick(
        &mut self,
        now: i64,
        tried: &HashSet<String>,
        preferred_uid: Option<&str>,
        // ★ issue #76：本密钥的允许名单（`None` = 全部账号）。
        //   分组已由调用方展开成 uid（Trae 的分组是 `groupId`，池不认识分组概念）。
        allowed: Option<&HashSet<String>>,
    ) -> Option<PickedTraeAccount> {
        self.pick_for_model(now, tried, preferred_uid, allowed, "")
    }

    /// 带**模型**的选号（issue #154 D7）：模型级冷却要按本次请求的模型判定。
    ///
    /// 为什么单独开一个方法而不改 [`Self::pick`] 的签名：调用点里绝大多数是
    /// 「不看模型」的场景（状态页、诊断、测试），加必填参数只会制造噪声；
    /// 只有真正发请求的那一处需要模型维度。
    pub fn pick_for_model(
        &mut self,
        now: i64,
        tried: &HashSet<String>,
        preferred_uid: Option<&str>,
        allowed: Option<&HashSet<String>>,
        model: &str,
    ) -> Option<PickedTraeAccount> {
        // 共用内核按 `BTreeMap<uid, E>` 组织候选；池本身用 `Vec`（沿用账号库顺序，
        // 供展示层直接遍历），故这里临时构造一份候选表。
        // 条目只有几十个，clone 的代价可忽略，换来的是**选号算法只有一份实现**。
        let mut candidates: BTreeMap<String, TraePoolEntry> = self
            .entries
            .iter()
            .map(|entry| (entry.uid.clone(), entry.clone()))
            .collect();

        // `now` 是 Unix 秒（沿用本模块既有口径），共用内核要求毫秒 ⇒ 在此换算。
        let seed = (now.max(0) as u64) ^ self.pick_seq;
        // 用户显式排除的账号：**硬约束**，选号 / 兜底 / 偏好一律跳过。
        // scope 键按变体分家（`trae:trae_work` / `trae:trae_cn` / `trae:global` …）——
        // 两条产品线的账号库本就分家，排除表也必须分家。
        let excluded = crate::pool::exclusions::uid_set(&format!("trae:{}", self.variant.as_str()));
        // 偏好值里可能装着**策略哨兵**（`__max_credits__` / `__random__`）——
        // 那是前端同一张池卡的下拉选项，必须在这里解释成策略，否则：
        // - 当成 uid ⇒ 一个不存在的号，静默回落到加权（「按积分择优」变成假开关）；
        // - 只认 `__auto__` ⇒ 用户在 Trae 页选了随机也没人理。
        let (mode, preferred_uid) = crate::pool::parse_preferred(preferred_uid);
        let input = crate::pool::PickInput {
            realm: None,
            model,
            tried,
            excluded: &excluded,
            allowed,
            mode,
            seed,
        };
        let uid = pick_with_preference(
            &mut candidates,
            &mut self.pick_seq,
            &trae_pick_policy(),
            now.saturating_mul(1000),
            &input,
            preferred_uid,
        )?;

        // ★★ 安全审计 P1-5：**把选号的副作用写回池**。
        //
        // `candidates` 是临时表，`mark_selected` 改的是它的 `used_seq` / `last_used_ms`；
        // 不回写的话，连「请求内」都不保留 —— 顺序档每次都要从零重新决定「最近用过谁」。
        if let Some(selected) = candidates.get(&uid) {
            if let Some(entry) = self.entries.iter_mut().find(|entry| entry.uid == uid) {
                entry.used_seq = selected.used_seq;
                entry.last_used_ms = selected.last_used_ms;
            }
        }

        self.account_for(&uid)
    }

    /// 把「这个账号 + 这个模型」罚到 `until`（Unix 秒），并**落盘**（跨请求保留）。
    ///
    /// issue #154 D7：套餐限额通常只限某个模型 —— 只罚模型，不关整号。
    /// 写入与账号级冷却共用一份冷却文件（`model_cooldowns` 键），
    /// 因此签到页「解除冷却」会一并清掉它（见 `credits::clear_cooldown_for`）。
    pub fn limit_model(&mut self, uid: &str, model: &str, until: i64) {
        let model = model.trim();
        if model.is_empty() || until <= 0 {
            return;
        }
        credits::save_model_cooldown_for(self.variant, uid, model, until);
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.uid == uid) {
            entry
                .model_cooldowns
                .insert(model.to_string(), until.saturating_mul(1000));
        }
    }

    /// 按 **uid 直取**单个账号的出站凭据（**不选号、不写池**）。
    ///
    /// ## 与 [`Self::pick`] 的区别（限流探测的硬约束）
    ///
    /// `pick` 会做可用性择优与偏好回落 —— 偏好账号**不可用时它会换一个号**
    /// （见 `pick_with_preference`）。而限流探测的「一格」必须只打**指定**的那个 uid，
    /// 否则结果会**归因到别的账号**上。故探测走本函数：命中不到就返回 `None`
    /// （调用方据此记 `skipped`），绝不换号。
    ///
    /// **只读**：不写冷却文件、不推进 `pick_seq`、不改任何条目。
    pub fn account_for(&self, uid: &str) -> Option<PickedTraeAccount> {
        self.entries
            .iter()
            .find(|entry| entry.uid == uid)
            .map(|entry| PickedTraeAccount {
                uid: entry.uid.clone(),
                name: entry.name.clone(),
                jwt: entry.jwt.clone(),
                device_id: entry.device_id.clone(),
                machine_id: entry.machine_id.clone(),
            })
    }

    /// 记录一次上游错误：写回**本池所属变体**的冷却文件，并就地更新内存视图。
    ///
    /// `TraeErrKind::None` 不落盘（既不加冷却也不清冷却）——它是「与账号无关」的
    /// 失败，写进去只会污染状态。
    ///
    /// ★ `TraeErrKind::BadRequest` **要走完流程**：它的冷却秒数是 0，落到
    /// `save_cooldown_with_credential_for` 会命中「0 = 清掉旧记录」分支。调用方参数
    /// 错不该新增冷却，但顺手清掉该账号此前残留的判定是安全的（账号本身没错）。
    pub fn apply_error(&mut self, uid: &str, kind: TraeErrKind, reason: &str) -> bool {
        if matches!(kind, TraeErrKind::None) {
            return false;
        }
        let (error_type, cooldown_seconds) = cooldown_of(kind);
        // 关键：按**本池变体**写回冷却（`self.variant`）。若改回无变体的 `save_cooldown`，
        // 会恒定写默认产品线，导致 CN 账号的冷却落进 Work 文件、CN 池读 CN 文件读不到，
        // 死号永不被冷却且被反复选中——正是「读侧改了、写侧没改」的半成品缺陷。
        // ★ issue #108 §P0-A：写入时记下**这次判定所依据的** JWT `exp`。
        //   凭据被换掉（重新登录 / 续期 / 手动粘贴）后，这条记录会自动失效，
        //   无需那六个出口各自去清冷却。
        let credential_exp = self
            .entries
            .iter()
            .find(|entry| entry.uid == uid)
            .and_then(|entry| {
                buddy_switch_core::modules::trae::jwt::parse(&entry.jwt).exp_timestamp
            });
        credits::save_cooldown_with_credential_for(
            self.variant,
            uid,
            error_type,
            cooldown_seconds,
            reason,
            credential_exp,
        );

        let now = chrono::Local::now().timestamp();
        for entry in self.entries.iter_mut().filter(|entry| entry.uid == uid) {
            if kind.is_permanent() {
                entry.disabled = true;
                entry.cooldown_until = 9_999_999_999;
            } else if cooldown_seconds > 0 {
                entry.cooldown_until = now + cooldown_seconds;
                entry.cooldown_reason = reason.to_string();
            }
        }
        kind.is_permanent()
    }

    /// 记录一次成功：只清冷却，不动账号可用性。
    ///
    /// **不**在这里 `clear_cooldown`：一次成功不代表套餐额度已恢复（`PlanLimit` 冷却
    /// 是有意为之），真正的解冻交给 `credits::refresh_all_remaining` 的自动解冻逻辑。
    pub fn note_success(&mut self, uid: &str) {
        // 内存视图与磁盘一致：成功不清冷却，但也不留下过期的冷却时间。
        let now = chrono::Local::now().timestamp();
        for entry in self.entries.iter_mut().filter(|entry| entry.uid == uid) {
            if entry.cooldown_until != 0 && entry.cooldown_until <= now {
                entry.cooldown_until = 0;
                entry.cooldown_reason.clear();
            }
        }
    }

    /// 池状态摘要。
    /// 五态计数（形状与 WorkBuddy 侧 [`crate::pool::Pool::summary`] 同源，
    /// 两侧管理面共用同一张「账号池」卡）。
    pub fn summary(&self, now: i64) -> PoolSummary {
        let mut summary = PoolSummary {
            total: self.entries.len(),
            ..PoolSummary::default()
        };
        let excluded = self.excluded_map();
        for entry in &self.entries {
            // ★ 排除优先于一切：它决定「能不能被选中」，因此必须从 `available` 里扣掉
            //   （否则卡片说「N 可用」而实际少一个 —— 数字与事实不符）。
            if excluded.contains_key(&entry.uid) {
                summary.excluded += 1;
            } else if entry.disabled {
                summary.disabled += 1;
            } else if entry.cooldown_until > now {
                summary.cooling += 1;
            } else if entry.credits_expired(now) {
                summary.expired += 1;
            } else if entry.no_credits() {
                summary.zero_credits += 1;
            } else {
                summary.available += 1;
            }
            summary.total_credits += entry.credits.unwrap_or(0.0);
        }
        summary.total_credits = (summary.total_credits * 100.0).round() / 100.0;
        summary
    }

    /// 账号明细（camelCase，与 Trae 模块其余线上形态一致）。
    pub fn status_list(&self, now: i64) -> Vec<Value> {
        let excluded_map = self.excluded_map();
        self.entries
            .iter()
            .map(|entry| {
                let excluded = excluded_map.get(&entry.uid);
                let status = if excluded.is_some() {
                    "excluded"
                } else if entry.disabled {
                    "disabled"
                } else if entry.cooldown_until > now {
                    "cooling"
                } else if entry.credits_expired(now) {
                    "expired"
                } else if entry.no_credits() {
                    "no_credits"
                } else {
                    "available"
                };
                let cooling = entry.cooldown_until > now;
                json!({
                    "uid": entry.uid,
                    "name": entry.name,
                    "status": status,
                    "credits": entry.credits,
                    "creditsExpireAt": entry.credits_expire_at,
                    "cooling": cooling,
                    // ★ 冷却三件套只在**真的冷却 / 禁用**时给（与 WorkBuddy 侧 `Pool::status_list`
                    //   同一规则、同一张前端卡）。`cooldown_until` / `cooldown_reason` 是在
                    //   `sync_for` 里从落盘冷却文件**原样拷来**的，不做到期门控就会把一条
                    //   早已过期的冷却当成当前原因复述出去（徽标=可用、旁边写着限流原因）。
                    "cooldownUntil": if cooling && entry.cooldown_until > 0 {
                        Some(entry.cooldown_until)
                    } else {
                        None
                    },
                    // `SessionDead` 走 `disabled`（终态），其原因是**禁用原因**而非冷却原因，
                    // 因此判据是 `cooling || disabled`，不能只判 `cooling`。
                    "cooldownReason": if (cooling || entry.disabled) && !entry.cooldown_reason.is_empty() {
                        Some(entry.cooldown_reason.clone())
                    } else {
                        None
                    },
                    "disabled": entry.disabled,
                    // 用户显式排除（硬约束）。前端据此标「已排除」并禁掉「指定」。
                    "excluded": excluded.is_some(),
                    "excludedNote": excluded
                        .cloned()
                        .filter(|note| !note.is_empty()),
                    "deviceIdMasked": mask_device(&entry.device_id),
                })
            })
            .collect()
    }

    /// 诊断：每个账号为什么不能路由。用于「no healthy account」的排查。
    pub fn diagnose(&self, now: i64) -> Vec<String> {
        self.diagnose_for(now, None)
    }

    /// 逐账号诊断；`allowed` 生效时**只列这把 Key 允许用的账号**（issue #76）。
    ///
    /// 白名单用户看到的必须是「我允许用的那几个号」为什么不可用 —— 把全池
    /// 12 个号的原因堆给他，等于让他去修一堆本来就不许用的账号。
    pub fn diagnose_for(&self, now: i64, allowed: Option<&HashSet<String>>) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| match allowed {
                Some(only) => only.contains(&entry.uid),
                None => true,
            })
            .map(|entry| {
                let reason = entry.rejection(now).unwrap_or("可用");
                let credits = entry
                    .credits
                    .map(|value| format!("{value:.0}"))
                    .unwrap_or_else(|| "未知".to_string());
                let tail = entry
                    .uid
                    .get(entry.uid.len().saturating_sub(8)..)
                    .unwrap_or("");
                format!("{}({tail}:{reason},积分={credits})", entry.name)
            })
            .collect()
    }
}

/// Trae 侧的选号策略参数。
///
/// ★ `expiring_weight` 刻意**高于积分项上限（10.0）**：旧实现的语义是
/// 「**先看到期时间**，再看积分」。若紧迫度权重低于积分项，一个积分很多但一年后
/// 才到期的账号就会压过明天到期的账号 —— 等于把「先用掉快过期的额度」这条核心
/// 语义丢掉，而这恰恰是用户最在意的行为。
///
/// 其余项按「Trae 没有对应数据」置零，避免引入无判据的噪声（见模块文档的降级说明）。
fn trae_pick_policy() -> PickPolicy {
    PickPolicy {
        // Trae 没有「快过期积分的绝对值」概念 ⇒ 该项不启用，改由 `expiry_urgency` 承载。
        expiring_weight: 0.0,
        // ★ 必须**大于积分项上限（10.0）**：旧实现的语义是「先看到期时间，再看积分」。
        // 若该权重不足，一个积分多但一年后才到期的账号会压过明天到期的账号 ——
        // 等于把「先用掉快过期的额度」这条核心语义丢掉。
        expiry_urgency_weight: 50.0,
        // 无使用记录 ⇒ 闲置补偿会给所有账号同样的分，纯噪声。
        idle_weight_per_hour: 0.0,
        idle_weight_max: 0.0,
        // 无 `last_used_ms` 记录 ⇒ 防惊群无判据，0 表示不启用。
        min_pick_gap_ms: 0,
        // 无成本账本 ⇒ TTL 置 0，观测立即过期，分层恒为 Unknown。
        model_cost_ttl_ms: 0,
        // 无在途统计 ⇒ 0 表示不限。
        max_in_flight: 0,
        max_in_flight_global: 0,
        // ★ 严格择优：Trae 账号通常只有两三个，且旧实现是**确定性**的字典序择优。
        // 加权抽签会把「先用掉快过期额度」变成「约 60% 概率用掉它」，用户不可预期 ——
        // 这正是 issue #6 想解决的那类诉求。防惊群在 Trae 侧本来就无效
        // （`last_used_ms` 不跨请求保留），因此这里没有损失。
        deterministic: true,
    }
}

/// [`PoolEntryLike`] 实现：Trae 侧缺的数据一律**中性降级**。
///
/// ★ 降级的方向必须是「像没有证据」，不是「像证据指向坏结果」——
/// 否则某个账号会**静默地永远选不上**。具体取舍见 [`crate::pool::entry_like`] 的契约。
impl PoolEntryLike for TraePoolEntry {
    fn uid(&self) -> &str {
        &self.uid
    }

    fn credits(&self) -> i64 {
        // 共用内核用 i64；Trae 的积分是 f64（如 3618.69）。取整不影响相对大小，
        // 而相对大小才是权重唯一用到的信息。
        self.credits.unwrap_or(0.0) as i64
    }

    /// Trae 没有「快过期积分的绝对值」概念（只有单一到期时刻）⇒ `0`。
    ///
    /// 「还有多久到期」由 [`TraePoolEntry::expiry_urgency`] 表达 —— 两者分工见
    /// [`crate::pool::entry_like`] 的契约说明。
    fn expiring_credits(&self, _now_ms: i64) -> i64 {
        0
    }

    /// 到期紧迫度：**把旧实现的「积分到期最近优先」语义搬到这里**。
    ///
    /// ## 为什么用对数映射
    ///
    /// 线性映射（`1 - remaining/HORIZON`）无法区分「1 分钟后到期」与「1 天后到期」——
    /// 在一年尺度下两者的相对差小到可以忽略，紧迫度差不足 0.004，乘以任何合理权重
    /// 都压不过积分项（上限 10.0），旧语义照样丢失。
    ///
    /// 因此按「距到期的**数量级**」取对数：`1 分钟 → ≈1.0`、`1 天 → ≈0.56`、
    /// `1 年 → ≈0.0`（曲线本体在 [`crate::pool::pick::expiry_urgency_ms`]，
    /// 与 WorkBuddy 共用 —— 两边必须同一把尺子）。配合
    /// `expiry_urgency_weight = 50.0`，「一分钟 vs 一天」的权重差约 20 分，
    /// 稳稳压过积分差异。
    ///
    /// 无到期时间返回 `0`（对应旧语义「无到期时间的排在有到期时间的之后」）。
    fn expiry_urgency(&self, now_ms: i64) -> f64 {
        let credits = self.credits.unwrap_or(0.0);
        let Some(expire_secs) = self.credits_expire_at else {
            return 0.0;
        };
        if credits <= 0.0 || expire_secs <= 0 {
            return 0.0;
        }
        // 字段单位是 Unix 秒，契约为毫秒 —— 在这里换算，不外泄到算法。
        crate::pool::pick::expiry_urgency_ms(expire_secs.saturating_mul(1000), now_ms)
    }

    /// Trae 侧没有成功率统计 ⇒ 返回中性 `0.0`（内核据此给中性权重 1.5）。
    fn success_ema(&self) -> f64 {
        0.0
    }

    /// 同上：**不能**返回 1.0，那会让账号被当成「一直在失败」而永久压制。
    fn error_ema(&self) -> f64 {
        0.0
    }

    fn last_used_ms(&self) -> i64 {
        self.last_used_ms
    }

    fn used_seq(&self) -> u64 {
        self.used_seq
    }

    /// Trae 侧无在途统计 ⇒ `0`（不触发在途限流）。
    fn in_flight(&self) -> i64 {
        0
    }

    /// Trae 池本身已按产品线变体分家，池内不再按区域过滤。
    fn realm(&self) -> Option<crate::pool::RealmTag> {
        None
    }

    fn is_disabled(&self) -> bool {
        self.disabled
    }

    fn cool_expiry_ms(&self) -> i64 {
        // 字段单位是 Unix 秒，契约为毫秒。
        if self.cooldown_until > 0 {
            self.cooldown_until.saturating_mul(1000)
        } else {
            0
        }
    }

    fn is_hard_cooled(&self, now_ms: i64) -> bool {
        self.cool_kind == Some(CoolKind::Hard) && now_ms < self.cool_expiry_ms()
    }

    fn healthy_for_request(&self, now_ms: i64, model: &str) -> bool {
        // 账号级判据复用既有的 `rejection` —— 它是「为什么不可路由」的**唯一来源**，
        // 展示层（诊断/状态列表）与选号必须共用同一套条件，否则会出现
        // 「界面说可用、选号却跳过」这类不报错的不一致。
        // ★ 模型级：命中未到期的模型冷却同样不可用（issue #154 D7）。
        self.rejection(now_ms / 1000).is_none() && self.model_cool_expiry_ms(model) <= now_ms
    }

    /// 模型级冷却的解冻时刻（毫秒）。字段为空模型时返回 `0`（只看账号维度）。
    fn model_cool_expiry_ms(&self, model: &str) -> i64 {
        if model.is_empty() {
            return 0;
        }
        self.model_cooldowns.get(model).copied().unwrap_or(0)
    }

    /// 惰性清理已过期的模型级冷却。
    fn prune_model_cooldowns(&mut self, now_ms: i64) {
        self.model_cooldowns.retain(|_, until| *until > now_ms);
    }

    /// Trae 无实测成本账本 ⇒ `0.0`（分层恒为 `Unknown`）。
    fn cost_per_1k(&self, _now_ms: i64, _model: &str, _ttl_ms: i64) -> f64 {
        0.0
    }

    /// Trae 无实测成本账本 ⇒ `Unknown`（保留「值得一试」的语义，不产生过滤）。
    fn cost_tier(&self, _now_ms: i64, _model: &str, _ttl_ms: i64) -> crate::pool::entry::CostTier {
        crate::pool::entry::CostTier::Unknown
    }

    fn mark_picked(&mut self, now_ms: i64, seq: u64) {
        self.last_used_ms = now_ms;
        self.used_seq = seq;
    }

    fn mark_probed(&mut self, now_ms: i64) {
        self.last_used_ms = now_ms;
    }
}

/// 剥掉 `Cloud-IDE-JWT ` 前缀并去掉首尾空白。
///
/// 账号库里两种形态都可能存在（OAuth 登录存裸 token，手工粘贴常带前缀），
/// 上游只接受裸 token，因此这一步必须在出站前统一。
pub fn clean_jwt(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix("Cloud-IDE-JWT ")
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

/// 设备标识脱敏：只留首尾各 4 位。
fn mask_device(device_id: &str) -> String {
    if device_id.len() <= 8 {
        return device_id.to_string();
    }
    format!("{}…{}", &device_id[..4], &device_id[device_id.len() - 4..])
}

/// 错误类别 → `(落盘类型名, 冷却秒数)`。
///
/// 秒数沿用 Trae 账号模块的经验值：`-1` 表示永久。
///
/// ★ issue #108：`SessionDead` 仍然永久（**真**会话作废，短冷却只会反复撞墙）；
/// 但 401/403 已经改由 [`TraeErrKind::AuthRejected`] 承担，浅冷却 60 秒、不禁用 ——
/// 与 WorkBuddy 侧 `AUTH_REJECT_COOLDOWN_MS` 对齐。改造前那段「401 是凭据失效，
/// 短冷却只会让它被反复重试」的注释针对的是**裸 401 被当成终态**这个前提，
/// 该前提现在由「先识别 12153」取代，注释一并改写以免与新语义冲突。
fn cooldown_of(kind: TraeErrKind) -> (&'static str, i64) {
    match kind {
        TraeErrKind::None => ("None", 0),
        TraeErrKind::PlanLimit => ("PlanLimit", 43_200),
        TraeErrKind::SoftRate => ("SoftRate", 60),
        TraeErrKind::AuthRejected => ("AuthRejected", 60),
        TraeErrKind::SessionDead => ("SessionDead", -1),
        TraeErrKind::NotFound => ("NotFound", 60),
        TraeErrKind::Server => ("Server", 600),
        TraeErrKind::Client => ("Client", 600),
        // 0 秒 = 不冷却：`save_cooldown_with_credential_for` 见到 0 会**删掉**旧记录，
        // 于是调用方参数错既不加冷却，还能顺手清掉该账号此前残留的判定。
        TraeErrKind::BadRequest => ("BadRequest", 0),
        // 会话过期：浅冷却 60s（多试几个号），对外仍是 429 + `relogin_required`。
        TraeErrKind::AuthExpired => ("AuthExpired", 60),
        // 工具历史非法：调用方的错，0 秒 ⇒ 不冷却（并清掉残留判定）。
        TraeErrKind::ToolHistory => ("tool_history_invalid", 0),
        // 模型不在套餐内：账号没错 ⇒ 不冷却，改由模型级 6h（`limit_model`）。
        TraeErrKind::PlanLimitModel => ("PlanLimitModel", 0),
        // 端点级拒绝（issue #347）：账号没错 ⇒ 0 秒不冷却（并清掉残留判定）。
        TraeErrKind::AccessRejected => ("AccessRejected", 0),
        TraeErrKind::Business => ("BusinessError", 300),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(uid: &str, credits: Option<f64>, expire_at: Option<i64>) -> TraePoolEntry {
        TraePoolEntry {
            uid: uid.to_string(),
            name: uid.to_string(),
            jwt: format!("jwt-{uid}"),
            device_id: "000000000000001".to_string(),
            machine_id: "0".repeat(64),
            credits,
            credits_expire_at: expire_at,
            disabled: false,
            cooldown_until: 0,
            cooldown_reason: String::new(),
            model_cooldowns: std::collections::HashMap::new(),
            cool_kind: None,
            last_used_ms: 0,
            used_seq: 0,
        }
    }

    fn pool_with(entries: Vec<TraePoolEntry>) -> TraePool {
        let mut pool = TraePool::for_variant(TraeVariant::default());
        pool.entries = entries;
        pool
    }

    /// ★★ 安全审计 P1-5：`sync_for` 重建条目时**必须继承**选号序号。
    ///
    /// 这是顺序档真正失效的**主要原因**：`pick` 的写回只活到下一次 `sync_for`，
    /// 而 Trae 每个请求都会 sync 一次 ⇒ 不继承就等于每次请求都从零开始。
    ///
    /// 变异验证：删掉 `sync_for` 里的 `inherit_order(...)` 调用（或让它返回 0）⇒ 红。
    #[test]
    fn sync_inherits_the_order_state_and_realigns_pick_seq() {
        let mut entries = vec![
            entry("uid-a", Some(1.0), None),
            entry("uid-b", Some(1.0), None),
            entry("uid-c", Some(1.0), None),
        ];
        let mut previous = std::collections::HashMap::new();
        previous.insert("uid-a".to_string(), (7_u64, 1_234_i64));
        previous.insert("uid-b".to_string(), (3_u64, 999_i64));

        let seq = inherit_order(&mut entries, &previous);
        assert_eq!(entries[0].used_seq, 7, "历史序号必须继承");
        assert_eq!(entries[0].last_used_ms, 1_234);
        assert_eq!(entries[1].used_seq, 3);
        assert_eq!(entries[2].used_seq, 0, "没有历史记录的号保持 0");
        assert_eq!(
            seq, 7,
            "`pick_seq` 必须追上历史最大值，否则新选中会与历史并列"
        );

        // 反向对照：历史里有、账号库里已没有的 uid 不该把 `pick_seq` 抬到 99
        //（那会让序号凭空跳一大截，虽然无害但没有依据）。
        previous.insert("uid-deleted".to_string(), (99_u64, 0));
        let seq = inherit_order(&mut entries, &previous);
        assert_eq!(seq, 7, "{seq}");
        assert!(
            !entries.iter().any(|entry| entry.uid == "uid-deleted"),
            "已删除的账号不该被「复活」进池里"
        );
    }

    /// ★★ 安全审计 P1-5：「顺序」档在 Trae 上必须**真的粘住**最近用过的号。
    ///
    /// 改造前有两个原因让它名不副实：
    /// ① [`TraePool::sync_for`] 每请求重建 `entries`，`used_seq` 一律归零；
    /// ② [`TraePool::pick`] 把 entries clone 进临时表，`mark_selected` 的写回随函数
    ///    返回丢弃 —— 连**请求内**都不保留。
    ///
    /// 于是这一档退化成「永远选 uid 最小的号」，而 Trae 页面下拉里摆着它（issue #102）。
    ///
    /// 变异验证：去掉 `pick` 里的回写 ⇒ 第二条断言红；去掉 `sync_for` 里的继承 ⇒
    /// 第三条断言红。
    #[test]
    fn sequential_sticks_to_the_last_used_account_across_picks() {
        let mut pool = pool_with(vec![
            entry("uid-a", Some(10.0), None),
            entry("uid-b", Some(10.0), None),
        ]);
        let tried = HashSet::new();
        let now = 1_700_000_000_i64;

        // ① 第一次：冷启动按 uid 序取最小。
        let first = pool
            .pick(now, &tried, Some("__sequential__"), None)
            .expect("必须能选出账号")
            .uid;
        assert_eq!(first, "uid-a");

        // ② 副作用必须写回池（改造前写进了临时表就丢了）。
        let used = pool
            .entries()
            .iter()
            .find(|entry| entry.uid == first)
            .map(|entry| entry.used_seq)
            .unwrap_or(0);
        assert!(
            used > 0,
            "选中后 `used_seq` 必须大于 0，否则「最近用过谁」这个信息根本不存在"
        );

        // ③ 第二次：顺序档必须粘住**刚刚用过的那个**，而不是又回到 uid 序的第一个。
        let second = pool
            .pick(now + 60, &tried, Some("__sequential__"), None)
            .expect("必须能选出账号")
            .uid;
        assert_eq!(
            second, first,
            "顺序档的语义是「粘住最近使用的账号」，第二次必须还是它"
        );

        // ④ 让 a 冷却后，必须换到 b（证明「粘住」不是「永远只选它」）。
        if let Some(entry) = pool.entries.iter_mut().find(|entry| entry.uid == "uid-a") {
            entry.cooldown_until = now + 3_600;
        }
        let third = pool
            .pick(now + 120, &tried, Some("__sequential__"), None)
            .expect("a 冷却后必须能换到 b")
            .uid;
        assert_eq!(third, "uid-b");
    }

    #[test]
    fn clean_jwt_strips_prefix_and_whitespace() {
        assert_eq!(clean_jwt("Cloud-IDE-JWT abc"), "abc");
        assert_eq!(clean_jwt("  Cloud-IDE-JWT  abc  "), "abc");
        assert_eq!(clean_jwt("abc"), "abc");
        assert_eq!(clean_jwt("   "), "");
    }

    /// ★★ issue #108 §P0-B：**先识别 `12153`，再降级裸 401**。
    ///
    /// 两条断言必须同批存在，缺一条都会把修复做反：
    /// - 裸 401/403 不得判成永久失效（否则「token 过期」被打成终态，重登也救不回）；
    /// - 带作废标记的 401 **必须**判成永久失效（否则真作废会被当可自愈，反复撞墙）。
    #[test]
    fn classify_http_separates_session_dead_from_plain_401() {
        // ① 裸 401/403 ⇒ 浅冷却档，`is_permanent()` 必须为假。
        assert_eq!(classify_http(401, ""), TraeErrKind::AuthRejected);
        assert_eq!(classify_http(403, ""), TraeErrKind::AuthRejected);
        assert!(
            !classify_http(401, "").is_permanent(),
            "裸 401 不得是终态：access token 过期可自愈"
        );
        // ② 带作废标记 ⇒ 永久档，与状态码无关（上游也可能用 200/400 返回）。
        for body in [
            r#"{"code":12153,"message":"Offline user session not found"}"#,
            r#"{"code":0,"message":"12153"}"#,
        ] {
            assert_eq!(
                classify_http(401, body),
                TraeErrKind::SessionDead,
                "带作废标记必须判永久：{body}"
            );
            assert!(classify_http(400, body).is_permanent(), "{body}");
        }
        // ③ 其余家族不变。
        assert_eq!(classify_http(429, ""), TraeErrKind::SoftRate);
        assert_eq!(classify_http(404, ""), TraeErrKind::NotFound);
        assert_eq!(classify_http(500, ""), TraeErrKind::Server);
        assert_eq!(classify_http(503, ""), TraeErrKind::Server);
        assert_eq!(classify_http(400, ""), TraeErrKind::Client);
        assert_eq!(classify_http(200, ""), TraeErrKind::None);

        // ④ 冷却时长：浅档 60s、永久档 -1（`-1` 是落盘的「永久」语义）。
        assert_eq!(cooldown_of(TraeErrKind::AuthRejected), ("AuthRejected", 60));
        assert_eq!(cooldown_of(TraeErrKind::SessionDead), ("SessionDead", -1));
    }

    /// ★ issue #347 第二轮：`403 {"code":4011,"message":"access_rejected [U002]"}` 是
    /// Trae CN 对 `llm_utils_chat` 的**端点级**拒绝 —— 不是账号凭据问题：
    /// 单列 `AccessRejected`（不冷却、不永久），裸 403 的旧判读不受影响。
    #[test]
    fn access_rejected_403_is_its_own_non_account_kind() {
        let body = r#"{"code":4011,"message":"access_rejected [U002]"}"#;
        assert_eq!(classify_http(403, body), TraeErrKind::AccessRejected);
        assert!(!classify_http(403, body).is_permanent());
        assert_eq!(
            cooldown_of(TraeErrKind::AccessRejected),
            ("AccessRejected", 0),
            "端点级拒绝不冷却账号"
        );
        // 流内同码同文案同判读。
        assert_eq!(
            classify_solo(4011, "access_rejected [U002]"),
            TraeErrKind::AccessRejected
        );
        // 对外：403 permission_error（不可重试），但账号不被禁。
        let error = client_error_of(4011, "access_rejected [U002]");
        assert_eq!(error.status, 403);
        assert_eq!(error.kind, "permission_error");
        // 其它 403（无 access_rejected 标记）仍是 AuthRejected。
        assert_eq!(classify_http(403, "forbidden"), TraeErrKind::AuthRejected);
        assert_eq!(classify_http(401, body), TraeErrKind::AuthRejected);
    }

    #[test]
    fn classify_solo_prefers_business_codes_over_ranges() {
        // 1005 必须归为套餐限额，而不是被当成 Client。
        assert_eq!(classify_solo(1005, ""), TraeErrKind::PlanLimit);
        // 4001 是模型配置问题，不该冷却账号。
        assert_eq!(classify_solo(4001, ""), TraeErrKind::None);
        assert_eq!(classify_solo(0, "model config is empty"), TraeErrKind::None);
        // ★ 4027 是**调用方**请求体非法（工具定义不是 type: object 的 JSON Schema），
        //   既不是限流也不是账号问题：归 `BadRequest`，对外 400 且不冷却。
        //   回归防线：它曾落进 `Business` 兜底档 → `SoftRate` → 对外 429「账号不可用」，
        //   于是客户端拿着同一个坏 schema 无限重试，表现为「发什么都 429」。
        assert_eq!(classify_solo(4027, ""), TraeErrKind::BadRequest);
        assert_eq!(
            classify_solo(
                0,
                "tool call failed: tools.0.function.parameters must be a JSON Schema of type object"
            ),
            TraeErrKind::BadRequest,
            "文案兜底：上游换码时仍要认得出这类失败"
        );
        // 4008 是限流，短冷却。
        assert_eq!(classify_solo(4008, ""), TraeErrKind::SoftRate);
        assert_eq!(classify_solo(0, "Quota exceeded"), TraeErrKind::SoftRate);
        assert_eq!(classify_solo(0, "rate limit"), TraeErrKind::SoftRate);
        // 裸 401 走浅冷却档；带作废标记才是永久档（issue #108）。
        assert_eq!(classify_solo(401, ""), TraeErrKind::AuthRejected);
        assert_eq!(
            classify_solo(0, "Offline user session not found"),
            TraeErrKind::SessionDead
        );
        assert_eq!(classify_solo(500, ""), TraeErrKind::Server);
        assert_eq!(classify_solo(400, ""), TraeErrKind::Client);
        assert_eq!(classify_solo(0, ""), TraeErrKind::None);
        assert_eq!(classify_solo(1234, ""), TraeErrKind::Business);
        // 区间边界：只有 4xx/5xx 才是 Client / Server，600 起是业务码。
        assert_eq!(classify_solo(499, ""), TraeErrKind::Client);
        assert_eq!(classify_solo(500, ""), TraeErrKind::Server);
        assert_eq!(classify_solo(599, ""), TraeErrKind::Server);
        assert_eq!(classify_solo(600, ""), TraeErrKind::Business);
        // 业务码即使落在 4xx/5xx 之外的高位，也不能被吞成 Server。
        assert_eq!(
            classify_solo(1005, "plan limit exceeded"),
            TraeErrKind::PlanLimit
        );
    }

    /// ★★ 护栏（D5）：会话过期**默认仍是 429 + `relogin_required`**，
    /// 只有显式打开 `auth_401` 才改报 401（401 在客户端是终态，多号池应保持可重试）。
    #[test]
    fn session_expiry_stays_429_with_relogin_flag_until_switch_is_on() {
        let kind = classify_solo(1001, "");
        assert_eq!(kind, TraeErrKind::AuthExpired);
        assert_eq!(classify_solo(20101, ""), TraeErrKind::AuthExpired);
        assert_eq!(
            classify_solo(0, "token expired, please login again"),
            TraeErrKind::AuthExpired
        );
        assert!(kind.relogin_required(), "前端要靠这个标记提示重新登录");
        assert!(!TraeErrKind::PlanLimit.relogin_required());
        assert!(!TraeErrKind::ToolHistory.relogin_required());

        let off = ClientPolicy::default();
        assert_eq!(outward_status_plan(1001, "", None, off), 429);
        assert_eq!(client_error_of_plan(1001, "", None, off).status, 429);
        assert_eq!(
            outward_status(1001, ""),
            429,
            "旧入口（无策略）也必须保持 429"
        );

        let on = ClientPolicy {
            auth_401: true,
            plan_model_scope: false,
        };
        assert_eq!(outward_status_plan(1001, "", None, on), 401);
        let error = client_error_of_plan(1001, "", None, on);
        assert_eq!(error.status, 401);
        assert_eq!(error.kind, "authentication_error");
        assert!(
            error.message.contains("relogin_required"),
            "{}",
            error.message
        );
        // 浅冷却：会话过期靠换号就能救，不能按永久档处理。
        assert_eq!(cooldown_of(TraeErrKind::AuthExpired), ("AuthExpired", 60));
    }

    /// ★★ 护栏（D6）：`11148` 工具历史非法 ⇒ 400 `tool_history_invalid`、**不冷却账号**。
    #[test]
    fn invalid_tool_history_is_a_client_error_and_never_cools_the_account() {
        assert_eq!(classify_solo(11148, ""), TraeErrKind::ToolHistory);
        assert_eq!(
            classify_solo(0, "tool history is inconsistent"),
            TraeErrKind::ToolHistory,
            "文案兜底：上游换码时仍要认得出"
        );
        assert_eq!(TraeErrKind::ToolHistory.as_str(), "tool_history_invalid");
        assert_eq!(outward_status(11148, ""), 400);
        assert_eq!(
            outward_status_plan(11148, "", None, ClientPolicy::default()),
            400
        );
        assert_eq!(cooldown_of(TraeErrKind::ToolHistory).1, 0, "0 秒 = 不冷却");
    }

    /// ★★ 护栏（D7）：`1005` 只有**同时**满足「有 `extra.plan` 证据 + 开关打开」
    /// 才升级为模型级 403；否则维持整号套餐限额（429、12h）。
    #[test]
    fn plan_evidence_only_upgrades_model_scope_when_switch_is_on() {
        // ① 没有 plan 证据：即使开关打开，也不能把整号限额误判成模型级。
        assert_eq!(
            classify_solo_with_plan(1005, "plan limit", None, true),
            TraeErrKind::PlanLimit
        );
        // ② 有证据但开关关（默认）：维持整号限额。
        assert_eq!(
            classify_solo_with_plan(1005, "plan limit", Some("free"), false),
            TraeErrKind::PlanLimit
        );
        // ③ 空白 plan 不算证据。
        assert_eq!(
            classify_solo_with_plan(1005, "plan limit", Some("   "), true),
            TraeErrKind::PlanLimit
        );
        // ④ 证据 + 开关：模型级。
        let kind = classify_solo_with_plan(1005, "plan limit", Some("free"), true);
        assert_eq!(kind, TraeErrKind::PlanLimitModel);

        let on = ClientPolicy {
            auth_401: false,
            plan_model_scope: true,
        };
        assert_eq!(
            outward_status_plan(1005, "plan limit", Some("free"), on),
            403
        );
        let error = client_error_of_plan(1005, "plan limit", Some("free"), on);
        assert_eq!(error.status, 403);
        assert_eq!(error.kind, "permission_error");
        // 关闭时口径与改造前一致。
        assert_eq!(
            outward_status_plan(1005, "plan limit", Some("free"), ClientPolicy::default()),
            429
        );
        // 账号本身不冷却（模型级冷却另走 `limit_model`）。
        assert_eq!(cooldown_of(TraeErrKind::PlanLimitModel).1, 0);
        assert_eq!(cooldown_of(TraeErrKind::PlanLimit).1, 43_200);
    }

    /// ★★ 护栏（D7）：模型级冷却只挡**那一个**模型，同账号的其它模型照常选中。
    ///
    /// ★ 已知降级（与账号级冷却同源，见 `pick_with_preference` 的「全冷却兜底」）：
    /// 当**所有**账号的该模型都在冷却时，选号内核会强试「最早解冻者」而不是直接失败。
    /// 这里显式断言该行为，避免日后把它当成 bug 顺手改掉（改了会让「全冷却」落到
    /// `no_healthy_account`，与账号级语义分家）。
    #[test]
    fn model_cooldown_only_blocks_the_penalised_model() {
        let now = 1_000_000;
        let mut pool = pool_with(vec![
            entry("a", Some(999.0), Some(now + 100_000)),
            entry("b", Some(999.0), Some(now + 200_000)),
        ]);
        // 直接改内存（不走 `limit_model`：那条路会写真实冷却文件，单测不该落盘）。
        pool.entries[0]
            .model_cooldowns
            .insert("glm-5.3".to_string(), (now + 6 * 3600) * 1000);

        assert_eq!(
            pool.pick_for_model(now, &HashSet::new(), None, None, "glm-5.3")
                .map(|picked| picked.uid),
            Some("b".to_string()),
            "被罚的那个账号+模型不得再选中"
        );
        assert_eq!(
            pool.pick_for_model(now, &HashSet::new(), None, None, "deepseek-v3")
                .map(|picked| picked.uid),
            Some("a".to_string()),
            "同账号的其它模型照常可用（a 的积分到期更早，优先级更高）"
        );
        // 空模型（不看模型的调用点）不受模型级冷却影响。
        assert!(pool.pick(now, &HashSet::new(), None, None).is_some());

        // 解冻后恢复可选。
        assert_eq!(
            pool.pick_for_model(now + 6 * 3600 + 1, &HashSet::new(), None, None, "glm-5.3")
                .map(|picked| picked.uid),
            Some("a".to_string())
        );
    }

    #[test]
    fn rejection_prefers_disabled_then_cooldown_then_credits() {
        let now = 1_000_000;
        let mut item = entry("u", Some(10.0), Some(now + 100));
        assert!(item.rejection(now).is_none());

        item.credits = Some(0.0);
        assert_eq!(item.rejection(now), Some("零积分"));

        item.credits = Some(10.0);
        item.credits_expire_at = Some(now - 1);
        assert_eq!(item.rejection(now), Some("积分已过期"));

        item.credits_expire_at = Some(now + 100);
        item.cooldown_until = now + 60;
        assert_eq!(item.rejection(now), Some("冷却中"));

        item.disabled = true;
        assert_eq!(item.rejection(now), Some("会话失效（需重新登录）"));
    }

    #[test]
    fn missing_credits_and_missing_expiry_are_not_rejections() {
        // 未知积分 / 无到期时间都不应让账号不可用——否则新账号永远选不上。
        let now = 1_000_000;
        let item = entry("u", None, None);
        assert!(item.rejection(now).is_none());
        assert!(!item.no_credits());
        assert!(!item.credits_expired(now));
    }

    #[test]
    fn pick_skips_tried_and_unhealthy_and_prefers_soonest_expiry() {
        let now = 1_000_000;
        let mut soon = entry("soon", Some(10.0), Some(now + 100));
        soon.name = "soon".to_string();
        let later = entry("later", Some(999.0), Some(now + 100_000));
        let mut cooling = entry("cooling", Some(999.0), Some(now + 10));
        cooling.cooldown_until = now + 500;
        let zero = entry("zero", Some(0.0), Some(now + 10));

        let mut pool = pool_with(vec![soon, later, cooling, zero]);
        let picked = pool
            .pick(now, &HashSet::new(), None, None)
            .expect("应选出账号");
        assert_eq!(picked.uid, "soon", "到期最近的优先");

        // 已试过的账号不再选。
        let mut tried = HashSet::new();
        tried.insert("soon".to_string());
        assert_eq!(pool.pick(now, &tried, None, None).unwrap().uid, "later");

        // 全试过 → 不重复尝试已试账号，但会走**全冷却兜底**挑「最早解冻者」。
        // ★ 这是接入共用内核后新增的能力（旧实现此时直接返回 None）。
        // `cooling` 是唯一「有冷却时间且未被试过」的账号；`zero` 零积分且无冷却时间
        // （`cool_expiry_ms() == 0`），不参与兜底。
        tried.insert("later".to_string());
        let fallback = pool
            .pick(now, &tried, None, None)
            .expect("全冷却兜底应挑出最早解冻者");
        assert_eq!(fallback.uid, "cooling");
    }

    #[test]
    fn pick_prefers_known_expiry_over_unknown() {
        let now = 1_000_000;
        let unknown = entry("unknown", Some(5000.0), None);
        let known = entry("known", Some(1.0), Some(now + 999));
        let mut pool = pool_with(vec![unknown, known]);
        assert_eq!(
            pool.pick(now, &HashSet::new(), None, None).unwrap().uid,
            "known"
        );
    }

    /// ★★ 护栏：旧实现的「**积分到期最近优先**」语义必须在新算法下继续成立。
    ///
    /// 这条专治最危险的一类回归：把「到期时间」硬塞进 `expiring_credits`（绝对值）
    /// 会被 `credits` 归一化抹平 —— 积分多但远未到期的账号会压过积分少但即将到期的
    /// 账号，**而且不报错**。本用例让「即将到期」的账号积分远少于对手，只有独立因子
    /// 足够强才能选中它。
    #[test]
    fn soonest_expiry_wins_even_with_far_fewer_credits() {
        let now = 1_000_000;
        // 一分钟后到期，但积分只有 10。
        let soon = entry("soon", Some(10.0), Some(now + 60));
        // 一年后到期，积分 999（是前者的近百倍）。
        let far = entry("far", Some(999.0), Some(now + 365 * 24 * 3600));
        let mut pool = pool_with(vec![far, soon]);

        let picked = pool
            .pick(now, &HashSet::new(), None, None)
            .expect("应选出账号");
        assert_eq!(picked.uid, "soon", "「先用掉快过期的额度」必须压过积分多寡");
    }

    /// ★ 策略哨兵：`__max_credits__` 必须真的按积分择优（而不是被当成不存在的 uid 回落加权）。
    ///
    /// 变异：把 `parse_preferred` 的调用去掉（偏好值原样当 uid）⇒ 本用例红
    /// —— 那正是「假开关」：UI 上选了「按积分择优」，实际仍在加权抽签。
    #[test]
    fn max_credits_sentinel_actually_picks_the_richest() {
        let now = 1_000_000;
        let rich = entry("rich", Some(9999.0), Some(now + 3600));
        let poor = entry("poor", Some(1.0), Some(now + 3600));
        let mut pool = pool_with(vec![rich, poor]);

        let picked = pool
            .pick(now, &HashSet::new(), Some("__max_credits__"), None)
            .expect("应选出账号");
        assert_eq!(picked.uid, "rich", "哨兵值必须按积分择优");
    }

    /// 指定账号可用时必须被优先选中 —— 即使它的积分远少于别人。
    #[test]
    fn preferred_uid_wins_when_usable() {
        let now = 1_000_000;
        let rich = entry("rich", Some(9999.0), Some(now + 60));
        let poor = entry("poor", Some(1.0), Some(now + 60));
        let mut pool = pool_with(vec![rich, poor]);

        let picked = pool
            .pick(now, &HashSet::new(), Some("poor"), None)
            .expect("应选出账号");
        assert_eq!(picked.uid, "poor", "指定账号可用时必须优先");
    }

    /// ★★ 护栏：指定账号**不可用**时必须回落到自动择优，而不是返回 None。
    ///
    /// 「偏好是优化而非约束」—— 若偏好不可用就拒绝服务，一次临时冷却会让整个网关
    /// 停止工作。三种不可用形态（冷却中 / 禁用 / 已在本轮试过）都要覆盖。
    #[test]
    fn preferred_uid_falls_back_when_unusable() {
        let now = 1_000_000;
        let mut cooling = entry("cooling", Some(9999.0), Some(now + 60));
        cooling.cooldown_until = now + 500;
        let mut disabled = entry("disabled", Some(9999.0), Some(now + 60));
        disabled.disabled = true;
        let healthy = entry("healthy", Some(1.0), Some(now + 60));
        let mut pool = pool_with(vec![cooling, disabled, healthy]);

        // 冷却中的偏好 → 回落
        assert_eq!(
            pool.pick(now, &HashSet::new(), Some("cooling"), None)
                .unwrap()
                .uid,
            "healthy"
        );
        // 禁用的偏好 → 回落
        assert_eq!(
            pool.pick(now, &HashSet::new(), Some("disabled"), None)
                .unwrap()
                .uid,
            "healthy"
        );
        // 本轮已试过的偏好 → 回落（换号重试不得钉死在同一个账号上）
        let mut tried = HashSet::new();
        tried.insert("healthy".to_string());
        let picked = pool
            .pick(now, &tried, Some("healthy"), None)
            .expect("应回落到其它账号");
        assert_ne!(picked.uid, "healthy", "已试过的偏好必须被跳过");
        // 不存在的 uid → 回落
        assert_eq!(
            pool.pick(now, &HashSet::new(), Some("no-such-uid"), None)
                .unwrap()
                .uid,
            "healthy"
        );
    }

    /// ★ 硬冷却（套餐额度用尽）不得被「全冷却兜底」强试 —— 强试必然再失败，
    /// 只会白白消耗一次上游调用并加重风控。
    #[test]
    fn plan_limited_account_is_not_probed_by_fallback() {
        let now = 1_000_000;
        let mut limited = entry("limited", Some(9999.0), Some(now + 60));
        limited.cooldown_until = now + 43_200;
        limited.cool_kind = Some(CoolKind::Hard);
        let mut pool = pool_with(vec![limited]);

        assert!(
            pool.pick(now, &HashSet::new(), None, None).is_none(),
            "硬冷却账号既不在候选里，也不该被兜底强试"
        );
    }

    /// 到期紧迫度必须随剩余时间**单调递减**（剩余越短 → 紧迫度越高）。
    #[test]
    fn expiry_urgency_is_monotonic_and_bounded() {
        let now = 1_000_000;
        let now_ms = now * 1000;

        let urgency_of = |seconds_ahead: i64| {
            entry("u", Some(10.0), Some(now + seconds_ahead)).expiry_urgency(now_ms)
        };

        let one_minute = urgency_of(60);
        let one_hour = urgency_of(3600);
        let one_day = urgency_of(86_400);
        let one_year = urgency_of(365 * 86_400);

        assert!(one_minute > one_hour, "{one_minute} 应大于 {one_hour}");
        assert!(one_hour > one_day, "{one_hour} 应大于 {one_day}");
        assert!(one_day > one_year, "{one_day} 应大于 {one_year}");
        for value in [one_minute, one_hour, one_day, one_year] {
            assert!(
                (0.0..=1.0).contains(&value),
                "紧迫度必须落在 [0,1]：{value}"
            );
        }
        // 无到期时间 / 已过期 → 0
        assert_eq!(entry("u", Some(10.0), None).expiry_urgency(now_ms), 0.0);
        assert_eq!(
            entry("u", Some(10.0), Some(now - 1)).expiry_urgency(now_ms),
            0.0
        );
    }

    #[test]
    fn summary_counts_every_bucket_once() {
        let now = 1_000_000;
        let available = entry("a", Some(10.0), Some(now + 100));
        let mut cooling = entry("b", Some(5.0), Some(now + 100));
        cooling.cooldown_until = now + 60;
        let mut disabled = entry("c", Some(5.0), Some(now + 100));
        disabled.disabled = true;
        let expired = entry("d", Some(5.0), Some(now - 1));
        let zero = entry("e", Some(0.0), Some(now + 100));

        let pool = pool_with(vec![available, cooling, disabled, expired, zero]);
        let summary = pool.summary(now);
        assert_eq!(summary.total, 5);
        assert_eq!(summary.available, 1);
        assert_eq!(summary.cooling, 1);
        assert_eq!(summary.disabled, 1);
        assert_eq!(summary.expired, 1);
        assert_eq!(summary.zero_credits, 1);
        assert_eq!(summary.total_credits, 25.0);
    }

    #[test]
    fn status_list_uses_camel_case_and_masks_device() {
        let now = 1_000_000;
        let mut item = entry("u1", Some(12.5), Some(now + 100));
        item.device_id = "123456789012345".to_string();
        let pool = pool_with(vec![item]);
        let list = pool.status_list(now);
        let object = list[0].as_object().unwrap();
        assert_eq!(object["status"], "available");
        assert_eq!(object["credits"], 12.5);
        assert_eq!(object["deviceIdMasked"], "1234…2345");
        // 不得出现 snake_case 键。
        assert!(!object.contains_key("credits_expire_at"));
        assert!(!object.contains_key("cooldown_until"));
    }

    /// ★ 冷却**自然到期**后不得再复述原因；**禁用**账号的原因必须保留。
    ///
    /// 回归对象：`cooldown_until` / `cooldown_reason` 是 `sync_for` 从落盘冷却文件
    /// **原样拷来**的，不做到期门控就会把一条早已过期的冷却当成当前原因发出去 ——
    /// 与 WorkBuddy 侧 `Pool::status_list` 同一处缺陷、同一张前端卡。
    #[test]
    fn status_list_drops_expired_cooldown_but_keeps_disable_reason() {
        let now = 1_000_000;

        // ① 冷却中 ⇒ 给原因与解冻时刻（阳性对照：证明下面两条不是「永远绿」）。
        let mut cooling = entry("u-cool", Some(50.0), None);
        cooling.cooldown_until = now + 60_000;
        cooling.cooldown_reason = "429 rate limit".to_string();
        let list = pool_with(vec![cooling]).status_list(now);
        assert_eq!(list[0]["status"], "cooling");
        assert_eq!(list[0]["cooldownReason"], "429 rate limit");
        assert_eq!(list[0]["cooldownUntil"], now + 60_000);

        // ② 已到期 ⇒ 两个字段都不得外发。
        let mut expired = entry("u-expired", Some(50.0), None);
        expired.cooldown_until = now - 1;
        expired.cooldown_reason = "429 rate limit".to_string();
        let list = pool_with(vec![expired]).status_list(now);
        assert_eq!(list[0]["status"], "available");
        assert!(list[0]["cooldownUntil"].is_null(), "到期后不得再给解冻时刻");
        assert!(
            list[0]["cooldownReason"].is_null(),
            "到期后不得复述陈旧原因"
        );

        // ③ 禁用（`SessionDead` 是终态）⇒ 原因是**禁用原因**，必须保留。
        let mut dead = entry("u-dead", Some(50.0), None);
        dead.disabled = true;
        dead.cooldown_reason = "会话失效（需重新登录）".to_string();
        let list = pool_with(vec![dead]).status_list(now);
        assert_eq!(list[0]["status"], "disabled");
        assert_eq!(
            list[0]["cooldownReason"], "会话失效（需重新登录）",
            "禁用原因不得被门控藏掉"
        );
        assert!(
            list[0]["cooldownUntil"].is_null(),
            "禁用是终态，没有「解冻时刻」可给"
        );
    }

    #[test]
    fn diagnose_reports_reason_for_every_entry() {
        let now = 1_000_000;
        let mut cooling = entry("u1", Some(9.0), Some(now + 100));
        cooling.cooldown_until = now + 60;
        let pool = pool_with(vec![cooling]);
        let lines = pool.diagnose(now);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("冷却中"), "{}", lines[0]);
    }

    /// issue #76：白名单生效时诊断只列**这把 Key 允许用**的账号。
    ///
    /// 阳性对照：去掉 `diagnose_for` 里的 uid 过滤（退化成 `diagnose`）⇒
    /// 第一条断言必红 —— 那正是「白名单用户被告知池里 3 个号都不可用」的来源。
    #[test]
    fn diagnose_for_filters_to_allowlisted_accounts() {
        let now = 1_000_000;
        let mut cooling = entry("u1", Some(9.0), Some(now + 100));
        cooling.cooldown_until = now + 60;
        let disabled = {
            let mut e = entry("u2", Some(9.0), Some(now + 100));
            e.disabled = true;
            e
        };
        let ok = entry("u3", Some(9.0), Some(now + 100));
        let pool = pool_with(vec![cooling, disabled, ok]);

        assert_eq!(
            pool.diagnose(now).len(),
            3,
            "全池口径不变（管理面要看全池）"
        );

        let only: HashSet<String> = ["u2".to_string()].into_iter().collect();
        let lines = pool.diagnose_for(now, Some(&only));
        assert_eq!(lines.len(), 1, "名单外账号不得出现在诊断里");
        assert!(
            lines[0].contains("u2") || lines[0].contains("禁用"),
            "{}",
            lines[0]
        );

        // 名单里的 uid 不在池中 ⇒ 空诊断（上层据此说「名单没覆盖本区域」）。
        let missing: HashSet<String> = ["zzz".to_string()].into_iter().collect();
        assert!(pool.diagnose_for(now, Some(&missing)).is_empty());
    }

    #[test]
    fn cooldown_of_maps_every_kind_to_a_documented_pair() {
        assert_eq!(cooldown_of(TraeErrKind::None), ("None", 0));
        assert_eq!(cooldown_of(TraeErrKind::SessionDead), ("SessionDead", -1));
        assert_eq!(cooldown_of(TraeErrKind::PlanLimit).1, 43_200);
        assert_eq!(cooldown_of(TraeErrKind::SoftRate).1, 60);
        // ★ 调用方参数错：0 秒 ⇒ 不冷却（并且会顺手清掉该账号的旧判定）。
        assert_eq!(cooldown_of(TraeErrKind::BadRequest), ("BadRequest", 0));
        // ★ issue #347：端点级拒绝（access_rejected）不是账号问题 ⇒ 0 秒不冷却。
        assert_eq!(
            cooldown_of(TraeErrKind::AccessRejected),
            ("AccessRejected", 0)
        );
        // 永久禁用只属于会话失效。
        for kind in [
            TraeErrKind::PlanLimit,
            TraeErrKind::SoftRate,
            TraeErrKind::NotFound,
            TraeErrKind::Server,
            TraeErrKind::Client,
            TraeErrKind::BadRequest,
            TraeErrKind::AccessRejected,
            TraeErrKind::Business,
            TraeErrKind::None,
        ] {
            assert!(!kind.is_permanent(), "{kind:?} 不该是永久");
        }
        assert!(TraeErrKind::SessionDead.is_permanent());
    }

    /// `outward_status` 必须与 [`client_error_of`] **同一口径**，只额外兜住
    /// 「上游没给任何可用信号」这一种情况。
    ///
    /// 回归防线：它曾经写成 `if code == 0 { 502 } else { client_error_of(code, …) }`，
    /// 等于让 `code == 0` **跳过全部文案判读**。于是「`code` 缺失但文案明确」的
    /// 上游错误会在两条出口上给出两个状态码 —— 响应码由文案判成 400，请求日志
    /// 却记 502（`settle` 曾经真的传空串），排障时看到的就是「日志说网关挂了、
    /// 客户端说参数错」。
    #[test]
    fn outward_status_shares_the_classification_with_client_error_of() {
        // ① 有 code：与 client_error_of 逐条一致。
        for (code, message) in [(4027, ""), (1005, ""), (4008, ""), (500, ""), (400, "")] {
            assert_eq!(
                outward_status(code, message),
                client_error_of(code, message).status,
                "code={code} 必须与 client_error_of 同源"
            );
        }
        // ② code 缺失但文案能定位：必须按文案判，不得一律 502。
        assert_eq!(
            outward_status(0, "tool call failed: tools.0.function.parameters must be a JSON Schema of type object"),
            400,
            "4027 文案必须判成调用方参数错（不可重试的 400），不能因为 code=0 就兜成 502"
        );
        // ③ code 缺失且文案认不出：这才是空事件流的真实语义，按链路故障报 502。
        assert_eq!(outward_status(0, "上游返回空事件流"), 502);
        assert_eq!(outward_status(0, ""), 502);
    }

    // -----------------------------------------------------------------------
    // B04：4245 → consumer 回退分类（默认关 + 独立类别 + 0 冷却契约）
    // -----------------------------------------------------------------------

    #[test]
    fn enterprise_4245_classifier_defaults_off_and_matches_only_the_code() {
        // ① 开关纯函数：默认关，真值只认 1/on/true/yes（trim + 小写）。
        assert!(!enterprise_4245_enabled_from(None));
        assert!(!enterprise_4245_enabled_from(Some("")));
        assert!(!enterprise_4245_enabled_from(Some("0")));
        assert!(!enterprise_4245_enabled_from(Some("off")));
        assert!(!enterprise_4245_enabled_from(Some("false")));
        assert!(!enterprise_4245_enabled_from(Some("no")));
        for on in ["1", "on", "true", "yes", "  ON  ", "True"] {
            assert!(enterprise_4245_enabled_from(Some(on)), "应识别真值: {on:?}");
        }

        // ② 默认关：即使 code=4245 也返回 None（行为与改造前一致，落 Business）。
        assert_eq!(classify_enterprise_4245(4245, "", false), None);
        assert_eq!(
            classify_enterprise_4245(4245, "企业 console 不可用", false),
            None
        );

        // ③ 开启后只认稳定数字码 4245，且不看 message（无样本不猜文案）。
        assert_eq!(
            classify_enterprise_4245(4245, "", true),
            Some(EnterpriseConsoleFallback::ConsumerFallback)
        );
        assert_eq!(
            classify_enterprise_4245(4245, "任意文案都不影响识别", true),
            Some(EnterpriseConsoleFallback::ConsumerFallback)
        );
        for code in [0, 1005, 4008, 4244, 4246, 500] {
            assert_eq!(
                classify_enterprise_4245(code, "", true),
                None,
                "code={code} 不应被当成 4245"
            );
        }
    }

    #[test]
    fn enterprise_4245_cooldown_is_zero_and_requires_consumer_fallback() {
        // 类别稳定串与回退语义。
        let cat = EnterpriseConsoleFallback::ConsumerFallback;
        assert_eq!(cat.as_str(), "enterprise_console_consumer_fallback");
        assert!(cat.needs_consumer_fallback());

        // 冷却契约：账号级 0 秒、不做模型级冷却；不得复用 Business 的 300s。
        assert_eq!(enterprise_4245_cooldown_pair(), ("EnterpriseConsole", 0));
        assert_eq!(cooldown_of(TraeErrKind::Business).1, 300);
        assert_ne!(
            enterprise_4245_cooldown_pair().1,
            cooldown_of(TraeErrKind::Business).1
        );
    }

    #[test]
    fn enterprise_4245_env_switch_wires_through_the_convenience_entry() {
        // 便捷入口读 env：set 真值 → 识别；置假/移除 → None。测试结束恢复原值。
        const KEY: &str = ENV_ENTERPRISE_4245_CONSUMER_FALLBACK;
        let saved = std::env::var(KEY).ok();
        // edition 2021：测试进程内 set_var 安全；本用例独占该 env 键，无并行竞争。
        std::env::set_var(KEY, "1");
        assert_eq!(
            enterprise_4245_consumer_fallback(4245, ""),
            Some(EnterpriseConsoleFallback::ConsumerFallback)
        );
        std::env::set_var(KEY, "off");
        assert_eq!(enterprise_4245_consumer_fallback(4245, ""), None);
        std::env::remove_var(KEY);
        assert_eq!(enterprise_4245_consumer_fallback(4245, ""), None);
        match saved {
            Some(v) => std::env::set_var(KEY, v),
            None => std::env::remove_var(KEY),
        }
    }
}
