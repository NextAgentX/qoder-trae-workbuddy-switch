//! P4 供应商扩展域 → 网关执行策略（纯函数，便于单测）。
//!
//! 设计依据：`docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md` §5.6（magpie 能力 → 网关执行点）：
//! - `limits.*` → 供应商级并发 / RPM / 排队等待 / Key 冷却覆盖（`sources/throttle` + `sources/key_pool`）；
//! - `failover.*` → 首字门槛（`first_token_timeout_ms`）与粘性有效期覆盖（`affinity_ttl_ms`）；
//! - `pricing.*` → 单次请求成本倍率（`priceRate` × `rateWindows` 匹配窗口）；
//! - `request.*` → 请求体附加字段 / 透传头白名单 / 回复头 / `streamOff`；
//! - `transport.*` → 代理覆盖（优先于旧 `proxyUrl`）/ `insecureTls` / `http1`。
//!
//! 优先级统一为「供应商 → 全局 → 默认」，与 `ProviderRecord::resolve()` 同口径。

use std::collections::BTreeMap;

use buddy_switch_core::modules::providers::{
    self, ModelProxyChoice, ProviderFailover, ProviderLimits, ProviderPricing, ProviderRequest,
    ProviderTransport,
};
use chrono::{Local, TimeZone, Timelike};
use serde_json::Value;

/// Key 冷却默认时长（与 `sources::key_pool::DEFAULT_KEY_COOLDOWN_MS` 一致）。
pub const DEFAULT_REST_MS: i64 = 60_000;

/// 生效的供应商级限流参数（未设的项继承网关全局）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectiveLimits {
    pub max_concurrency: usize,
    pub max_rpm: u32,
    pub account_concurrency: usize,
    pub account_max_rpm: u32,
    pub queue_wait_ms: u64,
    /// Key 失败冷却时长（毫秒）。
    pub rest_ms: i64,
    /// `limits.limitRestOff=true`：失败 Key 不进冷却（仍在池内轮转）。
    pub rest_off: bool,
    /// `limits.maxAccounts`：候选账号 / Key 上限（未设 = 不限）。
    pub max_accounts: Option<u32>,
    /// `limits.queueLimit`：排队等待者上限（未设 = 不限）。
    pub queue_limit: Option<u32>,
    /// `limits.maxSessions`：并发会话（粘性绑定）上限（未设 = 不限）。
    pub max_sessions: Option<u32>,
    /// `limits.quotaResetAt`：配额耗尽时的冷却截止时间戳（毫秒）。
    pub quota_reset_at: Option<i64>,
    /// `limits.restCap`：同一 Key 连续冷却次数上限（未设 = 不限）。
    pub rest_cap: Option<u32>,
    /// `failover.patienceMs`：故障转移耐心期（毫秒；0 / 未设 = 未配置）。
    pub patience_ms: Option<u64>,
    /// `failover.firstTokenTimeoutMs`：首字超时（毫秒；回落全局，0 / 未设 = 未配置）。
    pub first_token_timeout_ms: Option<u64>,
    /// `failover.affinityTtlMs`：会话粘性有效期（毫秒；0 / 未设 = 沿用表 TTL）。
    pub affinity_ttl_ms: Option<u64>,
}

/// 采集全局默认（`gateway_unified.json` 的 5 个既有参数）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalLimits {
    pub max_concurrency: usize,
    pub max_rpm: u32,
    pub account_concurrency: usize,
    pub account_max_rpm: u32,
    pub queue_wait_ms: u64,
}

impl GlobalLimits {
    pub fn from_config(cfg: &crate::unified::config::UnifiedGatewayConfig) -> Self {
        Self {
            max_concurrency: cfg.source_max_concurrency,
            max_rpm: cfg.source_max_rpm,
            account_concurrency: cfg.account_max_concurrency,
            account_max_rpm: cfg.account_max_rpm,
            queue_wait_ms: cfg.queue_max_wait_ms,
        }
    }
}

/// 供应商 `limits.*` 覆盖全局默认：`maxConcurrency / accountConcurrency / queueWaitMs`
/// 仅在 > 0 时生效（0 视为未设）；`maxRpm` 允许显式 0 表示取消全局 RPM 限制。
///
/// 旧签名保留不变（无 failover 视角），内部委托 [`Self::effective_limits_with_failover`]。
pub fn effective_limits(limits: Option<&ProviderLimits>, global: &GlobalLimits) -> EffectiveLimits {
    effective_limits_with_failover(limits, None, global)
}

/// 供应商 `limits.*` + `failover.*` 合并后的生效参数。
///
/// - `limits` 覆盖全局；未设项继承 `global`；
/// - `failover.affinityTtlMs / patienceMs / firstTokenTimeoutMs` 透传进 [`EffectiveLimits`]；
/// - `firstTokenTimeoutMs` 优先取 failover，缺省回落 `global`（调用方传 `None` 表示全局未配）。
pub fn effective_limits_with_failover(
    limits: Option<&ProviderLimits>,
    failover: Option<&ProviderFailover>,
    global: &GlobalLimits,
) -> EffectiveLimits {
    let positive_u32 = |v: Option<u32>| v.filter(|n| *n > 0);
    let max_concurrency = positive_u32(limits.and_then(|l| l.max_concurrency))
        .map(|n| n as usize)
        .unwrap_or(global.max_concurrency);
    let account_concurrency = positive_u32(limits.and_then(|l| l.account_concurrency))
        .map(|n| n as usize)
        .unwrap_or(global.account_concurrency);
    let max_rpm = limits.and_then(|l| l.max_rpm).unwrap_or(global.max_rpm);
    let queue_wait_ms = limits
        .and_then(|l| l.queue_wait_ms)
        .filter(|ms| *ms > 0)
        .unwrap_or(global.queue_wait_ms);
    let rest_ms = limits
        .and_then(|l| l.quota_rest_sec)
        .filter(|sec| *sec > 0)
        .map(|sec| (sec.min(86_400) as i64).saturating_mul(1000))
        .unwrap_or(DEFAULT_REST_MS);
    EffectiveLimits {
        max_concurrency,
        max_rpm,
        account_concurrency,
        account_max_rpm: global.account_max_rpm,
        queue_wait_ms,
        rest_ms,
        rest_off: limits.and_then(|l| l.limit_rest_off).unwrap_or(false),
        max_accounts: limits.and_then(|l| l.max_accounts),
        queue_limit: limits.and_then(|l| l.queue_limit),
        max_sessions: limits.and_then(|l| l.max_sessions),
        quota_reset_at: limits.and_then(|l| l.quota_reset_at),
        rest_cap: limits.and_then(|l| l.rest_cap),
        patience_ms: failover
            .and_then(|f| f.patience_ms)
            .filter(|ms| *ms > 0),
        first_token_timeout_ms: effective_first_token_timeout_ms(failover, None),
        affinity_ttl_ms: failover
            .and_then(|f| f.affinity_ttl_ms)
            .filter(|ms| *ms > 0),
    }
}

