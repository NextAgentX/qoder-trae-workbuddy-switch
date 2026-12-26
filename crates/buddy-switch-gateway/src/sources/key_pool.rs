//! P5 供应商多 Key 池：选号（权重 / 轮询）+ 失败冷却。
//!
//! 对外行为：主 `apiKey` 始终作为兜底；池内启用 key 按权重展开后以秒级时间片轮转，
//! 冷却中的 key 跳过（全部冷却时按最早解冻者兜底，避免整池不可用）。

use buddy_switch_core::modules::providers::ProviderKey;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// 默认失败冷却（401/429/5xx）：60 秒。
pub const DEFAULT_KEY_COOLDOWN_MS: i64 = 60_000;

type CooldownMap = HashMap<String, i64>;
type RestCountMap = HashMap<String, u32>;

static KEY_COOLDOWNS: OnceLock<Mutex<CooldownMap>> = OnceLock::new();
static REST_COUNTS: OnceLock<Mutex<RestCountMap>> = OnceLock::new();

fn cooldown_map() -> &'static Mutex<CooldownMap> {
    KEY_COOLDOWNS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn rest_count_map() -> &'static Mutex<RestCountMap> {
    REST_COUNTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Key 冷却策略（P4 `limits.quotaRestSec / quotaResetAt / restCap / limitRestOff` 的运行态视图）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RestPolicy {
    /// 常规冷却时长（毫秒）。
    pub rest_ms: i64,
    /// `limitRestOff=true`：失败 Key 不进冷却。
    pub rest_off: bool,
    /// 配额耗尽时的冷却截止时间戳（毫秒）。
    pub quota_reset_at: Option<i64>,
    /// 同一 Key 连续冷却次数上限（`Some(0)` = 不允许再冷却）。
    pub rest_cap: Option<u32>,
}

