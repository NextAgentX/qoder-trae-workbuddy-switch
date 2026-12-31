//! 统一入口四类来源共享的**横切管线**与 driver 入口。
//!
//! 设计依据：`docs/specs/GATEWAY-ALL-SOURCES.md` §5（请求管线）/ §6（driver 规格）。
//!
//! - 本模块只放**与来源无关**的东西：入站协议枚举、候选、错误类型、配额/预算闸、
//!   统一记账、路由决策台账。
//! - 各来源的转发实现在 [`upstream`]（上游账本 2API）与 [`provider`]（API Key 供应商）；
//!   平台（WB / Trae / Qoder）与外部平台（豆包 / Loomy / 小浣熊）沿用既有中继，不在这里复制。

pub mod http_client;
pub mod key_pool;
pub mod provider;
pub mod responses_bridge;
pub mod routing;
pub mod stream_convert;
pub mod throttle;
pub mod upstream;

use axum::http::StatusCode;
use axum::response::Response;
use serde_json::Value;

use buddy_switch_core::modules::gateway_sources::{SourceKind, SourceSpec};
use crate::apikey::KeyActor;
use crate::unified::state::UnifiedGatewayState;

/// 统一入口的三种 LLM 入站协议。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboundProtocol {
    /// `/v1/chat/completions`
    Chat,
    /// `/v1/messages`（Anthropic）
    Messages,
    /// `/v1/responses`（OpenAI Responses）
    Responses,
}

impl InboundProtocol {
    pub fn path(self) -> &'static str {
        match self {
            Self::Chat => "/v1/chat/completions",
            Self::Messages => "/v1/messages",
            Self::Responses => "/v1/responses",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Messages => "messages",
            Self::Responses => "responses",
        }
    }
}

/// 一次候选：同一来源内的一个成员（上游 `account_id` / 供应商 `provider_id`）。
#[derive(Debug, Clone)]
pub struct Candidate {
    pub source_id: String,
    pub member: String,
    /// `sticky` | `lru` | `resting-only` | `fixed` | `single`
    pub reason: &'static str,
}

/// 首字节前失败的统一错误类型（由 `unified/routes.rs` 按入站端点选信封形状）。
#[derive(Debug, Clone)]
pub struct SourceError {
    pub status: StatusCode,
    pub kind: &'static str,
    pub code: String,
    pub message: String,
    /// 失败时实际尝试 / 命中的成员（上游账号 id / provider id）；观测日志用，不进入对外错误体。
    pub account: Option<String>,
}

impl SourceError {
    pub fn new(
        status: StatusCode,
        kind: &'static str,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            status,
            kind,
            code: code.into(),
            message: message.into(),
            account: None,
        }
    }

    /// 附上本次失败关联的成员 id（供统一逐请求日志的 `account` 观测字段使用）。
    pub fn with_account(mut self, account: Option<String>) -> Self {
        self.account = account;
        self
    }
}

/// 识别「上下文 / token 超限」类上游错误（OpenAI / Anthropic / Gemini / 国内兼容网关常见措辞）。
pub fn is_context_length_error(code: &str, message: &str) -> bool {
    let haystack = format!("{code} {message}").to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "context_length_exceeded",
        "context length exceeded",
        "maximum context length",
        "context window",
        "context_length",
        "prompt is too long",
        "input is too long",
        "request too large",
        "too many tokens",
        "token limit",
        "exceeds the maximum",
        "exceed context limit",
        "reduce the length of the messages",
        "maximum number of tokens",
        "max_tokens",
    ];
    // `max_tokens` 单独出现太宽（参数校验也会提），只有同时带超限 / 上下文语义才算。
    PATTERNS[..PATTERNS.len() - 1]
        .iter()
        .any(|needle| haystack.contains(needle))
        || (haystack.contains("max_tokens")
            && (haystack.contains("exceed")
                || haystack.contains("too large")
                || haystack.contains("context")))
}