/// 失败冷却截止时间（毫秒时间戳）。
///
/// - 配额耗尽（`quota_exhausted=true`）且 `quota_reset_at > now_ms` ⇒ 冷却到配额重置时刻；
/// - 否则 `now_ms + rest_ms`（`rest_ms < 0` 按 0 处理，避免溢出）。
pub fn failure_rest_until_ms(
    now_ms: i64,
    rest_ms: i64,
    quota_exhausted: bool,
    quota_reset_at: Option<i64>,
) -> i64 {
    if quota_exhausted {
        if let Some(reset) = quota_reset_at {
            if reset > now_ms {
                return reset;
            }
        }
    }
    now_ms.saturating_add(rest_ms.max(0))
}

/// 连续冷却次数是否已达 `rest_cap` 上限。
///
/// `Some(cap)` 且 `rest_count >= cap` ⇒ true（`cap = 0` 表示不允许再冷却，任一失败即达上限）；
/// `None` ⇒ 不限。
pub fn rest_cap_reached(rest_count: u32, rest_cap: Option<u32>) -> bool {
    match rest_cap {
        Some(cap) => rest_count >= cap,
        None => false,
    }
}

/// 故障转移耐心期截止时间；`Some(0)` / `None` 视为未配置 ⇒ `None`。
pub fn patience_deadline_ms(now_ms: i64, patience_ms: Option<u64>) -> Option<i64> {
    match patience_ms {
        Some(ms) if ms > 0 => Some(now_ms.saturating_add(ms as i64)),
        _ => None,
    }
}

/// 生效首字超时：failover 优先，缺省回落全局 `global_ms`；0 视为未配置。
pub fn effective_first_token_timeout_ms(
    failover: Option<&ProviderFailover>,
    global_ms: Option<u64>,
) -> Option<u64> {
    failover
        .and_then(|f| f.first_token_timeout_ms)
        .filter(|v| *v > 0)
        .or(global_ms)
        .filter(|v| *v > 0)
}

/// 生效粘性有效期：failover.affinityTtlMs 优先，缺省回落全局粘性 TTL（`global_ttl_ms`）；
/// 0 视为未配置（调用方回落到表 TTL）。
pub fn effective_affinity_ttl_ms(
    failover: Option<&ProviderFailover>,
    global_ttl_ms: Option<u64>,
) -> Option<u64> {
    failover
        .and_then(|f| f.affinity_ttl_ms)
        .filter(|v| *v > 0)
        .or(global_ttl_ms)
        .filter(|v| *v > 0)
}

/// 生效代理选择：`model_proxies` 精确 / 最长通配命中优先 → `transport.proxy` → 旧 `proxyUrl` → 系统默认。
///
/// 返回 `ModelProxyChoice`：`Url` 显式代理 / `Direct` 直连 / `Global` 跟随系统默认。
pub fn effective_proxy_choice(
    transport_proxy: Option<&str>,
    legacy_proxy_url: Option<&str>,
    model_proxies: Option<&BTreeMap<String, String>>,
    model: &str,
) -> ModelProxyChoice {
    let legacy = transport_proxy
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| legacy_proxy_url.map(str::trim).filter(|s| !s.is_empty()));
    let legacy_choice = match legacy {
        Some(raw) if raw.eq_ignore_ascii_case("direct") => Some(ModelProxyChoice::Direct),
        Some(raw) if raw.eq_ignore_ascii_case("global") || raw.eq_ignore_ascii_case("system") => {
            None
        }
        Some(raw) => Some(ModelProxyChoice::Url(raw.to_string())),
        None => None,
    };
    // 只看 model_proxies 命中结果（`direct` / URL）；`global` 或未命中 = 回落供应商级代理。
    match providers::resolve_model_proxy(None, model_proxies, model) {
        Some(ModelProxyChoice::Direct) => ModelProxyChoice::Direct,
        Some(ModelProxyChoice::Url(url)) => ModelProxyChoice::Url(url.trim().to_string()),
        Some(ModelProxyChoice::Global) | None => {
            legacy_choice.unwrap_or(ModelProxyChoice::Global)
        }
    }
}

/// `transport.*` 的客户端开关：`(insecureTls, http1)`。
pub fn transport_flags(transport: Option<&ProviderTransport>) -> (bool, bool) {
    let insecure_tls = transport.and_then(|t| t.insecure_tls).unwrap_or(false);
    let http1 = transport.and_then(|t| t.http1).unwrap_or(false);
    (insecure_tls, http1)
}