fn fnv1a(text: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// 冷却表键：`providerId|keyHash`（不把明文 key 放进全局表键）。
fn cooldown_key(provider_id: &str, api_key: &str) -> String {
    format!("{provider_id}|{:x}", fnv1a(api_key))
}

/// 标记某个 key 失败并进入冷却。
pub fn note_failure(provider_id: &str, api_key: &str, now_ms: i64, cooldown_ms: i64) {
    if api_key.is_empty() {
        return;
    }
    if let Ok(mut guard) = cooldown_map().lock() {
        guard.insert(
            cooldown_key(provider_id, api_key),
            now_ms.saturating_add(cooldown_ms.max(1)),
        );
    }
}

/// 按策略标记失败：返回冷却截止时间（`Some(until)`）；不冷却 / 达冷却上限返回 `None`。
///
/// - `policy.rest_off` ⇒ 不冷却；
/// - 同一 Key 连续冷却次数达到 `policy.rest_cap`（`Some(n)`，`n > 0`；`Some(0)` 视为立刻达上限）
///   ⇒ 不再冷却（并清掉既有冷却记录），返回 `None`；
/// - 否则冷却到 [`crate::provider_policy::failure_rest_until_ms`] 计算出的时刻；
/// - 成功由 [`note_success`] 清零连续冷却计数。
pub fn note_failure_with_policy(
    provider_id: &str,
    api_key: &str,
    now_ms: i64,
    quota_exhausted: bool,
    policy: &RestPolicy,
) -> Option<i64> {
    if api_key.is_empty() || policy.rest_off {
        return None;
    }
    let key = cooldown_key(provider_id, api_key);
    let next = {
        let Ok(mut guard) = rest_count_map().lock() else { return None };
        let next = guard.get(&key).copied().unwrap_or(0) + 1;
        guard.insert(key.clone(), next);
        next
    };
    if crate::provider_policy::rest_cap_reached(next, policy.rest_cap) {
        if let Ok(mut guard) = cooldown_map().lock() {
            guard.remove(&key);
        }
        return None;
    }
    let until = crate::provider_policy::failure_rest_until_ms(
        now_ms,
        policy.rest_ms,
        quota_exhausted,
        policy.quota_reset_at,
    );
    if let Ok(mut guard) = cooldown_map().lock() {
        guard.insert(key.clone(), until);
    }
    Some(until)
}

/// 标记成功：立即解除冷却，并清零连续冷却次数。
pub fn note_success(provider_id: &str, api_key: &str) {
    if api_key.is_empty() {
        return;
    }
    let key = cooldown_key(provider_id, api_key);
    if let Ok(mut guard) = cooldown_map().lock() {
        guard.remove(&key);
    }
    if let Ok(mut guard) = rest_count_map().lock() {
        guard.remove(&key);
    }
}

/// 清空某供应商（或全部）的 key 冷却与冷却计数，供配置变更 / 测试使用。
pub fn clear(provider_id: Option<&str>) {
    if let Ok(mut guard) = cooldown_map().lock() {
        match provider_id {
            Some(id) => {
                let prefix = format!("{id}|");
                guard.retain(|key, _| !key.starts_with(&prefix));
            }
            None => guard.clear(),
        }
    }
    if let Ok(mut guard) = rest_count_map().lock() {
        match provider_id {
            Some(id) => {
                let prefix = format!("{id}|");
                guard.retain(|key, _| !key.starts_with(&prefix));
            }
            None => guard.clear(),
        }
    }
}

/// 返回当前 key 的冷却截止时间（毫秒时间戳）；未冷却为 `None`。
pub fn cooldown_until(provider_id: &str, api_key: &str, now_ms: i64) -> Option<i64> {
    let guard = cooldown_map().lock().ok()?;
    let until = *guard.get(&cooldown_key(provider_id, api_key))?;
    (until > now_ms).then_some(until)
}

/// 路由运行态命名空间（与上游账号池的 `up|...` 区分）。
pub fn routing_namespace(provider_id: &str) -> String {
    format!("key|{provider_id}")
}

/// 为一次请求排序候选 key（默认策略：权重轮转 + 冷却过滤 + 主 key 兜底）。
///
/// 1. 启用的池内 key 按 `weight`（0 视为跳过，上限 100）展开成权重带；
/// 2. 以 `now_ms / 1000` 为轮转片，权重高的 key 在带内出现更多次，天然按权重命中；
/// 3. 过滤当前冷却中的 key；全部冷却时按最早解冻时间排序兜底；
/// 4. 主 `api_key` 若不在池中，追加在末尾兜底，保证旧配置行为不变。
pub fn candidates(provider_id: &str, keys: &[ProviderKey], primary_key: &str, now_ms: i64) -> Vec<String> {
    candidates_with_strategy(provider_id, keys, primary_key, None, now_ms)
}

/// 简单通配匹配：`*` 匹配任意长度（含空），其余字符逐字比较（大小写敏感）。
/// 例：`gpt-*` 命中 `gpt-5`；`*sonnet*` 命中 `claude-sonnet-4`；无 `*` 即精确相等。
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut rest = text;
    // 首段必须在前缀（pattern 不以 * 开头时）。
    if !pattern.starts_with('*') {
        let first = parts[0];
        if !rest.starts_with(first) {
            return false;
        }
        rest = &rest[first.len()..];
    }
    // 末段必须在结尾（pattern 不以 * 结尾时）。
    let mut end = parts.len();
    let last = parts[parts.len() - 1];
    if !pattern.ends_with('*') {
        if !rest.ends_with(last) || rest.len() < last.len() {
            return false;
        }
        rest = &rest[..rest.len() - last.len()];
        end -= 1;
    }
    // 中间段按顺序逐个 find。
    let middle_start = usize::from(!pattern.starts_with('*'));
    for part in &parts[middle_start..end] {
        if part.is_empty() {
            continue;
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

/// `keys[].models`：空（或全空串）= 不限；否则请求侧模型名或解析后的上游模型名任一命中即合格。
fn models_allow(key: &ProviderKey, model_label: &str, upstream_model: &str) -> bool {
    let patterns: Vec<&str> = key
        .models
        .iter()
        .map(|pattern| pattern.trim())
        .filter(|pattern| !pattern.is_empty())
        .collect();
    if patterns.is_empty() {
        return true;
    }
    patterns.iter().any(|pattern| {
        wildcard_match(pattern, model_label)
            || (!upstream_model.is_empty() && wildcard_match(pattern, upstream_model))
    })
}

/// 把 `keys[].protocol` 的写法归一成协议槽位：`chat` / `responses` / `anthropic` / `gemini`。
/// 未知值返回 `None`（该 Key fail-closed，不参与该请求）。
fn normalize_protocol_slot(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "chat" | "openai-chat" | "openai_chat" | "openai" => Some("chat"),
        "responses" | "openai-responses" | "openai_responses" => Some("responses"),
        "anthropic" | "anthropic-messages" | "anthropic_messages" | "messages" | "claude" => {
            Some("anthropic")
        }
        "gemini" | "google-gemini" | "google_gemini" | "google" => Some("gemini"),
        _ => None,
    }
}

/// `keys[].protocol`：None / 空串 = 不限；否则必须与当前请求协议槽位一致（允许常见别名）。
fn protocol_allows(key: &ProviderKey, request_protocol: &str) -> bool {
    let raw = match key.protocol.as_deref().map(str::trim) {
        Some(value) if !value.is_empty() => value,
        _ => return true,
    };
    match normalize_protocol_slot(raw) {
        Some(slot) => slot == request_protocol,
        None => false,
    }
}

/// 请求级候选 Key：在 `candidates_with_strategy` 基础上叠加 `keys[].models` 与 `keys[].protocol`。
///
/// - `model_label` / `upstream_model`：请求侧模型名与映射后的上游模型 id（任一命中 `keys[].models` 即可）；
/// - `request_protocol`：当前请求协议槽位（`chat` / `responses` / `anthropic` / `gemini`）。
///
/// 与旧行为的边界：
/// - 供应商**没有**可用池内 Key（`keys` 为空 / 全禁用 / 权重 0）⇒ 与旧逻辑一致，回落主 `primary_key`；
/// - 有池内 Key 但全被模型 / 协议过滤 ⇒ 返回**空 Vec**（由调用方报错，绝不用不合格 Key 或主 key 绕过限制）；
/// - 主 `primary_key` 若本身对应池内某个被过滤掉的 Key，也不再作为兜底追加。
pub fn candidates_for_request(
    provider_id: &str,
    keys: &[ProviderKey],
    primary_key: &str,
    routing: Option<&str>,
    now_ms: i64,
    model_label: &str,
    upstream_model: &str,
    request_protocol: &str,
) -> Vec<String> {
    let filter = PoolRequestFilter { model_label, upstream_model, request_protocol };
    candidates_filtered(provider_id, keys, primary_key, routing, now_ms, Some(filter))
}

/// 请求级候选 Key（带 `maxAccounts` 截断）：在 [`candidates_for_request`] 结果上保留
/// 前 `max_accounts` 个不重复 Key；`None` / `Some(0)` = 不限。
pub fn candidates_for_request_limited(
    provider_id: &str,
    keys: &[ProviderKey],
    primary_key: &str,
    routing: Option<&str>,
    now_ms: i64,
    model_label: &str,
    upstream_model: &str,
    request_protocol: &str,
    max_accounts: Option<u32>,
) -> Vec<String> {
    let mut candidates = candidates_for_request(
        provider_id,
        keys,
        primary_key,
        routing,
        now_ms,
        model_label,
        upstream_model,
        request_protocol,
    );
    let limit = match max_accounts {
        Some(n) if n > 0 => n as usize,
        _ => usize::MAX,
    };
    candidates.truncate(limit);
    candidates
}

struct PoolRequestFilter<'a> {
    model_label: &'a str,
    upstream_model: &'a str,
    request_protocol: &'a str,
}

/// 是否存在至少一把启用的池内 Key（`enabled && 非空 && weight > 0`）。
/// 用于区分「没配 Key 池 ⇒ 旧 502 无可用 Key」与「池被模型 / 协议过滤光 ⇒ 400 无合格 Key」。
pub fn has_enabled_pool_key(keys: &[ProviderKey]) -> bool {
    keys.iter().any(|key| key.enabled && !key.api_key.trim().is_empty() && key.weight > 0)
}

/// 限流作用域（不含明文 key）：`{providerId}|{fnv1a(api_key)}`，用于 per-key 并发 / RPM 闸。
pub fn key_scope(provider_id: &str, api_key: &str) -> String {
    format!("{provider_id}|{:x}", fnv1a(api_key.trim()))
}

/// 某把 Key 的 `caps.maxConcurrency / caps.maxRpm`（`None` 或缺省按 0 = 不限）。
pub fn key_caps(keys: &[ProviderKey], api_key: &str) -> (u32, u32) {
    let raw = api_key.trim();
    keys.iter()
        .find(|key| key.enabled && key.api_key.trim() == raw)
        .and_then(|key| key.caps.as_ref())
        .map(|caps| (caps.max_concurrency.unwrap_or(0), caps.max_rpm.unwrap_or(0)))
        .unwrap_or((0, 0))
}

/// 查找池内某把 Key 的 `proxy` 覆盖（trim 后非空才有值）；无池 / 无此 Key / 未配代理 ⇒ `None`。
pub fn key_proxy(keys: &[ProviderKey], api_key: &str) -> Option<String> {
    let raw = api_key.trim();
    if raw.is_empty() {
        return None;
    }
    keys.iter()
        .find(|key| key.enabled && key.api_key.trim() == raw)
        .and_then(|key| key.proxy.as_deref())
        .map(str::trim)
        .filter(|proxy| !proxy.is_empty())
        .map(str::to_string)
}

/// 按 api_key 查找池内启用的匹配 Key。
fn matched_key<'a>(keys: &'a [ProviderKey], api_key: &str) -> Option<&'a ProviderKey> {
    let raw = api_key.trim();
    if raw.is_empty() {
        return None;
    }
    keys.iter().find(|key| key.enabled && key.api_key.trim() == raw)
}