/// 统一错误归一：上下文超限 ⇒ `400 context_length_exceeded`（OpenAI / Anthropic 信封共用）。
///
/// 其余错误保持调用方传入的 status / kind / code，只把 message 原样带回。
pub fn normalize_source_error(
    status: StatusCode,
    kind: &'static str,
    code: &str,
    message: &str,
) -> (StatusCode, &'static str, &'static str, String) {
    if is_context_length_error(code, message) {
        return (
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "context_length_exceeded",
            message.to_string(),
        );
    }
    (status, kind, "dynamic", message.to_string())
}

pub type SourceResult = Result<Response, SourceError>;

/// 统一口径的 token 用量（与 `SharedPrices::cost_usd` 入参一致）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsageTokens {
    pub input: u64,
    pub output: u64,
    pub cached: u64,
}

impl UsageTokens {
    pub fn total(&self) -> u64 {
        self.input.saturating_add(self.output)
    }
}

/// 从非流式 JSON 响应里解析 usage（兼容 OpenAI chat / Responses / Anthropic / Gemini）。
pub fn usage_from_json(value: &Value) -> Option<UsageTokens> {
    let usage = value.get("usage").or_else(|| value.get("usageMetadata"));
    let usage = usage?;
    let chat_input = usage
        .get("prompt_tokens")
        .or_else(|| usage.get("input_tokens"))
        .or_else(|| usage.get("promptTokenCount"))
        .and_then(Value::as_u64);
    let chat_output = usage
        .get("completion_tokens")
        .or_else(|| usage.get("output_tokens"))
        .or_else(|| usage.get("candidatesTokenCount"))
        .and_then(Value::as_u64);
    let input = chat_input.unwrap_or(0);
    let output = chat_output.unwrap_or(0);
    let cached = usage
        .get("prompt_tokens_details")
        .and_then(|details| details.get("cached_tokens"))
        .or_else(|| {
            usage
                .get("input_tokens_details")
                .and_then(|details| details.get("cached_tokens"))
        })
        .or_else(|| usage.get("cache_read_input_tokens"))
        .or_else(|| usage.get("cachedContentTokenCount"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    (input > 0 || output > 0).then_some(UsageTokens {
        input,
        output,
        cached,
    })
}

/// 配额 / 预算 / 并发闸的失败结果（由调用方转成当前端点的错误信封）。
pub struct GateRejected {
    pub status: StatusCode,
    pub kind: &'static str,
    pub code: &'static str,
    pub message: String,
}

/// 放行后的并发槽租约：请求结束（response 返回 / 被 drop）时自动归还 `in_flight`。
pub struct GatePermit {
    state: UnifiedGatewayState,
    key_id: String,
}

impl Drop for GatePermit {
    fn drop(&mut self) {
        self.state.budget.release_scoped("unified", &self.key_id);
    }
}

/// 统一的请求前「配额 / 日·月 USD 预算 / 并发」判定。
///
/// - `KeyActor::check_quota_and_count` 原子「判定 + 记一次请求」；
/// - `BudgetPolicy` 日 / 月 USD 与并发用 `unified:{keyId}` 作用域，`try_acquire_scoped`
///   在同一把锁内完成判定 + 占用并发槽，返回的 [`GatePermit`] 必须持有到请求结束。
///
/// 注意：WB / Trae / Qoder 三条平台中继在各自 handler 内部判配额（不要在此重复调用）；
/// External / Upstream / Provider 三个分支在统一入口由本函数把关，独立端口薄壳同样调用。
/// 外部平台自己的本地网关不知道统一 Key，故 External 也必须在这里判（不能依赖下游）。
pub fn gate_before_request(
    actor: &KeyActor,
    state: &UnifiedGatewayState,
) -> Result<GatePermit, GateRejected> {
    let now = buddy_switch_core::modules::config::now_ms();
    if let Some(message) = actor.check_quota_and_count(now) {
        return Err(GateRejected {
            status: StatusCode::TOO_MANY_REQUESTS,
            kind: "rate_limit_error",
            code: "key_quota_exceeded",
            message,
        });
    }
    let mut policy = actor.policy.budget_policy();
    policy.windows = actor.budget_windows.clone();
    if let buddy_switch_core::modules::pricing::BudgetVerdict::Exceeded(reason) =
        state
            .budget
            .try_acquire_scoped("unified", &actor.key_id, &policy)
    {
        return Err(GateRejected {
            status: StatusCode::TOO_MANY_REQUESTS,
            kind: "rate_limit_error",
            code: "key_budget_exceeded",
            message: format!(
                "API Key 预算或并发已达上限（{}），请稍后再试或调整预算。",
                reason.as_str()
            ),
        });
    }
    Ok(GatePermit {
        state: state.clone(),
        key_id: actor.key_id.clone(),
    })
}

/// 统一的响应后记账：token → `KeyActor` 账本，USD → `unified:{keyId}` 日 / 月预算账。
pub fn bill_after_response(
    actor: &KeyActor,
    state: &UnifiedGatewayState,
    model: &str,
    usage: UsageTokens,
    now_ms: i64,
) {
    bill_after_response_with_account(actor, state, model, usage, now_ms, None);
}

/// P5：带账号维度的响应后记账（多窗口 / 账号窗口预算累计）。`account=None` 等价旧口径。
pub fn bill_after_response_with_account(
    actor: &KeyActor,
    state: &UnifiedGatewayState,
    model: &str,
    usage: UsageTokens,
    now_ms: i64,
    account: Option<&str>,
) {
    bill_after_response_with_rate(actor, state, model, usage, now_ms, account, 1.0);
}

/// P4：带供应商成本倍率（`pricing.priceRate` × 分时窗口）的响应后记账。
///
/// `price_multiplier` 非有限 / 负数按 1.0 处理；`0.0` 表示该供应商免计成本（仍记 token）。
pub fn bill_after_response_with_rate(
    actor: &KeyActor,
    state: &UnifiedGatewayState,
    model: &str,
    usage: UsageTokens,
    now_ms: i64,
    account: Option<&str>,
    price_multiplier: f64,
) {
    let total = usage.total();
    if total > 0 {
        actor.record_tokens(total, now_ms);
    }
    let base = state
        .prices
        .cost_usd(model, usage.input, usage.output, usage.cached);
    let rate = if price_multiplier.is_finite() && price_multiplier >= 0.0 {
        price_multiplier
    } else {
        1.0
    };
    let usd = base * rate;
    if usd > 0.0 || total > 0 || account.is_some() {
        // B1：带上策略窗口，`days` / `hours` 定长周期才能按配置的 N 落桶；
        // 模型名供「模型限定窗口」筛选。
        state.budget.record_usage_scoped_with_windows(
            "unified",
            &actor.key_id,
            account,
            usd,
            total,
            1,
            usage.cached,
            &actor.budget_windows,
            Some(model),
        );
    }
}

/// P4：Provider 记账扩展视图（`keys.id` / `keys.plan` / `pricing.billing`）。
#[derive(Debug, Clone, Default)]
pub struct ProviderBilling<'a> {
    /// 供应商 id。
    pub provider_id: &'a str,
    /// `keys.id` 归因标识（`key_attribution_id`，不含明文 Key）。
    pub key_ref: Option<&'a str>,
    /// `keys.plan` 套餐名（计费归因）。
    pub key_plan: Option<&'a str>,
    /// `pricing.billing`：`plan` / `payg`。
    pub billing_mode: Option<&'a str>,
}

/// P4：Provider 响应后记账。
///
/// 在 [`bill_after_response_with_rate`] 之上追加三件事（全部落共享预算账本，离线可断言）：
/// 1. `keys.caps.dailyAmount / monthlyAmount / keys.spendCap` 的后记账：Key 级 `provider:{provider}:{key_ref}`
///    与供应商级汇总 `provider:{provider}` 累计（同一份 `key_budgets.json`，供 `providers_quota.rs` 读取）；
/// 2. `keys.plan` 套餐归因：`provplan:{provider}` 作用域；
/// 3. `pricing.billing`（`plan` / `payg`）计费模式归集：`billing:{provider}:{mode}` 作用域。
#[allow(clippy::too_many_arguments)]
pub fn bill_after_provider_response(
    actor: &KeyActor,
    state: &UnifiedGatewayState,
    model: &str,
    usage: UsageTokens,
    now_ms: i64,
    account: Option<&str>,
    price_multiplier: f64,
    billing: &ProviderBilling<'_>,
) {
    bill_after_response_with_rate(actor, state, model, usage, now_ms, account, price_multiplier);
    let total = usage.total();
    let base = state
        .prices
        .cost_usd(model, usage.input, usage.output, usage.cached);
    let rate = if price_multiplier.is_finite() && price_multiplier >= 0.0 {
        price_multiplier
    } else {
        1.0
    };
    let usd = base * rate;
    if let Some(key_ref) = billing.key_ref {
        state
            .budget
            .record_provider_key_usage(billing.provider_id, key_ref, usd, total, usage.cached);
        if let Some(plan) = billing.key_plan {
            state
                .budget
                .record_provider_key_plan(billing.provider_id, key_ref, plan, usd, total);
        }
    }
    if let Some(mode) = billing.billing_mode {
        let mode = mode.trim().to_ascii_lowercase();
        if mode == "plan" || mode == "payg" {
            state.budget.record_usage_scoped(
                "billing",
                &format!("{}:{mode}", billing.provider_id),
                None,
                usd,
                total,
                1,
                usage.cached,
            );
        }
    }
}

/// P4 B8 在途金额预留：估算一次供应商请求的成本（只用于预留，**不参与最终记账**）。
///
/// - prompt token ≈ 请求体字符数 ÷ 4（JSON 原文含协议开销，宁可偏保守）；
/// - output token = `max_tokens` / `max_completion_tokens` / `max_output_tokens` /
///   `generationConfig.maxOutputTokens` 的最大值（缺省 0）；
/// - 未知模型 / 免费模型返回 0（没有金额可预留，不臆造价格）；
/// - `price_rate` 非有限 / 负数按 1.0。
pub fn estimate_provider_request_cost_usd(
    state: &UnifiedGatewayState,
    model: &str,
    body: &Value,
    price_rate: f64,
) -> f64 {
    let (prompt_tokens, output_tokens) = estimate_request_tokens(body);
    let base = state.prices.cost_usd(model, prompt_tokens, output_tokens, 0);
    let rate = if price_rate.is_finite() && price_rate >= 0.0 {
        price_rate
    } else {
        1.0
    };
    base * rate
}

/// 纯函数：预留口径的 token 估算（不读价格表，便于离线断言）。
///
/// prompt ≈ 请求体字符数 ÷ 4（至少 1）；output = 请求体声明的最大输出 token（缺省 0）。
pub fn estimate_request_tokens(body: &Value) -> (u64, u64) {
    let chars = serde_json::to_string(body)
        .map(|text| text.chars().count())
        .unwrap_or(0);
    let prompt_tokens = (chars / 4).max(1) as u64;
    (prompt_tokens, max_output_tokens_of(body))
}

/// 请求体里的输出 token 上限（四种协议同义字段取最大；缺省 0）。
fn max_output_tokens_of(body: &Value) -> u64 {
    let mut max = 0u64;
    for key in ["max_tokens", "max_completion_tokens", "max_output_tokens"] {
        if let Some(value) = body.get(key).and_then(Value::as_u64) {
            max = max.max(value);
        }
    }
    if let Some(value) = body
        .get("generationConfig")
        .and_then(|config| config.get("maxOutputTokens"))
        .and_then(Value::as_u64)
    {
        max = max.max(value);
    }
    max
}

/// B2：每次上游尝试 / 每次账号尝试的钩子（`onProvider` + `onAccount`）。
///
/// - 只调用声明了对应钩子的中间件；空链零成本；
/// - 超时 / panic 的 fail-open 语义由链执行器按 `onError` 处理（默认 `keep`）；
/// - `account_ref` 是 HMAC 假名；上下文只带来源 / 模型 / 尝试序号 / 入站路径，**不含正文**；
/// - 返回 `Reject` 时调用方按 [`crate::middleware::reject_status`] 中断请求。
pub async fn run_attempt_hooks(
    provider_id: &str,
    model: &str,
    attempt: u32,
    account_uid: &str,
    path: &str,
) -> Result<(), SourceError> {
    let chain = crate::middleware::current_chain();
    run_attempt_hooks_with(&chain, provider_id, model, attempt, account_uid, path).await
}

/// 同 [`run_attempt_hooks`]，但显式传入链（离线测试用，避免改进程级链快照）。
pub async fn run_attempt_hooks_with(
    chain: &crate::middleware::MiddlewareChain,
    provider_id: &str,
    model: &str,
    attempt: u32,
    account_uid: &str,
    path: &str,
) -> Result<(), SourceError> {
    use crate::middleware::{account_ref, AccountCtx, Hook, MiddlewareOutcome, ProviderCtx};
    if !chain.declares(Hook::OnProvider) && !chain.declares(Hook::OnAccount) {
        return Ok(());
    }
    let mut provider_ctx = ProviderCtx {
        provider_id: provider_id.to_string(),
        model: model.to_string(),
        attempt,
        path: path.to_string(),
    };
    if let MiddlewareOutcome::Reject { code, message } =
        chain.run_provider(&mut provider_ctx).await.outcome
    {
        let (status, kind) = crate::middleware::reject_status(&code);
        return Err(SourceError::new(status, kind, code, message));
    }
    let mut account_ctx = AccountCtx {
        provider_id: provider_id.to_string(),
        model: model.to_string(),
        attempt,
        account_ref: account_ref(account_uid),
        path: path.to_string(),
    };
    if let MiddlewareOutcome::Reject { code, message } =
        chain.run_account(&mut account_ctx).await.outcome
    {
        let (status, kind) = crate::middleware::reject_status(&code);
        return Err(SourceError::new(status, kind, code, message));
    }
    Ok(())
}

/// 低 8：driver → 统一入口日志上下文的内部摘要头（返回客户端前会被移除）。
pub const INTERNAL_ATTEMPTS_HEADER: &str = "x-buddy-internal-attempts";
pub const INTERNAL_SELECTION_REASON_HEADER: &str = "x-buddy-internal-selection-reason";

/// 尝试摘要 → JSON 数组（`[{member, reason, chosen}]`）。
pub fn attempts_summary_json(
    attempts: &[(String, &'static str)],
    chosen: Option<&str>,
) -> Vec<serde_json::Value> {
    attempts
        .iter()
        .map(|(member, reason)| {
            serde_json::json!({
                "member": member,
                "reason": reason,
                "chosen": chosen == Some(member.as_str()),
            })
        })
        .collect()
}

/// 命中成员对应的选择原因（找不到则取最后一次尝试的 reason）。
pub fn selection_reason_of(
    attempts: &[(String, &'static str)],
    chosen: Option<&str>,
) -> Option<String> {
    chosen
        .and_then(|chosen| {
            attempts
                .iter()
                .find(|(member, _)| member == chosen)
                .map(|(_, reason)| (*reason).to_string())
        })
        .or_else(|| attempts.last().map(|(_, reason)| (*reason).to_string()))
}

/// 把尝试摘要 / 选择原因挂到响应内部头（dispatch_one 记录日志后会移除）。
pub fn attach_decision_headers(
    response: &mut axum::response::Response,
    attempts: &[(String, &'static str)],
    chosen: Option<&str>,
) {
    if let Ok(value) = axum::http::HeaderValue::from_str(
        &serde_json::to_string(&attempts_summary_json(attempts, chosen)).unwrap_or_default(),
    ) {
        response.headers_mut().insert(
            axum::http::HeaderName::from_static(INTERNAL_ATTEMPTS_HEADER),
            value,
        );
    }
    if let Some(reason) = selection_reason_of(attempts, chosen) {
        if let Ok(value) = axum::http::HeaderValue::from_str(&reason) {
            response.headers_mut().insert(
                axum::http::HeaderName::from_static(INTERNAL_SELECTION_REASON_HEADER),
                value,
            );
        }
    }
}

/// 把一次来源内的尝试写进 unified 作用域的路由决策台账（best-effort，失败只告警）。
///
/// `attempts` 是 `(member, reason)` 列表；`chosen` 是最终成功的 member。
pub fn record_source_decision(
    source: &SourceSpec,
    model: &str,
    attempts: &[(String, &'static str)],
    chosen: Option<&str>,
    actor: Option<&crate::apikey::KeyActor>,
) {
    use buddy_switch_core::modules::route_decision::DecisionCandidate;

    let home = buddy_switch_core::modules::config::home_dir();
    let keep = buddy_switch_core::modules::route_decision::DEFAULT_ROUTE_LOG_KEEP;
    let log = crate::route_recording::open_log(&home, "unified", keep);
    let candidates: Vec<DecisionCandidate> = attempts
        .iter()
        .map(|(member, reason)| DecisionCandidate {
            uid: member.clone(),
            weight: 1.0,
            excluded: false,
            reason: Some((*reason).to_string()),
        })
        .collect();
    let meta = crate::route_recording::SelectionRecord {
        trace_id: actor
            .and_then(|actor| actor.trace_id.clone())
            .unwrap_or_default(),
        ts: buddy_switch_core::modules::config::now_ms(),
        model: model.to_string(),
        policy: format!("source:{}", source.kind.as_str()),
        sticky: attempts
            .first()
            .map(|(_, reason)| *reason == "sticky")
            .unwrap_or(false),
        chosen: chosen.map(str::to_string),
        failover: attempts.len() > 1,
        client: actor.and_then(|actor| actor.client.clone()),
        model_fallback: actor.and_then(|actor| actor.model_fallback()),
        middleware: actor
            .map(|actor| actor.middleware.clone())
            .unwrap_or_default(),
    };
    if let Err(err) = crate::route_recording::record_selection(&log, meta, candidates) {
        buddy_switch_core::modules::runtime_log::log(
            buddy_switch_core::modules::runtime_log::Level::Warn,
            "route-recording",
            &format!("写入统一网关来源决策台账失败：{err}"),
        );
    }
}

/// 来源类型 → 平台短标识（日志 / 观测字段 `sourceKind`）。
pub fn source_kind_str(kind: SourceKind) -> &'static str {
    kind.as_str()
}

/// 取该 Key 的账号白名单（`scope_mode=Selected` 时的 `scope_accounts`）。
///
/// 只对 Upstream 生效；Provider 单凭据无账号维度（DP-S5）忽略；Platform / External 沿用既有语义。
///
/// ## 为什么「指定范围但 `scope_accounts` 为空」必须 fail-closed
///
/// 上游账号台账没有「分组」维度：Key 若处于 `scope_mode=Selected` 且只勾了
/// `scope_groups`（或账号/分组都没勾），按「有过滤才过滤」的逻辑会退化成
/// **全池可用** —— 与 External 分支对同形的处置（传空名单让下游 `account_forbidden`
/// / 无候选）相反，等于把「指定范围」放大成「所有账号」。
/// 这里返回 `Some(vec![])`：driver 选号前过滤必然滤空 → 503 `upstream_no_account`。
pub fn upstream_account_whitelist(actor: &KeyActor) -> Option<Vec<String>> {
    if !matches!(actor.policy.scope_mode, crate::apikey::ScopeMode::Selected) {
        return None;
    }
    if !actor.policy.scope_accounts.is_empty() {
        return Some(actor.policy.scope_accounts.clone());
    }
    if !actor.policy.scope_groups.is_empty() {
        // 指定范围但只有分组（上游无分组维度）⇒ fail-closed，不退化成全池可用。
        return Some(Vec::new());
    }
    // Selected 但既没勾账号也没勾分组：与 External 分支同口径（None = 不限制）。
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apikey::{KeyPolicy, ScopeMode};

    fn actor(policy: KeyPolicy) -> KeyActor {
        let usage = std::sync::Arc::new(crate::key_usage::KeyUsageStore::new(
            std::path::PathBuf::from("upstream-whitelist-test-usage.json"),
        ));
        KeyActor::new("key-test", policy, usage, "unified")
    }

    #[test]
    fn upstream_whitelist_filters_only_selected_with_accounts() {
        // All 模式：忽略 scope_accounts（None = 不限制）。
        let all = KeyPolicy {
            scope_mode: ScopeMode::All,
            scope_accounts: vec!["acc-1".into()],
            ..Default::default()
        };
        assert_eq!(upstream_account_whitelist(&actor(all)), None);

        // Selected + 账号白名单：原样生效。
        let selected = KeyPolicy {
            scope_mode: ScopeMode::Selected,
            scope_accounts: vec!["acc-1".into(), "acc-2".into()],
            ..Default::default()
        };
        assert_eq!(
            upstream_account_whitelist(&actor(selected)),
            Some(vec!["acc-1".to_string(), "acc-2".to_string()])
        );
    }

    #[test]
    fn upstream_whitelist_selected_with_groups_only_fails_closed() {
        // 上游账号没有分组维度：只勾分组的 Key 不得退化成全池可用 ⇒ 空名单（滤空）。
        let by_group = KeyPolicy {
            scope_mode: ScopeMode::Selected,
            scope_accounts: Vec::new(),
            scope_groups: vec!["grp-a".into()],
            ..Default::default()
        };
        assert_eq!(upstream_account_whitelist(&actor(by_group)), Some(Vec::new()));

        // Selected 但两处都没勾：与 External 分支同口径（不限制）。
        let empty_selected = KeyPolicy {
            scope_mode: ScopeMode::Selected,
            ..Default::default()
        };
        assert_eq!(upstream_account_whitelist(&actor(empty_selected)), None);
    }

    #[test]
    fn estimate_request_tokens_uses_body_chars_and_declared_max_output() {        let body = serde_json::json!({
            "model": "m",
            "messages": [{"role": "user", "content": "hello"}],
            "max_tokens": 256
        });
        let (prompt, output) = estimate_request_tokens(&body);
        assert!(prompt >= 1);
        assert_eq!(output, 256);
        // 四种协议同义字段取最大；Gemini 走 generationConfig。
        let body = serde_json::json!({
            "max_completion_tokens": 100,
            "max_output_tokens": 300,
            "generationConfig": {"maxOutputTokens": 200}
        });
        assert_eq!(estimate_request_tokens(&body).1, 300);
        let body = serde_json::json!({"generationConfig": {"maxOutputTokens": 64}});
        assert_eq!(estimate_request_tokens(&body).1, 64);
        // 没声明输出上限 ⇒ 0（只预留 prompt 部分）；空体也至少估 1 个 prompt token。
        assert_eq!(estimate_request_tokens(&serde_json::json!({"messages": []})).1, 0);
        assert_eq!(estimate_request_tokens(&serde_json::json!({})).0, 1);
    }

    #[test]
    fn context_length_errors_normalize_to_unified_code() {
        let openai = r#"{"error":{"message":"This model's maximum context length is 8192 tokens.","type":"invalid_request_error","code":"context_length_exceeded"}}"#;
        let anthropic = r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 210000 tokens > 200000 maximum"}}"#;
        assert!(is_context_length_error("", openai));
        assert!(is_context_length_error("", anthropic));
        assert!(!is_context_length_error("invalid_request_error", "temperature must be <= 2"));
        let (status, kind, code, message) = normalize_source_error(StatusCode::BAD_REQUEST, "invalid_request_error", "upstream_request_invalid", openai);
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(kind, "invalid_request_error");
        assert_eq!(code, "context_length_exceeded");
        assert_eq!(message, openai);
        // 被包成 5xx 的超限文案也统一成 400 / context_length_exceeded。
        let (status, _, code, _) = normalize_source_error(StatusCode::BAD_GATEWAY, "api_error", "upstream_all_accounts_failed", anthropic);
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(code, "context_length_exceeded");
        // 非超限错误保留原 status / code。
        let (status, _, code, _) = normalize_source_error(StatusCode::BAD_GATEWAY, "api_error", "upstream_all_accounts_failed", "upstream timeout");
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(code, "dynamic");
    }

    // ── B2 onProvider / onAccount 钩子 ──

    struct HookRecorder {
        meta: crate::middleware::MiddlewareMeta,
        provider_calls: std::sync::atomic::AtomicUsize,
        account_calls: std::sync::atomic::AtomicUsize,
        reject_provider: bool,
    }

    impl crate::middleware::Middleware for HookRecorder {
        fn meta(&self) -> &crate::middleware::MiddlewareMeta {
            &self.meta
        }

        fn on_provider(
            &self,
            ctx: &mut crate::middleware::ProviderCtx,
        ) -> crate::middleware::MiddlewareInvoke {
            assert_eq!(ctx.provider_id, "prov-b2");
            assert_eq!(ctx.model, "m");
            assert_eq!(ctx.path, "/v1/chat/completions");
            self.provider_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.reject_provider {
                return crate::middleware::MiddlewareInvoke {
                    outcome: crate::middleware::MiddlewareOutcome::Reject {
                        code: "err.privacy.blocked".into(),
                        message: "blocked".into(),
                    },
                    fields: Vec::new(),
                };
            }
            crate::middleware::MiddlewareInvoke::default()
        }

        fn on_account(
            &self,
            ctx: &mut crate::middleware::AccountCtx,
        ) -> crate::middleware::MiddlewareInvoke {
            assert_eq!(ctx.provider_id, "prov-b2");
            assert!(ctx.account_ref.starts_with("acct_"), "{}", ctx.account_ref);
            assert!(!ctx.account_ref.contains("uid-1"), "{}", ctx.account_ref);
            self.account_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            crate::middleware::MiddlewareInvoke::default()
        }
    }

    fn hook_chain(
        reject_provider: bool,
    ) -> (
        std::sync::Arc<crate::middleware::MiddlewareChain>,
        std::sync::Arc<HookRecorder>,
    ) {
        let recorder = std::sync::Arc::new(HookRecorder {
            meta: crate::middleware::MiddlewareMeta {
                id: "mw-b2".into(),
                order: 10,
                hooks: vec![
                    crate::middleware::Hook::OnProvider,
                    crate::middleware::Hook::OnAccount,
                ],
                on_error: crate::middleware::OnError::Keep,
                timeout_ms: 50,
            },
            provider_calls: std::sync::atomic::AtomicUsize::new(0),
            account_calls: std::sync::atomic::AtomicUsize::new(0),
            reject_provider,
        });
        let chain = crate::middleware::MiddlewareChain::from_items(vec![
            recorder.clone() as std::sync::Arc<dyn crate::middleware::Middleware>,
        ]);
        (std::sync::Arc::new(chain), recorder)
    }

    #[tokio::test]
    async fn attempt_hooks_fire_once_per_attempt_with_hmac_account_ref() {
        let (chain, recorder) = hook_chain(false);
        run_attempt_hooks_with(
            &chain,
            "prov-b2",
            "m",
            0,
            "uid-1",
            "/v1/chat/completions",
        )
        .await
        .expect("默认放行");
        assert_eq!(
            recorder.provider_calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "onProvider 每次尝试一次"
        );
        assert_eq!(
            recorder.account_calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "onAccount 每次账号尝试一次"
        );

        // 空链零调用、零报错。
        let empty = crate::middleware::MiddlewareChain::empty();
        run_attempt_hooks_with(&empty, "prov-b2", "m", 0, "uid-1", "/x")
            .await
            .expect("空链放行");
        assert_eq!(
            recorder.provider_calls.load(std::sync::atomic::Ordering::SeqCst),
            1
        );
    }

    #[tokio::test]
    async fn attempt_hooks_reject_stops_before_account_hook() {
        let (chain, recorder) = hook_chain(true);
        let error = run_attempt_hooks_with(
            &chain,
            "prov-b2",
            "m",
            2,
            "uid-1",
            "/v1/chat/completions",
        )
        .await
        .expect_err("onProvider Reject 必须中断");
        assert_eq!(error.code, "err.privacy.blocked");
        assert_eq!(error.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            recorder.provider_calls.load(std::sync::atomic::Ordering::SeqCst),
            1
        );
        assert_eq!(
            recorder.account_calls.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "onProvider 拒绝后不得再调 onAccount"
        );
    }
}