/// 合并 `request.extraBody` 到上游请求体：`null` 值 = 删除该键；`model` / `stream`
/// 由网关路由与传输层管控，不允许被 `extraBody` 改写。
pub fn apply_extra_body(body: &mut Value, extra: Option<&BTreeMap<String, Value>>) {
    let Some(extra) = extra else { return };
    let Some(object) = body.as_object_mut() else {
        return;
    };
    for (key, value) in extra {
        if key == "model" || key == "stream" {
            continue;
        }
        if value.is_null() {
            object.remove(key);
        } else {
            object.insert(key.clone(), value.clone());
        }
    }
}

/// `request.passHeaders` 白名单判定：拒绝鉴权 / 逐跳 / 由网关重算的头。
pub fn pass_header_allowed(name: &str) -> bool {
    const DENY: &[&str] = &[
        "authorization",
        "proxy-authorization",
        "x-api-key",
        "x-goog-api-key",
        "cookie",
        "set-cookie",
        "host",
        "content-length",
        "content-type",
        "connection",
        "keep-alive",
        "transfer-encoding",
        "upgrade",
        "te",
        "trailer",
        "accept-encoding",
        "accept",
        "anthropic-version",
    ];
    let lowered = name.trim().to_ascii_lowercase();
    if lowered.is_empty() || !lowered.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return false;
    }
    !DENY.contains(&lowered.as_str())
}

/// 回复头 / 透传头可用性校验（名字必须是合法 header 名）。
pub fn reply_header_value_ok(value: &str) -> bool {
    !value.contains('\r') && !value.contains('\n')
}

/// `request.streamOff=true`：强制非流式（上游请求体 `stream=false`，且不请求 SSE）。
pub fn effective_stream(requested: bool, request: Option<&ProviderRequest>) -> bool {
    requested && !request.and_then(|r| r.stream_off).unwrap_or(false)
}

/// 把 `HH:MM` / `HH:MM:SS` 解析为当天的分钟数。
fn parse_hhmm(raw: &str) -> Option<u32> {
    let mut parts = raw.trim().split(':');
    let hour: u32 = parts.next()?.trim().parse().ok()?;
    let minute: u32 = parts.next()?.trim().parse().ok()?;
    let second: u32 = parts.next().unwrap_or("0").trim().parse().unwrap_or(0);
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some(hour * 60 + minute)
}

/// 命中当前本地时间（`HH:MM`，左闭右开，跨零点窗口按环绕处理）的分时倍率。
pub fn rate_window_at(pricing: &ProviderPricing, now_ms: i64) -> Option<f64> {
    let dt = Local.timestamp_millis_opt(now_ms).single()?;
    let minute_of_day =
        (dt.hour() * 60 + dt.minute()) as f64 + dt.second() as f64 / 60.0;
    for window in &pricing.rate_windows {
        let (Some(start), Some(end)) = (parse_hhmm(&window.start), parse_hhmm(&window.end)) else {
            continue;
        };
        if !window.rate.is_finite() || window.rate < 0.0 {
            continue;
        }
        let start = start as f64;
        let end = end as f64;
        let matched = if start <= end {
            minute_of_day >= start && minute_of_day < end
        } else {
            minute_of_day >= start || minute_of_day < end
        };
        if matched {
            return Some(window.rate);
        }
    }
    None
}

/// 按归一化 key（trim + 小写）查 `key → rate` 映射；命中且为有限正数才返回。
/// 0 / 非有限视为未设置（与 magpie `KeyPriceRate` / `EndpointPriceRate` 的 `r > 0` 口径一致）。
fn lookup_positive_rate(map: &std::collections::BTreeMap<String, f64>, needle: &str) -> Option<f64> {
    map.iter()
        .find(|(key, _)| key.trim().to_ascii_lowercase() == needle)
        .map(|(_, value)| *value)
        .filter(|value| value.is_finite() && *value > 0.0)
}

/// P6 单次调用基础成本倍率（不含 `rateWindows`）：
/// `keyPriceRates[key]`（>0，最高优先）
/// → `endpointPriceRates[api]`（>0）
/// → `topUpRate × keyRateFactors[key]`（`topUpRate > 0` 且拿到 key_ref 时，factor 缺省 1）
/// → `priceRate`（缺省 1.0）。
pub fn base_price_rate(
    pricing: Option<&ProviderPricing>,
    key_ref: Option<&str>,
    api: Option<&str>,
) -> f64 {
    let Some(pricing) = pricing else { return 1.0 };
    let key = key_ref
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty());
    if let Some(key) = key.as_deref() {
        if let Some(rate) = lookup_positive_rate(&pricing.key_price_rates, key) {
            return rate;
        }
    }
    if let Some(api) = api.map(|value| value.trim().to_ascii_lowercase()).filter(|value| !value.is_empty()) {
        if let Some(rate) = lookup_positive_rate(&pricing.endpoint_price_rates, &api) {
            return rate;
        }
    }
    if let (Some(key), Some(top_up)) = (
        key.as_deref(),
        pricing.top_up_rate.filter(|rate| rate.is_finite() && *rate > 0.0),
    ) {
        let factor = lookup_positive_rate(&pricing.key_rate_factors, key).unwrap_or(1.0);
        let total = top_up * factor;
        if total.is_finite() && total >= 0.0 {
            return total;
        }
    }
    pricing
        .price_rate
        .filter(|rate| rate.is_finite() && *rate >= 0.0)
        .unwrap_or(1.0)
}

/// P6 生效成本倍率：`base_price_rate`（key → endpoint → topUp×factor → priceRate）
/// × 命中的分时窗口 `rate`（`rateWindows` 继续相乘）。非有限 / 负数按 1.0 处理；结果不小于 0。
pub fn price_multiplier_with(
    pricing: Option<&ProviderPricing>,
    key_ref: Option<&str>,
    api: Option<&str>,
    now_ms: i64,
) -> f64 {
    let Some(pricing) = pricing else { return 1.0 };
    let base = base_price_rate(Some(pricing), key_ref, api);
    let window = rate_window_at(pricing, now_ms).unwrap_or(1.0);
    let total = base * window;
    if total.is_finite() && total >= 0.0 {
        total
    } else {
        1.0
    }
}