/// Key 归因标识（不落明文 key），与 `providers_quota.rs::budget_status_with` 的 Key 账本口径一致：
/// 命中池内启用 Key ⇒ 其 `id`（trim 后非空）→ 否则 `name` → 否则按池内下标 `key-{index+1}`；
/// 未命中 / 空 key ⇒ `hash:<fnv1a(api_key)>`（FNV-1a 十六进制）。
pub fn key_attribution_id(provider_id: &str, keys: &[ProviderKey], api_key: &str) -> String {
    let raw = api_key.trim();
    if !raw.is_empty() {
        if let Some((index, key)) = keys
            .iter()
            .enumerate()
            .find(|(_, key)| key.enabled && key.api_key.trim() == raw)
        {
            if let Some(id) = key.id.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
                return id.to_string();
            }
            if let Some(name) = key.name.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
                return name.to_string();
            }
            return format!("key-{}", index + 1);
        }
    }
    let _ = provider_id;
    format!("hash:{:x}", fnv1a(api_key))
}

/// Key 套餐名（`keys[].plan`）；空串 / 未配 ⇒ `None`。
pub fn key_plan(keys: &[ProviderKey], api_key: &str) -> Option<String> {
    matched_key(keys, api_key)
        .and_then(|key| key.plan.as_deref())
        .map(str::trim)
        .filter(|plan| !plan.is_empty())
        .map(str::to_string)
}

/// Key 级金额封顶（`caps.dailyAmount / caps.monthlyAmount / spendCap`）；未配为 `None`。
pub fn key_spend_caps(keys: &[ProviderKey], api_key: &str) -> crate::key_budget::KeySpendCaps {
    let matched = matched_key(keys, api_key);
    let caps = matched.and_then(|key| key.caps.as_ref());
    crate::key_budget::KeySpendCaps {
        daily_amount: caps.and_then(|c| c.daily_amount),
        monthly_amount: caps.and_then(|c| c.monthly_amount),
        spend_cap: matched.and_then(|key| key.spend_cap),
    }
}

/// 可配置策略的候选排序（`routing` 为空 / `smart` / 未知值 = 沿用默认加权轮转）。
///
/// 支持 `order` / `rotate` / `usage` / `pace` / `weight` / `fast` / `drain` / `pace-drain` /
/// `cheap`；Key 无额度窗口，`pace` 以权重代替剩余额度节奏，`cheap` 退化为顺序
/// （同一供应商的 Key 共用同一价格，magpie 的 `cheap` 仅用于跨供应商 group）。
pub fn candidates_with_strategy(
    provider_id: &str,
    keys: &[ProviderKey],
    primary_key: &str,
    routing: Option<&str>,
    now_ms: i64,
) -> Vec<String> {
    candidates_filtered(provider_id, keys, primary_key, routing, now_ms, None)
}