/// 生效成本倍率（无 key / endpoint 上下文时的兼容入口）：
/// `pricing.priceRate`（缺省 1.0）× 命中的分时窗口 `rate`。
pub fn price_multiplier(pricing: Option<&ProviderPricing>, now_ms: i64) -> f64 {
    price_multiplier_with(pricing, None, None, now_ms)
}

/// `limits.maxImages`：统计入站请求体里的图片块数量（纯函数；不知道的节点按 0 计）。
///
/// 覆盖常见三种入站协议的形状：
/// - OpenAI Chat / Responses：`content[]` / `input[]` 中 `type` 为 `image_url` / `input_image` 的块；
/// - Anthropic Messages：`content[]` 中 `type == "image"` 的块（含 tool_result 内的嵌套 content）；
/// - Gemini `parts`：带 `inlineData` / `fileData`（snake_case 同义）且 mime 以 `image/` 开头的块。
///
/// 递归遍历整个 JSON，图片块对象本身计 1，其子字段继续向下找（不在图片块内部重复计数）。
pub fn count_request_images(body: &Value) -> u32 {
    fn mime_is_image(inner: &Value) -> Option<bool> {
        let mime = inner
            .get("mimeType")
            .or_else(|| inner.get("mime_type"))
            .and_then(Value::as_str)?;
        Some(mime.trim().to_ascii_lowercase().starts_with("image/"))
    }

    fn is_image_part(map: &serde_json::Map<String, Value>) -> bool {
        if matches!(
            map.get("type").and_then(Value::as_str),
            Some("image_url" | "input_image" | "image")
        ) {
            return true;
        }
        for key in ["inlineData", "inline_data", "fileData", "file_data"] {
            if let Some(inner) = map.get(key) {
                if mime_is_image(inner) == Some(true) {
                    return true;
                }
            }
        }
        false
    }

    fn walk(value: &Value) -> u32 {
        match value {
            Value::Object(map) => {
                let own = u32::from(is_image_part(map));
                own.saturating_add(map.values().map(walk).sum::<u32>())
            }
            Value::Array(items) => items.iter().map(walk).sum(),
            _ => 0,
        }
    }

    walk(body)
}

/// P4 `catalog.effortOverrides`：模型 → 思考档覆盖。
///
/// 只在出站请求体**已有**思考档字段时改写，不凭空新增字段（避免破坏上游协议形状）：
/// - OpenAI Chat：`reasoning_effort`（字符串）；
/// - OpenAI Responses：`reasoning.effort`（对象内字符串）；
/// - Anthropic：`output_config.effort`（对象内字符串）。
///
/// `effort` trim 为空则不处理；返回是否发生改写。
pub fn apply_effort_override(body: &mut Value, effort: &str) -> bool {
    let effort = effort.trim();
    if effort.is_empty() {
        return false;
    }
    let Some(obj) = body.as_object_mut() else { return false };
    let mut changed = false;
    if obj.get("reasoning_effort").is_some_and(Value::is_string) {
        obj.insert("reasoning_effort".to_string(), Value::String(effort.to_string()));
        changed = true;
    }
    for key in ["reasoning", "output_config"] {
        if let Some(inner) = obj.get_mut(key).and_then(Value::as_object_mut) {
            if inner.get("effort").is_some_and(Value::is_string) {
                inner.insert("effort".to_string(), Value::String(effort.to_string()));
                changed = true;
            }
        }
    }
    changed
}

/// P4 `request.additionalTools`：把配置的附加工具声明并入出站请求体 `tools[]`。
///
/// - 空列表 ⇒ 不改；
/// - `tools` 缺省 / `null` ⇒ 新建数组；已有数组 ⇒ 追加（同值不重复）；
/// - `tools` 存在但不是数组 ⇒ 不改（返回 `false`，避免覆盖上游协议形状）。
pub fn apply_additional_tools(body: &mut Value, tools: &[Value]) -> bool {
    if tools.is_empty() {
        return false;
    }
    let Some(obj) = body.as_object_mut() else { return false };
    let entry = obj.entry("tools").or_insert_with(|| Value::Array(Vec::new()));
    let Some(arr) = entry.as_array_mut() else { return false };
    let mut changed = false;
    for tool in tools {
        if !arr.iter().any(|existing| existing == tool) {
            arr.push(tool.clone());
            changed = true;
        }
    }
    changed
}

/// P4 `request.flex`：启用 Flex 低优档 ⇒ 出站请求体写入 `service_tier: "flex"`。
///
/// 请求已自带非空 `service_tier` 时保持原值（尊重调用方显式档位）；`flex=false` / 非对象不改。
pub fn apply_flex_tier(body: &mut Value, flex: bool) -> bool {
    if !flex {
        return false;
    }
    let Some(obj) = body.as_object_mut() else { return false };
    if obj.get("service_tier").is_some_and(|value| !value.is_null()) {
        return false;
    }
    obj.insert("service_tier".to_string(), Value::String("flex".to_string()));
    true
}