fn candidates_filtered(
    provider_id: &str,
    keys: &[ProviderKey],
    primary_key: &str,
    routing: Option<&str>,
    now_ms: i64,
    filter: Option<PoolRequestFilter<'_>>,
) -> Vec<String> {
    let mut entries: Vec<&ProviderKey> = Vec::new();
    for key in keys {
        let raw = key.api_key.trim();
        if !key.enabled || raw.is_empty() || key.weight == 0 {
            continue;
        }
        if !entries.iter().any(|existing| existing.api_key.trim() == raw) {
            entries.push(key);
        }
    }
    if entries.is_empty() {
        return if primary_key.is_empty() {
            Vec::new()
        } else {
            vec![primary_key.to_string()]
        };
    }
    let primary = primary_key.trim();
    // 记录主 key 是否对应池内某个被过滤掉的 Key：若是，则不再把它当兜底追加（避免绕过限制）。
    let mut primary_blocked = false;
    if let Some(filter) = filter.as_ref() {
        let before = entries.len();
        entries.retain(|key| {
            models_allow(key, filter.model_label, filter.upstream_model)
                && protocol_allows(key, filter.request_protocol)
        });
        if entries.is_empty() {
            return Vec::new();
        }
        if before != entries.len() && !primary.is_empty() {
            primary_blocked = keys.iter().any(|key| {
                key.enabled
                    && key.api_key.trim() == primary
                    && !(models_allow(key, filter.model_label, filter.upstream_model)
                        && protocol_allows(key, filter.request_protocol))
            });
        }
    }
    let ordered: Vec<String> = match crate::sources::routing::RoutingStrategy::parse(routing) {
        None => {
            let mut weighted: Vec<String> = Vec::new();
            for key in &entries {
                for _ in 0..key.weight.min(100) {
                    weighted.push(key.api_key.trim().to_string());
                }
            }
            let len = weighted.len();
            let offset = ((now_ms / 1000).rem_euclid(len as i64)) as usize;
            let mut ordered: Vec<String> = Vec::with_capacity(len);
            for step in 0..len {
                let key = &weighted[(offset + step) % len];
                if !ordered.contains(key) {
                    ordered.push(key.clone());
                }
            }
            ordered
        }
        Some(strategy) => {
            let namespace = routing_namespace(provider_id);
            let items: Vec<crate::sources::routing::RankItem> = entries
                .iter()
                .enumerate()
                .map(|(index, key)| {
                    let raw = key.api_key.trim();
                    crate::sources::routing::RankItem {
                        id: raw.to_string(),
                        weight: key.weight.clamp(1, 100),
                        // Key 没有额度窗口：pace 用权重近似，保证 `pace` 策略可区分候选。
                        pace: key.weight as f64,
                        used: crate::sources::routing::usage(&namespace, raw),
                        latency_ms: crate::sources::routing::latency_ms(&namespace, raw),
                        index,
                    }
                })
                .collect();
            crate::sources::routing::order_items(strategy, &namespace, items, now_ms)
        }
    };
    let mut ready: Vec<String> = Vec::new();
    let mut cooling: Vec<(i64, String)> = Vec::new();
    for key in ordered {
        match cooldown_until(provider_id, &key, now_ms) {
            None => ready.push(key),
            Some(until) => cooling.push((until, key)),
        }
    }
    if ready.is_empty() {
        cooling.sort_by_key(|(until, _)| *until);
        ready.extend(cooling.into_iter().map(|(_, key)| key));
    }
    if !primary.is_empty() && !primary_blocked && !ready.iter().any(|key| key == primary) {
        ready.push(primary.to_string());
    }
    ready
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(value: &str, weight: u32) -> ProviderKey {
        ProviderKey { api_key: value.to_string(), weight, enabled: true, ..ProviderKey::default() }
    }

    #[test]
    fn weighted_rotation_favours_heavier_key() {
        let keys = vec![key("heavy", 3), key("light", 1)];
        // 4 个时间片里 heavy 应命中 3 次（首次候选），light 1 次。
        let mut heavy_first = 0;
        for second in 0..4 {
            let picked = candidates("prov-a", &keys, "", second * 1000);
            if picked.first().map(String::as_str) == Some("heavy") {
                heavy_first += 1;
            }
        }
        assert_eq!(heavy_first, 3);
    }

    #[test]
    fn cooling_key_is_skipped_and_success_clears_it() {
        clear(Some("prov-cool"));
        let keys = vec![key("k1", 1), key("k2", 1)];
        let now = 1_000_000;
        // 让 k1 当前时间片首选后冷却它。
        note_failure("prov-cool", "k1", now, 60_000);
        let picked = candidates("prov-cool", &keys, "primary", now);
        assert_eq!(picked.first().map(String::as_str), Some("k2"));
        assert!(picked.iter().all(|k| k != "k1"), "冷却中的 key 不应出现在候选里");
        assert_eq!(picked.last().map(String::as_str), Some("primary"));
        note_success("prov-cool", "k1");
        let after = candidates("prov-cool", &keys, "primary", now);
        assert!(after.iter().any(|k| k == "k1"));
        clear(Some("prov-cool"));
    }

    #[test]
    fn all_cooling_falls_back_to_earliest_and_empty_pool_uses_primary() {
        clear(Some("prov-all"));
        let keys = vec![key("a", 1), key("b", 1)];
        note_failure("prov-all", "a", 5_000, 30_000);
        note_failure("prov-all", "b", 5_000, 10_000);
        let picked = candidates("prov-all", &keys, "", 6_000);
        assert_eq!(picked.first().map(String::as_str), Some("b"));
        assert_eq!(candidates("prov-none", &[], "only", 0), vec!["only".to_string()]);
        clear(Some("prov-all"));
    }

    #[test]
    fn configurable_strategies_order_rotate_usage_fast_and_drain() {
        crate::sources::routing::clear_runtime_state();
        let keys = vec![key("k1", 1), key("k2", 1)];
        // order：按配置顺序，首候选始终 k1。
        assert_eq!(
            candidates_with_strategy("prov-s", &keys, "", Some("order"), 0),
            vec!["k1".to_string(), "k2".to_string()]
        );
        // rotate：按秒轮转。
        assert_eq!(
            candidates_with_strategy("prov-s", &keys, "", Some("rotate"), 1_000),
            vec!["k2".to_string(), "k1".to_string()]
        );
        // usage：k1 多用一次后 k2 优先。
        crate::sources::routing::record_use(&routing_namespace("prov-s"), "k1");
        assert_eq!(
            candidates_with_strategy("prov-s", &keys, "", Some("usage"), 0),
            vec!["k2".to_string(), "k1".to_string()]
        );
        // fast：k2 有更快样本后 k2 优先。
        crate::sources::routing::record_latency(&routing_namespace("prov-s"), "k1", 500);
        crate::sources::routing::record_latency(&routing_namespace("prov-s"), "k2", 80);
        assert_eq!(
            candidates_with_strategy("prov-s", &keys, "", Some("fast"), 0),
            vec!["k2".to_string(), "k1".to_string()]
        );
        // drain：先选 k1 并粘住，列表顺序颠倒仍先 k1；forget 后按新顺序选。
        let chosen = candidates_with_strategy("prov-s", &keys, "", Some("drain"), 0);
        assert_eq!(chosen.first().map(String::as_str), Some("k1"));
        let reversed = vec![key("k2", 1), key("k1", 1)];
        assert_eq!(
            candidates_with_strategy("prov-s", &reversed, "", Some("drain"), 0).first().map(String::as_str),
            Some("k1")
        );
        crate::sources::routing::forget_drain(&routing_namespace("prov-s"), "k1");
        assert_eq!(
            candidates_with_strategy("prov-s", &reversed, "", Some("drain"), 0).first().map(String::as_str),
            Some("k2")
        );
        crate::sources::routing::clear_runtime_state();
    }

    #[test]
    fn disabled_and_zero_weight_keys_are_ignored() {
        let mut off = key("off", 5);
        off.enabled = false;
        let keys = vec![off, key("zero", 0), key("ok", 1)];
        let picked = candidates("prov-x", &keys, "primary", 0);
        assert_eq!(picked, vec!["ok".to_string(), "primary".to_string()]);
    }

    #[test]
    fn models_filter_limits_keys_and_blocks_primary_when_it_is_restricted() {
        let mut a = key("a", 1);
        a.models = vec!["gpt-4o*".into()];
        let mut b = key("b", 1);
        b.models = vec!["claude-*".into(), "  ".into()];
        let keys = vec![a.clone(), b.clone()];
        // 请求 gpt-4o-mini：仅 a 合格；主 key 等于被过滤的 b 时不得兜底。
        assert_eq!(
            candidates_for_request(
                "prov-m1",
                &keys,
                "b",
                Some("order"),
                0,
                "gpt-4o-mini",
                "gpt-4o-mini",
                "chat"
            ),
            vec!["a".to_string()]
        );
        // 别名场景：请求侧名不命中，但解析后的上游模型名命中 claude-*。
        assert_eq!(
            candidates_for_request(
                "prov-m2",
                &keys,
                "",
                Some("order"),
                0,
                "fast",
                "claude-sonnet",
                "chat"
            ),
            vec!["b".to_string()]
        );
        // 有池内 Key 但全部被模型限制排除 ⇒ 空（调用方报错，不回落主 key）。
        assert!(candidates_for_request(
            "prov-m3",
            &[a],
            "a",
            Some("order"),
            0,
            "claude-x",
            "claude-x",
            "chat"
        )
        .is_empty());
        // 没有可用池内 Key ⇒ 旧行为：主 key 兜底，不受过滤影响。
        assert_eq!(
            candidates_for_request("prov-m4", &[], "only", None, 0, "x", "x", "chat"),
            vec!["only".to_string()]
        );
        // 主 key 不属于池内被过滤的 Key ⇒ 仍作为兜底追加。
        assert_eq!(
            candidates_for_request(
                "prov-m5",
                &[key("a", 1)],
                "primary",
                Some("order"),
                0,
                "gpt-4o",
                "gpt-4o",
                "chat"
            ),
            vec!["a".to_string(), "primary".to_string()]
        );
    }

    #[test]
    fn protocol_filter_matches_slot_with_aliases_and_fails_closed_on_unknown() {
        let mut chat = key("chat", 1);
        chat.protocol = Some("chat".into());
        let mut resp = key("resp", 1);
        resp.protocol = Some("openai-responses".into());
        let mut claude = key("claude", 1);
        claude.protocol = Some("Anthropic".into());
        let mut gem = key("gem", 1);
        gem.protocol = Some("gemini".into());
        let free = key("free", 1);
        let mut weird = key("weird", 1);
        weird.protocol = Some("quic".into());
        let keys = vec![chat, resp, claude, gem, free, weird];
        for (provider, slot, expected) in [
            ("prov-p1", "chat", vec!["chat", "free"]),
            ("prov-p2", "responses", vec!["resp", "free"]),
            ("prov-p3", "anthropic", vec!["claude", "free"]),
            ("prov-p4", "gemini", vec!["gem", "free"]),
        ] {
            let got = candidates_for_request(provider, &keys, "", Some("order"), 0, "m", "m", slot);
            assert_eq!(got, expected, "slot={slot}");
        }
        // protocol 为空 / 空白串视为不限；未知值 fail-closed 已被排除在以上断言外。
        let mut blank = key("blank", 1);
        blank.protocol = Some("   ".into());
        assert_eq!(
            candidates_for_request("prov-p5", &[blank], "", Some("order"), 0, "m", "m", "chat"),
            vec!["blank".to_string()]
        );
    }

    #[test]
    fn key_proxy_reads_trimmed_override_only_for_enabled_matching_key() {
        let mut k = key("k1", 1);
        k.proxy = Some("  http://127.0.0.1:7890  ".into());
        let mut off = key("k2", 1);
        off.enabled = false;
        off.proxy = Some("http://127.0.0.1:7891".into());
        let mut blank = key("k3", 1);
        blank.proxy = Some("   ".into());
        let keys = vec![k, off, blank, key("k4", 1)];
        assert_eq!(key_proxy(&keys, "k1").as_deref(), Some("http://127.0.0.1:7890"));
        assert_eq!(key_proxy(&keys, " k1 ").as_deref(), Some("http://127.0.0.1:7890"));
        assert_eq!(key_proxy(&keys, "k2"), None);
        assert_eq!(key_proxy(&keys, "k3"), None);
        assert_eq!(key_proxy(&keys, "k4"), None);
        assert_eq!(key_proxy(&keys, "missing"), None);
    }

    #[test]
    fn key_caps_reads_per_key_concurrency_and_rpm_without_leaking_key() {
        use buddy_switch_core::modules::providers::ProviderKeyCaps;
        let mut k = key("secret-key-value", 1);
        k.caps = Some(ProviderKeyCaps {
            max_concurrency: Some(3),
            max_rpm: Some(60),
            daily_amount: Some(5.0),
            monthly_amount: None,
        });
        let mut k2 = key("other", 1);
        k2.caps = Some(ProviderKeyCaps::default());
        let keys = vec![k, k2];
        assert_eq!(key_caps(&keys, "secret-key-value"), (3, 60));
        assert_eq!(key_caps(&keys, "other"), (0, 0));
        assert_eq!(key_caps(&keys, "missing"), (0, 0));
        assert_eq!(key_caps(&[], "secret-key-value"), (0, 0));
        // 作用域不含明文 key（只含 FNV 哈希）。
        let scope = key_scope("prov-a", "secret-key-value");
        assert!(scope.starts_with("prov-a|"));
        assert!(!scope.contains("secret-key-value"));
        assert_eq!(scope, key_scope("prov-a", " secret-key-value "));
    }

    #[test]
    fn rest_policy_cooldown_off_cap_reset_and_success_clear() {
        let now = 1_000_000;
        // rest_off ⇒ 不冷却。
        let off = RestPolicy {
            rest_ms: 60_000,
            rest_off: true,
            quota_reset_at: None,
            rest_cap: None,
        };
        assert_eq!(note_failure_with_policy("prov-policy", "k1", now, false, &off), None);
        assert_eq!(cooldown_until("prov-policy", "k1", now), None);

        // 常规：返回 now + rest_ms。
        let policy = RestPolicy {
            rest_ms: 60_000,
            rest_off: false,
            quota_reset_at: None,
            rest_cap: None,
        };
        assert_eq!(
            note_failure_with_policy("prov-policy", "k2", now, false, &policy),
            Some(now + 60_000)
        );
        // 配额耗尽且重置时刻在未来 ⇒ 冷却到重置时刻。
        let quota = RestPolicy {
            rest_ms: 60_000,
            rest_off: false,
            quota_reset_at: Some(now + 10_000),
            rest_cap: None,
        };
        assert_eq!(
            note_failure_with_policy("prov-policy", "k3", now, true, &quota),
            Some(now + 10_000)
        );

        // rest_cap = 2：第 1 次冷却；第 2 次计数达上限 ⇒ 不再冷却。
        let capped = RestPolicy {
            rest_ms: 60_000,
            rest_off: false,
            quota_reset_at: None,
            rest_cap: Some(2),
        };
        assert!(note_failure_with_policy("prov-policy", "kc", now, false, &capped).is_some());
        assert_eq!(
            note_failure_with_policy("prov-policy", "kc", now + 1, false, &capped),
            None
        );
        assert_eq!(cooldown_until("prov-policy", "kc", now + 1), None);

        // 成功清零计数：之后再失败又能冷却。
        note_success("prov-policy", "kc");
        assert!(note_failure_with_policy("prov-policy", "kc", now + 3, false, &capped).is_some());

        // rest_cap = 0：第一次失败即达上限。
        let zero_cap = RestPolicy {
            rest_ms: 60_000,
            rest_off: false,
            quota_reset_at: None,
            rest_cap: Some(0),
        };
        assert_eq!(note_failure_with_policy("prov-policy", "kz", now, false, &zero_cap), None);

        clear(Some("prov-policy"));
    }

    #[test]
    fn attribution_id_plan_and_spend_caps_read_key_metadata() {
        use buddy_switch_core::modules::providers::ProviderKeyCaps;
        use crate::key_budget::KeySpendCaps;
        let mut k1 = key("secret-key-value", 1);
        k1.id = Some("key-id-1".into());
        k1.plan = Some("pro".into());
        k1.caps = Some(ProviderKeyCaps {
            max_concurrency: None,
            max_rpm: None,
            daily_amount: Some(3.0),
            monthly_amount: Some(20.0),
        });
        k1.spend_cap = Some(100.0);
        let mut k2 = key("plain-key", 1);
        k2.plan = Some("  ".into());
        let keys = vec![k1, k2];

        assert_eq!(key_attribution_id("prov-meta", &keys, "secret-key-value"), "key-id-1");
        // 无 id ⇒ 池内下标口径 `key-{index+1}`（与 providers_quota.rs 一致，不含明文）。
        assert_eq!(key_attribution_id("prov-meta", &keys, "plain-key"), "key-2");
        // 无 id 有 name ⇒ 用 name（providers_quota.rs 第二优先级）。
        let mut named = key("named-key", 1);
        named.name = Some("主账号".into());
        assert_eq!(key_attribution_id("prov-meta", &[named], "named-key"), "主账号");
        // 未命中的 key 也走 hash。
        let attr_missing = key_attribution_id("prov-meta", &keys, "nope");
        assert!(attr_missing.starts_with("hash:"));

        assert_eq!(key_plan(&keys, "secret-key-value"), Some("pro".to_string()));
        assert_eq!(key_plan(&keys, "plain-key"), None);
        assert_eq!(key_plan(&keys, "nope"), None);

        let caps = key_spend_caps(&keys, "secret-key-value");
        assert_eq!(caps.daily_amount, Some(3.0));
        assert_eq!(caps.monthly_amount, Some(20.0));
        assert_eq!(caps.spend_cap, Some(100.0));
        assert_eq!(key_spend_caps(&keys, "plain-key"), KeySpendCaps::default());
        assert_eq!(key_spend_caps(&keys, "nope"), KeySpendCaps::default());
    }

    #[test]
    fn candidates_for_request_limited_truncates_to_max_accounts() {
        let keys = vec![key("k1", 1), key("k2", 1), key("k3", 1), key("k4", 1)];
        let all = candidates_for_request_limited(
            "prov-lim", &keys, "", Some("order"), 0, "m", "m", "chat", None,
        );
        assert_eq!(all.len(), 4);
        let truncated = candidates_for_request_limited(
            "prov-lim", &keys, "", Some("order"), 0, "m", "m", "chat", Some(2),
        );
        assert_eq!(truncated.len(), 2);
        assert_eq!(truncated, vec!["k1".to_string(), "k2".to_string()]);
        // Some(0) = 不限。
        let zero = candidates_for_request_limited(
            "prov-lim", &keys, "", Some("order"), 0, "m", "m", "chat", Some(0),
        );
        assert_eq!(zero.len(), 4);
        clear(Some("prov-lim"));
    }
}