/// 本地时间构造工具（测试用）：给定年月日时分秒 → Unix 毫秒（按本机时区）。
pub fn local_ms(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
    Local
        .with_ymd_and_hms(year, month, day, hour, minute, 0)
        .single()
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use buddy_switch_core::modules::providers::{
        ProviderFailover, ProviderRateWindow, ProviderRequest,
    };

    fn globals() -> GlobalLimits {
        GlobalLimits {
            max_concurrency: 8,
            max_rpm: 0,
            account_concurrency: 4,
            account_max_rpm: 0,
            queue_wait_ms: 30_000,
        }
    }

    #[test]
    fn limits_override_global_only_when_set() {
        let g = globals();
        let none = effective_limits(None, &g);
        assert_eq!(none.max_concurrency, 8);
        assert_eq!(none.max_rpm, 0);
        assert_eq!(none.account_concurrency, 4);
        assert_eq!(none.queue_wait_ms, 30_000);
        assert_eq!(none.rest_ms, DEFAULT_REST_MS);
        assert!(!none.rest_off);

        let limits = ProviderLimits {
            max_concurrency: Some(2),
            max_rpm: Some(30),
            account_concurrency: Some(1),
            queue_wait_ms: Some(5_000),
            quota_rest_sec: Some(12),
            limit_rest_off: Some(true),
            ..Default::default()
        };
        let eff = effective_limits(Some(&limits), &g);
        assert_eq!(eff.max_concurrency, 2);
        assert_eq!(eff.max_rpm, 30);
        assert_eq!(eff.account_concurrency, 1);
        assert_eq!(eff.queue_wait_ms, 5_000);
        assert_eq!(eff.rest_ms, 12_000);
        assert!(eff.rest_off);

        // 显式 0：maxRpm=0 表示取消 RPM 限制；maxConcurrency=0 视为未设。
        let zero = ProviderLimits {
            max_concurrency: Some(0),
            max_rpm: Some(0),
            ..Default::default()
        };
        let eff = effective_limits(Some(&zero), &g);
        assert_eq!(eff.max_concurrency, 8);
        assert_eq!(eff.max_rpm, 0);
    }

    #[test]
    fn effective_limits_with_failover_passes_through_new_fields() {
        let g = globals();
        let limits = ProviderLimits {
            max_accounts: Some(5),
            queue_limit: Some(3),
            max_sessions: Some(10),
            quota_reset_at: Some(1_700_000_000_000),
            rest_cap: Some(4),
            ..Default::default()
        };
        let failover = ProviderFailover {
            patience_ms: Some(2_500),
            first_token_timeout_ms: Some(8_000),
            affinity_ttl_ms: Some(600_000),
            ..Default::default()
        };
        let eff = effective_limits_with_failover(Some(&limits), Some(&failover), &g);
        assert_eq!(eff.max_accounts, Some(5));
        assert_eq!(eff.queue_limit, Some(3));
        assert_eq!(eff.max_sessions, Some(10));
        assert_eq!(eff.quota_reset_at, Some(1_700_000_000_000));
        assert_eq!(eff.rest_cap, Some(4));
        assert_eq!(eff.patience_ms, Some(2_500));
        assert_eq!(eff.first_token_timeout_ms, Some(8_000));
        assert_eq!(eff.affinity_ttl_ms, Some(600_000));

        // 无 limits / failover ⇒ 新字段全部 None，旧字段回落全局。
        let bare = effective_limits_with_failover(None, None, &g);
        assert_eq!(bare.max_accounts, None);
        assert_eq!(bare.queue_limit, None);
        assert_eq!(bare.max_sessions, None);
        assert_eq!(bare.quota_reset_at, None);
        assert_eq!(bare.rest_cap, None);
        assert_eq!(bare.patience_ms, None);
        assert_eq!(bare.first_token_timeout_ms, None);
        assert_eq!(bare.affinity_ttl_ms, None);
        assert_eq!(bare.max_concurrency, 8);

        // 0 值耐心期 / 粘性 TTL 视为未配置。
        let zero = ProviderFailover {
            patience_ms: Some(0),
            affinity_ttl_ms: Some(0),
            first_token_timeout_ms: Some(0),
            ..Default::default()
        };
        let eff_zero = effective_limits_with_failover(None, Some(&zero), &g);
        assert_eq!(eff_zero.patience_ms, None);
        assert_eq!(eff_zero.affinity_ttl_ms, None);
        assert_eq!(eff_zero.first_token_timeout_ms, None);
    }

    #[test]
    fn failure_rest_until_ms_prefers_quota_reset_when_exhausted() {
        let now = 1_000_000;
        // 未耗尽 ⇒ now + rest（负数 rest 按 0）。
        assert_eq!(failure_rest_until_ms(now, 60_000, false, Some(now + 10_000)), now + 60_000);
        assert_eq!(failure_rest_until_ms(now, -5, false, None), now);
        // 耗尽且重置时刻在未来 ⇒ 到重置时刻。
        assert_eq!(
            failure_rest_until_ms(now, 60_000, true, Some(now + 10_000)),
            now + 10_000
        );
        // 耗尽但重置时刻已过 / 未设 ⇒ now + rest。
        assert_eq!(failure_rest_until_ms(now, 60_000, true, Some(now - 10_000)), now + 60_000);
        assert_eq!(failure_rest_until_ms(now, 60_000, true, None), now + 60_000);
    }

    #[test]
    fn rest_cap_reached_semantics() {
        assert!(!rest_cap_reached(0, None));
        assert!(!rest_cap_reached(1, None));
        assert!(!rest_cap_reached(2, Some(3)));
        assert!(rest_cap_reached(3, Some(3)));
        assert!(rest_cap_reached(5, Some(3)));
        // cap = 0：任一失败即视为达上限。
        assert!(rest_cap_reached(1, Some(0)));
        assert!(rest_cap_reached(0, Some(0)));
    }

    #[test]
    fn patience_deadline_ms_semantics() {
        assert_eq!(patience_deadline_ms(1_000, Some(2_000)), Some(3_000));
        assert_eq!(patience_deadline_ms(1_000, Some(0)), None);
        assert_eq!(patience_deadline_ms(1_000, None), None);
    }

    #[test]
    fn effective_first_token_timeout_fails_over_to_global() {
        let fail = ProviderFailover { first_token_timeout_ms: Some(5_000), ..Default::default() };
        assert_eq!(effective_first_token_timeout_ms(Some(&fail), Some(1_000)), Some(5_000));
        assert_eq!(effective_first_token_timeout_ms(None, Some(1_000)), Some(1_000));
        // 0 值视为未配置，继续回落全局。
        let zero = ProviderFailover { first_token_timeout_ms: Some(0), ..Default::default() };
        assert_eq!(effective_first_token_timeout_ms(Some(&zero), Some(1_000)), Some(1_000));
        assert_eq!(effective_first_token_timeout_ms(None, None), None);
    }

    #[test]
    fn effective_affinity_ttl_fails_over_to_global() {
        let fail = ProviderFailover { affinity_ttl_ms: Some(600_000), ..Default::default() };
        assert_eq!(effective_affinity_ttl_ms(Some(&fail), Some(300_000)), Some(600_000));
        assert_eq!(effective_affinity_ttl_ms(None, Some(300_000)), Some(300_000));
        let zero = ProviderFailover { affinity_ttl_ms: Some(0), ..Default::default() };
        assert_eq!(effective_affinity_ttl_ms(Some(&zero), Some(300_000)), Some(300_000));
        assert_eq!(effective_affinity_ttl_ms(None, None), None);
    }

    #[test]
    fn proxy_choice_transport_overrides_legacy_and_model_proxy_wins() {
        let mut model_proxies = BTreeMap::new();
        model_proxies.insert("gpt-*".to_string(), "http://model-proxy:8080".to_string());
        // model_proxies 命中优先于 transport / legacy。
        assert_eq!(
            effective_proxy_choice(
                Some("http://transport:7890"),
                Some("http://legacy:7890"),
                Some(&model_proxies),
                "gpt-5"
            ),
            ModelProxyChoice::Url("http://model-proxy:8080".into())
        );
        // 未命中 → transport.proxy 覆盖旧 proxyUrl。
        assert_eq!(
            effective_proxy_choice(
                Some("http://transport:7890"),
                Some("http://legacy:7890"),
                Some(&model_proxies),
                "claude-x"
            ),
            ModelProxyChoice::Url("http://transport:7890".into())
        );
        // transport 为空 → 回落旧 proxyUrl。
        assert_eq!(
            effective_proxy_choice(Some("  "), Some("socks5h://127.0.0.1:1080"), None, "m"),
            ModelProxyChoice::Url("socks5h://127.0.0.1:1080".into())
        );
        // 都没有 → 系统默认；显式 direct → 直连。
        assert_eq!(effective_proxy_choice(None, None, None, "m"), ModelProxyChoice::Global);
        assert_eq!(
            effective_proxy_choice(Some("direct"), None, None, "m"),
            ModelProxyChoice::Direct
        );
    }

    #[test]
    fn extra_body_merges_and_protects_model_and_stream() {
        let mut body = serde_json::json!({"model":"m1","stream":true,"temperature":1.0,"top_p":0.9});
        let mut extra = BTreeMap::new();
        extra.insert("temperature".to_string(), serde_json::json!(0.2));
        extra.insert("top_p".to_string(), Value::Null);
        extra.insert("reasoning_effort".to_string(), serde_json::json!("high"));
        extra.insert("model".to_string(), serde_json::json!("evil"));
        extra.insert("stream".to_string(), serde_json::json!(false));
        apply_extra_body(&mut body, Some(&extra));
        assert_eq!(body["temperature"], serde_json::json!(0.2));
        assert!(body.get("top_p").is_none(), "null 值表示删除该键");
        assert_eq!(body["reasoning_effort"], serde_json::json!("high"));
        assert_eq!(body["model"], serde_json::json!("m1"));
        assert_eq!(body["stream"], serde_json::json!(true));
    }

    #[test]
    fn pass_header_whitelist_blocks_auth_and_hop_by_hop() {
        assert!(pass_header_allowed("X-Request-Id"));
        assert!(pass_header_allowed("x-title"));
        for denied in [
            "Authorization",
            "x-api-key",
            "Cookie",
            "Content-Length",
            "Connection",
            "accept-encoding",
            "anthropic-version",
            "bad header",
        ] {
            assert!(!pass_header_allowed(denied), "{denied} 不应透传");
        }
    }

    #[test]
    fn stream_off_forces_non_stream() {
        let off = ProviderRequest {
            stream_off: Some(true),
            ..Default::default()
        };
        assert!(!effective_stream(true, Some(&off)));
        assert!(!effective_stream(false, Some(&off)));
        assert!(effective_stream(true, None));
    }

    #[test]
    fn price_multiplier_multiplies_rate_and_matching_window() {
        let morning = local_ms(2026, 12, 26, 10, 30);
        let pricing = ProviderPricing {
            price_rate: Some(1.5),
            rate_windows: vec![
                ProviderRateWindow {
                    start: "09:00".into(),
                    end: "18:00".into(),
                    rate: 0.8,
                },
                ProviderRateWindow {
                    start: "22:00".into(),
                    end: "06:00".into(),
                    rate: 0.5,
                },
            ],
            ..Default::default()
        };
        let m = price_multiplier(Some(&pricing), morning);
        assert!((m - 1.2).abs() < 1e-9, "1.5 × 0.8 = 1.2，实际 {m}");

        // 跨零点窗口：23:00 命中 22:00-06:00。
        let night = local_ms(2026, 12, 26, 23, 0);
        let n = price_multiplier(Some(&pricing), night);
        assert!((n - 0.75).abs() < 1e-9, "1.5 × 0.5 = 0.75，实际 {n}");

        // 未命中窗口 → 仅 priceRate。
        let afternoon_outside = local_ms(2026, 12, 26, 20, 0);
        let o = price_multiplier(Some(&pricing), afternoon_outside);
        assert!((o - 1.5).abs() < 1e-9);

        // 无 pricing → 1.0；非法值回落 1.0。
        assert_eq!(price_multiplier(None, morning), 1.0);
        let bad = ProviderPricing {
            price_rate: Some(f64::NAN),
            ..Default::default()
        };
        assert_eq!(price_multiplier(Some(&bad), morning), 1.0);
    }

    #[test]
    fn p6_base_price_rate_priority_key_endpoint_topup_factor_pricerate() {
        use std::collections::BTreeMap;
        let morning = local_ms(2026, 12, 26, 10, 30);
        let pricing = ProviderPricing {
            price_rate: Some(1.5),
            top_up_rate: Some(2.0),
            key_price_rates: BTreeMap::from([("k3".to_string(), 0.8), ("zero".to_string(), 0.0)]),
            key_rate_factors: BTreeMap::from([("k1".to_string(), 0.5), ("k2".to_string(), 1.25)]),
            endpoint_price_rates: BTreeMap::from([
                ("chat".to_string(), 1.1),
                ("anthropic".to_string(), 1.2),
                ("empty".to_string(), 0.0),
            ]),
            rate_windows: vec![ProviderRateWindow {
                start: "09:00".into(),
                end: "18:00".into(),
                rate: 0.5,
            }],
            ..Default::default()
        };
        let p = Some(&pricing);
        let close = |actual: f64, expected: f64, label: &str| {
            assert!((actual - expected).abs() < 1e-9, "{label}: 期望 {expected}，实际 {actual}");
        };

        // 无 key / 无 endpoint → priceRate。
        close(base_price_rate(p, None, None), 1.5, "priceRate 兜底");
        close(base_price_rate(p, None, Some("gemini")), 1.5, "无 endpoint 配置回落 priceRate");

        // keyPriceRates 最高优先（大小写不敏感）；0 视为未设置。
        close(base_price_rate(p, Some("k3"), Some("chat")), 0.8, "keyPriceRates 压过 endpoint");
        close(base_price_rate(p, Some(" K3 "), Some("chat")), 0.8, "key 归一化");
        close(base_price_rate(p, Some("zero"), Some("chat")), 1.1, "keyPriceRates=0 不生效，落到 endpoint");

        // endpointPriceRates 次之（压过 topUp×factor；无 key 时也可生效）。
        close(base_price_rate(p, Some("k1"), Some("chat")), 1.1, "endpoint 压过 topUp×factor");
        close(base_price_rate(p, Some("k1"), Some("ANTHROPIC")), 1.2, "endpoint 大小写不敏感");
        close(base_price_rate(p, None, Some("chat")), 1.1, "无 key 时 endpoint 仍生效");
        close(base_price_rate(p, Some("k1"), Some("empty")), 1.0, "endpoint=0 不生效，落到 topUp×factor");

        // topUpRate × keyRateFactors[key]（topUpRate > 0 时）；factor 缺省 1。
        close(base_price_rate(p, Some("k1"), Some("gemini")), 1.0, "2.0 × 0.5");
        close(base_price_rate(p, Some("k2"), Some("gemini")), 2.5, "2.0 × 1.25");
        close(base_price_rate(p, Some("k-unknown"), Some("gemini")), 2.0, "factor 缺省 1");
        close(base_price_rate(p, Some("k2"), None), 2.5, "无 endpoint 时 topUp×factor");

        // topUpRate 未设 / 为 0 → 回落 priceRate。
        let no_topup = ProviderPricing { top_up_rate: None, ..pricing.clone() };
        close(base_price_rate(Some(&no_topup), Some("k2"), Some("gemini")), 1.5, "topUpRate=None 回落 priceRate");
        let zero_topup = ProviderPricing { top_up_rate: Some(0.0), ..pricing.clone() };
        close(base_price_rate(Some(&zero_topup), Some("k2"), Some("gemini")), 1.5, "topUpRate=0 回落 priceRate");

        // 无 key_ref 时 topUp 分支不生效（magpie readKeyPriceRate 要求 keyID 非空）。
        let no_endpoint = ProviderPricing { endpoint_price_rates: BTreeMap::new(), ..pricing.clone() };
        close(base_price_rate(Some(&no_endpoint), None, Some("gemini")), 1.5, "无 key 不套 topUp");

        // rateWindows 继续相乘。
        close(price_multiplier_with(p, Some("k2"), Some("gemini"), morning), 1.25, "2.5 × 0.5 窗口");
        close(price_multiplier_with(p, Some("k3"), Some("chat"), morning), 0.4, "0.8 × 0.5 窗口");
        // 无 pricing → 1.0。
        close(price_multiplier_with(None, Some("k2"), Some("gemini"), morning), 1.0, "无 pricing");
    }

    #[test]
    fn transport_flags_default_false() {
        assert_eq!(transport_flags(None), (false, false));
        let t = ProviderTransport {
            insecure_tls: Some(true),
            http1: Some(true),
            ..Default::default()
        };
        assert_eq!(transport_flags(Some(&t)), (true, true));
    }

    #[test]
    fn rate_window_parse_helpers() {
        assert_eq!(parse_hhmm("09:30"), Some(570));
        assert_eq!(parse_hhmm("9:05:30"), Some(545));
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("nope"), None);
    }

    #[test]
    fn count_request_images_covers_chat_responses_anthropic_and_gemini_shapes() {
        use serde_json::json;
        // OpenAI Chat：两张 image_url + 一段 text。
        let chat = json!({
            "messages": [{
                "role": "user",
                "content": [
                    {"type": "text", "text": "看图"},
                    {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAA"}},
                    {"type": "image_url", "image_url": {"url": "https://example.invalid/b.png"}}
                ]
            }]
        });
        assert_eq!(count_request_images(&chat), 2);
        // OpenAI Responses：input_image 嵌套在 input[].content[]，另有一条顶层 input_text。
        let responses = json!({
            "input": [{
                "role": "user",
                "content": [
                    {"type": "input_text", "text": "描述"},
                    {"type": "input_image", "image_url": "data:image/jpeg;base64,BBB"}
                ]
            }]
        });
        assert_eq!(count_request_images(&responses), 1);
        // Anthropic：image 块，含 tool_result 内嵌套的一张。
        let anthropic = json!({
            "messages": [{
                "role": "user",
                "content": [
                    {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "CCC"}},
                    {"type": "tool_result", "tool_use_id": "t1", "content": [
                        {"type": "image", "source": {"type": "url", "url": "https://example.invalid/c.png"}}
                    ]}
                ]
            }]
        });
        assert_eq!(count_request_images(&anthropic), 2);
        // Gemini：inlineData（image/png 计 1，application/pdf 不计）+ fileData（image/webp 计 1）。
        let gemini = json!({
            "contents": [{
                "parts": [
                    {"inlineData": {"mimeType": "image/png", "data": "DDD"}},
                    {"inline_data": {"mime_type": "application/pdf", "data": "EEE"}},
                    {"fileData": {"mimeType": "image/webp", "fileUri": "gs://x/y.webp"}}
                ]
            }]
        });
        assert_eq!(count_request_images(&gemini), 2);
        // 纯文本 / 空体 / 非对象 → 0。
        assert_eq!(count_request_images(&json!({"messages": [{"role": "user", "content": "hi"}]})), 0);
        assert_eq!(count_request_images(&json!({})), 0);
        assert_eq!(count_request_images(&json!("not-an-object")), 0);
    }

    #[test]
    fn effort_override_only_rewrites_existing_effort_fields() {
        use serde_json::json;
        // OpenAI Chat：reasoning_effort 字符串被改写。
        let mut chat = json!({"model": "gpt-5", "reasoning_effort": "low"});
        assert!(apply_effort_override(&mut chat, " high "));
        assert_eq!(chat["reasoning_effort"], json!("high"));
        // OpenAI Responses：reasoning.effort 被改写。
        let mut resp = json!({"model": "gpt-5", "reasoning": {"effort": "minimal", "summary": "auto"}});
        assert!(apply_effort_override(&mut resp, "high"));
        assert_eq!(resp["reasoning"]["effort"], json!("high"));
        assert_eq!(resp["reasoning"]["summary"], json!("auto"));
        // Anthropic：output_config.effort 被改写。
        let mut ant = json!({"model": "claude", "output_config": {"effort": "low"}});
        assert!(apply_effort_override(&mut ant, "max"));
        assert_eq!(ant["output_config"]["effort"], json!("max"));
        // 没有任何思考档字段：不凭空新增。
        let mut plain = json!({"model": "gpt-5", "messages": []});
        assert!(!apply_effort_override(&mut plain, "high"));
        assert_eq!(plain, json!({"model": "gpt-5", "messages": []}));
        // reasoning 对象没有 effort / effort 非字符串：不改。
        let mut no_effort = json!({"reasoning": {"summary": "auto"}, "reasoning_effort": 3});
        assert!(!apply_effort_override(&mut no_effort, "high"));
        assert_eq!(no_effort["reasoning"], json!({"summary": "auto"}));
        // 空白 effort 不处理。
        let mut blank = json!({"reasoning_effort": "low"});
        assert!(!apply_effort_override(&mut blank, "   "));
        assert_eq!(blank["reasoning_effort"], json!("low"));
    }

    #[test]
    fn additional_tools_merge_into_tools_array_without_duplicates() {
        use serde_json::json;
        let tool = json!({"type": "function", "function": {"name": "extra"}});
        // tools 缺省：新建数组并追加。
        let mut body = json!({"model": "gpt-5"});
        assert!(apply_additional_tools(&mut body, std::slice::from_ref(&tool)));
        assert_eq!(body["tools"], json!([tool.clone()]));
        // 再次应用同值：不重复、不声称改写。
        assert!(!apply_additional_tools(&mut body, std::slice::from_ref(&tool)));
        assert_eq!(body["tools"].as_array().unwrap().len(), 1);
        // 已有数组：追加新工具，保留旧的。
        let existing = json!({"type": "function", "function": {"name": "old"}});
        let mut with_tools = json!({"tools": [existing.clone()]});
        assert!(apply_additional_tools(&mut with_tools, std::slice::from_ref(&tool)));
        assert_eq!(with_tools["tools"], json!([existing, tool]));
        // tools 不是数组：不改。
        let mut weird = json!({"tools": "not-an-array"});
        assert!(!apply_additional_tools(&mut weird, std::slice::from_ref(&tool)));
        assert_eq!(weird["tools"], json!("not-an-array"));
        // 空配置：不改。
        let mut untouched = json!({"model": "gpt-5"});
        assert!(!apply_additional_tools(&mut untouched, &[]));
        assert!(untouched.get("tools").is_none());
    }

    #[test]
    fn flex_tier_writes_service_tier_only_when_absent() {
        use serde_json::json;
        let mut body = json!({"model": "doubao-seed"});
        assert!(apply_flex_tier(&mut body, true));
        assert_eq!(body["service_tier"], json!("flex"));
        // 已有明确档位：不覆盖。
        let mut priority = json!({"model": "doubao-seed", "service_tier": "priority"});
        assert!(!apply_flex_tier(&mut priority, true));
        assert_eq!(priority["service_tier"], json!("priority"));
        // null 视同未设置。
        let mut nulled = json!({"model": "doubao-seed", "service_tier": null});
        assert!(apply_flex_tier(&mut nulled, true));
        assert_eq!(nulled["service_tier"], json!("flex"));
        // 未启用：不改。
        let mut off = json!({"model": "doubao-seed"});
        assert!(!apply_flex_tier(&mut off, false));
        assert!(off.get("service_tier").is_none());
    }
}