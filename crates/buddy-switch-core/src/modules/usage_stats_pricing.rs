//! 使用量统计 —— 内置模型定价表与用户覆盖价合并。
//!
//! 价格单位均为 **USD / 百万 tokens**，四项分别是输入 / 输出 / 缓存读 / 缓存写。
//! 内置表为精选主流型号的公开标准价（参考 cc-switch `database/schema.rs` 的
//! `seed_model_pricing`，并按本功能首版范围收敛）；用户可在定价抽屉里编辑，
//! 保存到 `store_dir()/usage_stats/pricing.json`，读取时按 `modelId` 覆盖内置行。
//!
//! 匹配策略（[`find_price`]）：
//! 1. 小写精确匹配；
//! 2. 去掉 `provider/` 前缀（如 `openrouter/anthropic/claude-...`）后精确匹配；
//! 3. 去掉结尾 `-YYYYMMDD` 日期后缀后精确匹配（日志里常见带日期的模型 id）；
//! 4. 已知 id 的最长前缀匹配（兼容 `claude-sonnet-4-6-20260217` 之类变体）。
//!   都不命中时返回 `None`，该条记录成本按 0 计（token 仍统计）。
#![allow(clippy::doc_lazy_continuation)]

use serde_json::Value;

use super::usage_stats_model::{money6, parse_price, PricingEntry};
use super::usage_stats_peak::{self, PeakTier};

/// 内置默认价表（精选；金额字符串，与前端 `ModelPricing` 对齐）。
pub(crate) fn builtin_pricing() -> Vec<PricingEntry> {
    vec![
        // ---- Anthropic Claude ----
        entry("claude-fable-5", "Claude Fable 5", "10", "50", "1.00", "12.50"),
        entry("claude-fable-5-1", "Claude Fable 5.1", "10", "50", "0.25", "12.5"),
        entry("claude-fable-5-2", "Claude Fable 5.2", "8", "40", "0.2", "10"),
        entry("claude-mythos-5", "Claude Mythos 5", "10", "50", "1.00", "12.50"),
        entry("claude-mythos-5-1", "Claude Mythos 5.1", "10", "50", "0.25", "12.50"),
        entry("claude-mythos-5-2", "Claude Mythos 5.2", "8", "40", "0.20", "10"),
        entry("claude-opus-5", "Claude Opus 5", "5", "25", "0.5", "6.25"),
        entry("claude-opus-5-5", "Claude Opus 5.5", "4", "20", "0.2", "5"),
        entry("claude-opus-5-6", "Claude Opus 5.6", "4", "20", "0.2", "5"),
        entry("claude-sonnet-5", "Claude Sonnet 5", "2", "10", "0.20", "2.50"),
        entry("claude-sonnet-5-5", "Claude Sonnet 5.5", "2", "10", "0.1", "2.5"),
        entry("claude-sonnet-5-6", "Claude Sonnet 5.6", "2", "10", "0.1", "2.5"),
        entry("claude-haiku-5-5", "Claude Haiku 5.5", "0.1", "0.5", "0.01", "0.125"),
        entry("claude-opus-4-8", "Claude Opus 4.8", "5", "25", "0.50", "6.25"),
        entry("claude-opus-4-7", "Claude Opus 4.7", "5", "25", "0.50", "6.25"),
        entry("claude-opus-4-6", "Claude Opus 4.6", "5", "25", "0.50", "6.25"),
        entry("claude-sonnet-4-6", "Claude Sonnet 4.6", "3", "15", "0.30", "3.75"),
        entry("claude-sonnet-4-5", "Claude Sonnet 4.5", "3", "15", "0.30", "3.75"),
        entry("claude-haiku-4-5", "Claude Haiku 4.5", "1", "5", "0.10", "1.25"),
        entry("claude-3-5-sonnet-20241022", "Claude 3.5 Sonnet", "3", "15", "0.30", "3.75"),
        entry("claude-3-5-haiku-20241022", "Claude 3.5 Haiku", "0.80", "4", "0.08", "1.00"),
        entry("claude-3-opus-20240229", "Claude 3 Opus", "15", "75", "1.50", "18.75"),
        // ---- OpenAI GPT ----
        entry("gpt-4o", "GPT-4o", "2.50", "10", "1.25", "0"),
        entry("gpt-4o-mini", "GPT-4o mini", "0.15", "0.60", "0.075", "0"),
        entry("gpt-4.1", "GPT-4.1", "2", "8", "0.50", "0"),
        entry("gpt-4.1-mini", "GPT-4.1 mini", "0.40", "1.60", "0.10", "0"),
        entry("gpt-5", "GPT-5", "1.25", "10", "0.125", "0"),
        entry("o3", "OpenAI o3", "2", "8", "0.50", "0"),
        entry("o4-mini", "OpenAI o4-mini", "1.10", "4.40", "0.275", "0"),
        // ---- GPT-6 系列（参考 cc-switch database/schema.rs seed_model_pricing，Standard 短上下文价）----
        // codex 会话日志 2026-12 实际回传 gpt-6-luna / gpt-6-astra；缺价会静默按 0 计费。
        entry("gpt-6-luna", "GPT-6 Luna", "0.10", "0.50", "0.01", "0.125"),
        entry("gpt-6-sol", "GPT-6 Sol", "2", "10", "0.20", "2.50"),
        entry("gpt-6-astra", "GPT-6 Astra", "10", "50", "1", "12.5"),
        entry("gpt-6.1-sol", "GPT-6.1 Sol", "2", "10", "0.10", "2.50"),
        entry("gpt-6.1-terra", "GPT-6.1 Terra", "1", "5", "0.05", "1.25"),
        entry("gpt-6.2-sol", "GPT-6.2 Sol", "2", "10", "0.10", "2.50"),
        entry("gpt-6.2-astra", "GPT-6.2 Astra", "8", "40", "0.40", "10"),
        entry("gpt-6.3-astra", "GPT-6.3 Astra", "8", "40", "0.40", "10"),
        entry("gpt-5.6", "GPT-5.6", "5", "30", "0.50", "6.25"),
        entry("gpt-5.6-luna", "GPT-5.6 Luna", "0.20", "1.20", "0.02", "0.25"),
        entry("gpt-5.6-sol", "GPT-5.6 Sol", "5", "30", "0.50", "6.25"),
        entry("gpt-5.6-terra", "GPT-5.6 Terra", "2", "12", "0.20", "2.50"),
        entry("gpt-5.6-cyber", "GPT-5.6 Cyber", "12.50", "75", "1.25", "15.625"),
        // ---- Google Gemini ----
        entry("gemini-2.5-pro", "Gemini 2.5 Pro", "1.25", "10", "0.3125", "0"),
        entry("gemini-2.5-flash", "Gemini 2.5 Flash", "0.30", "2.50", "0.075", "0"),
        entry("gemini-2.0-flash", "Gemini 2.0 Flash", "0.10", "0.40", "0.025", "0"),
        entry("gemini-4-hydrogen", "Gemini 4 Hydrogen", "1.5", "7.5", "0.075", "0"),
        entry("gemini-4-argon", "Gemini 4 Argon", "4", "20", "0.2", "0"),
        entry("gemini-4-carbon", "Gemini 4 Carbon", "4", "20", "0.2", "0"),
        entry("gemini-4-neon", "Gemini 4 Neon", "3", "15", "0.15", "0"),
        // ---- DeepSeek ----
        entry("deepseek-v3.2", "DeepSeek V3.2", "0.28", "0.42", "0.028", "0"),
        entry("deepseek-v3", "DeepSeek V3", "0.28", "1.11", "0.028", "0"),
        entry("deepseek-chat", "DeepSeek Chat (V3)", "0.28", "1.11", "0.028", "0"),
        entry("deepseek-reasoner", "DeepSeek Reasoner (R1)", "0.14", "2.19", "0.014", "0"),
        // DeepSeek V4.1 Flash 家族（参考 cc-switch schema.rs seed；claude-code 会话经第三方
        // 网关回传 deepseek-v4.1-flash / -max / -1017 / -1214 等 id，缺价会静默按 0 计费）。
        // 生产种子价 0.3/1.2/0.006（dsh 测试里的 1/2/0.1 只是测试覆写，不是种子价）。
        // `deepseek-flash` 是网关/Codex 回传的旧 id：cc-switch `model_pricing` 里为
        // "DeepSeek V4.1 Flash 1214" 档，单价 0.15/0.6/0.003（比 v4.1-flash 低一半）。
        entry("deepseek-flash", "DeepSeek V4.1 Flash 1214", "0.15", "0.6", "0.003", "0"),
        entry("deepseek-v4.1-flash", "DeepSeek V4.1 Flash", "0.3", "1.2", "0.006", "0"),
        entry("deepseek-v4-flash", "DeepSeek V4 Flash", "0.3", "1.2", "0.006", "0"),
        entry("deepseek-v4-flash-0731", "DeepSeek V4 Flash", "0.3", "1.2", "0.006", "0"),
        entry("deepseek-v4.1-flash-1017", "DeepSeek V4.1 Flash", "0.3", "1.2", "0.006", "0"),
        entry("deepseek-v4.1-flash-1214", "DeepSeek V4.1 Flash", "0.3", "1.2", "0.006", "0"),
        entry("deepseek-v4-flash-vision-exp", "DeepSeek V4 Flash Vision Exp", "0.3", "1.2", "0.006", "0"),
        entry("deepseek-v4-pro", "DeepSeek V4 Pro", "1.32", "3.96", "0.044", "0"),
        // ---- 其它主流 ----
        entry("kimi-k2-0905", "Kimi K2", "0.55", "2.20", "0.10", "0"),
        entry("kimi-k3", "Kimi K3", "3", "15", "0.3", "3"),
        entry("kimi-k3.1-pro", "Kimi K3.1 Pro", "2", "10", "0.2", "2"),
        entry("kimi-k3.1-pro-highspeed", "Kimi K3.1 Pro Highspeed", "4", "20", "0.2", "4"),
        entry("kimi-k3.2-flash", "Kimi K3.2 Flash", "0.30", "1.20", "0.006", "0.30"),
        entry("minimax-m3", "MiniMax M3", "0.3137", "1.2549", "0.0627", "0"),
        entry("minimax-m3.1-flash", "MiniMax M3.1 Flash", "0.1494", "0.5976", "0.0149", "0"),
        entry("glm-5.3", "GLM-5.3", "1.4", "4.4", "0.26", "0"),
        entry("glm-5.3-flash", "GLM-5.3 Flash", "0.15", "0.5", "0.03", "0"),
        entry("glm-5.3-flashx", "GLM-5.3 FlashX", "0.37", "1.25", "0.075", "0"),
        entry("qwen3-coder-plus", "Qwen3 Coder Plus", "1.00", "4.00", "0.10", "0"),
    ]
}

fn entry(
    model_id: &str,
    display_name: &str,
    input: &str,
    output: &str,
    cache_read: &str,
    cache_creation: &str,
) -> PricingEntry {
    PricingEntry {
        model_id: model_id.to_string(),
        display_name: display_name.to_string(),
        input_cost_per_million: input.to_string(),
        output_cost_per_million: output.to_string(),
        cache_read_cost_per_million: cache_read.to_string(),
        cache_creation_cost_per_million: cache_creation.to_string(),
    }
}

/// 内置价表 + 用户覆盖价（按 `modelId` 大小写不敏感 upsert），按 modelId 排序返回。
pub(crate) fn merge_pricing(overrides: &[PricingEntry]) -> Vec<PricingEntry> {
    let mut entries = builtin_pricing();
    upsert_overrides(&mut entries, overrides);
    entries
}

/// 把覆盖条目按 `modelId` 大小写不敏感 upsert 进现有表；覆盖行 displayName 为空时
/// 沿用表内既有名，否则回退 modelId。
fn upsert_overrides(entries: &mut Vec<PricingEntry>, overrides: &[PricingEntry]) {
    let mut map: std::collections::BTreeMap<String, PricingEntry> = entries
        .drain(..)
        .map(|e| (e.model_id.to_lowercase(), e))
        .collect();
    for over in overrides {
        let key = over.model_id.trim().to_lowercase();
        if key.is_empty() {
            continue;
        }
        // 覆盖行保留用户填写的 displayName（空则沿用内置名 / modelId）。
        let mut merged = over.clone();
        if merged.display_name.trim().is_empty() {
            merged.display_name = map
                .get(&key)
                .map(|e| e.display_name.clone())
                .unwrap_or_else(|| over.model_id.trim().to_string());
        }
        map.insert(key, merged);
    }
    *entries = map.into_values().collect();
}

/// 从 `v4_policies.pricing.modelOverrides` 构造最高优先级覆盖条目（四项均为字符串）。
///
/// 口径（契约 §3）：`inputPer1M`/`outputPer1M` 必须是有限且 `>= 0` 的数（否则整条跳过，
/// normalize 已校验，这里再防御一次）；`cachedPer1M` 缺省 / 非法回落 `inputPer1M`；
/// `cache_creation` 固定 `"0"`；`display_name` 取模型 id。
pub(crate) fn v4_override_entries(policies: &Value) -> Vec<PricingEntry> {
    let Some(map) = policies
        .pointer("/pricing/modelOverrides")
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (model, entry) in map {
        let Some(entry) = entry.as_object() else { continue };
        let Some(input) = entry.get("inputPer1M").and_then(Value::as_f64) else { continue };
        let Some(output) = entry.get("outputPer1M").and_then(Value::as_f64) else { continue };
        if !input.is_finite() || input < 0.0 || !output.is_finite() || output < 0.0 {
            continue;
        }
        let cached = entry
            .get("cachedPer1M")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(input);
        out.push(PricingEntry {
            model_id: model.clone(),
            display_name: model.clone(),
            input_cost_per_million: money6(input),
            output_cost_per_million: money6(output),
            cache_read_cost_per_million: money6(cached),
            cache_creation_cost_per_million: "0".to_string(),
        });
    }
    out
}

/// 三层合并入口（契约 §3）：内置价表 < `usage_stats/pricing.json` 用户覆盖
/// < `v4_policies.pricing.modelOverrides`（最高优先级）。
pub(crate) fn effective_pricing_entries(
    user_overrides: &[PricingEntry],
    policies: &Value,
) -> Vec<PricingEntry> {
    let mut entries = merge_pricing(user_overrides);
    let v4 = v4_override_entries(policies);
    if !v4.is_empty() {
        upsert_overrides(&mut entries, &v4);
    }
    entries
}

/// 在合并后的价表中查找模型单价；未命中返回 `None`。
pub(crate) fn find_price<'a>(entries: &'a [PricingEntry], model: &str) -> Option<&'a PricingEntry> {
    let raw = model.trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_lowercase();

    // 1) 精确匹配。
    if let Some(e) = entries.iter().find(|e| e.model_id.to_lowercase() == lower) {
        return Some(e);
    }
    // 2) 去掉 reasoning 档后缀（`:max` / `:high` 等）与 provider/ 前缀（可能多层）。
    let no_effort = lower.split(':').next().unwrap_or(&lower).trim();
    let stripped = no_effort.rsplit('/').next().unwrap_or(no_effort);
    if stripped != lower {
        if let Some(e) = entries.iter().find(|e| e.model_id.to_lowercase() == stripped) {
            return Some(e);
        }
    }
    // 3) 去掉 ISO `-YYYY-MM-DD` 与紧凑 `-YYYYMMDD` 日期后缀。
    let mut candidates: Vec<&str> = vec![stripped];
    if let Some(no_iso) = strip_iso_date_suffix(stripped) {
        candidates.push(no_iso);
    }
    if let Some(no_date) = strip_date_suffix(stripped) {
        candidates.push(no_date);
    }
    for cand in &candidates {
        if let Some(e) = entries.iter().find(|e| e.model_id.to_lowercase() == *cand) {
            return Some(e);
        }
    }
    // 4) 最长前缀匹配：日志模型 id 常带版本 / 档位后缀（如 claude-sonnet-4-6-20260217）。
    let mut best: Option<&PricingEntry> = None;
    for e in entries {
        let id = e.model_id.to_lowercase();
        if candidates.iter().any(|c| c.starts_with(&id))
            && best.map(|b| id.len() > b.model_id.len()).unwrap_or(true)
        {
            best = Some(e);
        }
    }
    best
}

/// 去掉结尾 ISO 日期 `-YYYY-MM-DD`（11 字符）后缀。
fn strip_iso_date_suffix(model: &str) -> Option<&str> {
    let bytes = model.as_bytes();
    if bytes.len() <= 11 {
        return None;
    }
    let tail = &model[bytes.len() - 11..];
    let tb = tail.as_bytes();
    if tb[0] != b'-'
        || tb[5] != b'-'
        || tb[8] != b'-'
        || !tail[1..5].bytes().all(|b| b.is_ascii_digit())
        || !tail[6..8].bytes().all(|b| b.is_ascii_digit())
        || !tail[9..11].bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some(&model[..bytes.len() - 11])
}

/// 去掉结尾 `-YYYYMMDD`（8 位数字）后缀。
fn strip_date_suffix(model: &str) -> Option<&str> {
    let bytes = model.as_bytes();
    if bytes.len() < 9 {
        return None;
    }
    let dash = bytes.len() - 9;
    if bytes[dash] != b'-' {
        return None;
    }
    let tail = &model[dash + 1..];
    if tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_digit()) {
        Some(&model[..dash])
    } else {
        None
    }
}

/// 缓存包含型 app：其 `input_tokens` 已包含缓存读/写桶（OpenAI Responses / Codex、
/// Google Gemini、grokbuild、agy 口径，对齐 cc-switch `CACHE_INCLUSIVE_APP_TYPES`）。
/// 这类记录的计费输入必须先扣除缓存桶，否则缓存 token 会被输入价与缓存价重复计费。
/// 新 app 默认按 Claude 式「input 不含缓存」处理（漏加只会让缓存命中率偏低，方向更安全）。
pub(crate) fn cache_inclusive_app(app_type: &str) -> bool {
    matches!(app_type, "codex" | "gemini" | "grokbuild" | "agy")
}

/// 扣除缓存桶后的「新鲜输入」token 数；非缓存包含型原样返回 `input_tokens`。
pub(crate) fn billable_input_tokens(
    app_type: &str,
    input_tokens: u64,
    cache_read_tokens: u64,
    cache_creation_tokens: u64,
) -> u64 {
    if cache_inclusive_app(app_type) {
        input_tokens
            .saturating_sub(cache_read_tokens)
            .saturating_sub(cache_creation_tokens)
    } else {
        input_tokens
    }
}

/// 按定价条目计算一次请求的四项成本与总成本（USD）。
///
/// `app_type` 决定 input token 语义：缓存包含型（codex/gemini/…）的 input 已含缓存，
/// 先扣除缓存读/写再按输入价计；其余 app（claude-code/opencode/…）input 为新鲜输入。
pub(crate) fn cost_breakdown(
    entries: &[PricingEntry],
    model: &str,
    app_type: &str,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_creation_tokens: u64,
) -> CostBreakdown {
    cost_breakdown_tiered(
        entries,
        model,
        app_type,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_creation_tokens,
        None,
    )
}

/// 同 [`cost_breakdown`]，`tier` 为 `Some` 时按 DeepSeek 峰谷档位换算单价
/// （对齐 cc-switch `reprice_log` 在查价后调用 `peak_pricing::adjust`）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn cost_breakdown_tiered(
    entries: &[PricingEntry],
    model: &str,
    app_type: &str,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_creation_tokens: u64,
    tier: Option<PeakTier>,
) -> CostBreakdown {
    let price = find_price(entries, model);
    let mut prices = match price {
        Some(p) => [
            parse_price(&p.input_cost_per_million),
            parse_price(&p.output_cost_per_million),
            parse_price(&p.cache_read_cost_per_million),
            parse_price(&p.cache_creation_cost_per_million),
        ],
        None => [0.0, 0.0, 0.0, 0.0],
    };
    if let Some(tier) = tier {
        usage_stats_peak::adjust_prices(&mut prices, model, tier);
    }
    let [input_price, output_price, cache_read_price, cache_creation_price] = prices;
    let billable_input =
        billable_input_tokens(app_type, input_tokens, cache_read_tokens, cache_creation_tokens);
    let input_cost = billable_input as f64 / 1_000_000.0 * input_price;
    let output_cost = output_tokens as f64 / 1_000_000.0 * output_price;
    let cache_read_cost = cache_read_tokens as f64 / 1_000_000.0 * cache_read_price;
    let cache_creation_cost = cache_creation_tokens as f64 / 1_000_000.0 * cache_creation_price;
    CostBreakdown {
        pricing_model: price.map(|p| p.model_id.clone()),
        input_cost,
        output_cost,
        cache_read_cost,
        cache_creation_cost,
        total_cost: input_cost + output_cost + cache_read_cost + cache_creation_cost,
    }
}

/// 第六轮 §2：v4 覆盖直算入口。
///
/// 命中 `v4_policies.pricing.modelOverrides` 时：
/// - 阶梯价：按本次请求 input tokens 选档（严格 `aboveInputTokens < input`，取最大命中阈值档；
///   无命中用顶层基础价），整单按选中档的 input/output/cached/cacheWrite 计价；
/// - `cacheWritePer1M` 按 `cache_creation_tokens` 计缓存写成本（缺省 0）。
///   未命中 v4 覆盖时回退 [`cost_breakdown`]（effective entries：v4 基础条目 > pricing.json > 内置）。
// 入参对应一次请求的定价输入（模型 / app / 四类 token），与 cost_breakdown 同口径；局部放行 too_many_arguments。
#[allow(clippy::too_many_arguments)]
pub(crate) fn cost_breakdown_with_v4_overrides(
    policies: &Value,
    entries: &[PricingEntry],
    model: &str,
    app_type: &str,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_creation_tokens: u64,
) -> CostBreakdown {
    cost_breakdown_with_v4_overrides_tiered(
        policies,
        entries,
        model,
        app_type,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_creation_tokens,
        None,
    )
}

/// 同 [`cost_breakdown_with_v4_overrides`]，`tier` 为 `Some` 时叠加 DeepSeek 峰谷换算。
#[allow(clippy::too_many_arguments)]
pub(crate) fn cost_breakdown_with_v4_overrides_tiered(
    policies: &Value,
    entries: &[PricingEntry],
    model: &str,
    app_type: &str,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_creation_tokens: u64,
    tier: Option<PeakTier>,
) -> CostBreakdown {
    if let Some(cost) = v4_direct_cost(
        policies,
        model,
        app_type,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_creation_tokens,
        tier,
    ) {
        return cost;
    }
    cost_breakdown_tiered(
        entries,
        model,
        app_type,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_creation_tokens,
        tier,
    )
}

/// 仅当模型命中 v4 覆盖时返回直算结果；否则 `None`（调用方回退常规合并价表）。
#[allow(clippy::too_many_arguments)]
fn v4_direct_cost(
    policies: &Value,
    model: &str,
    app_type: &str,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_creation_tokens: u64,
    tier: Option<PeakTier>,
) -> Option<CostBreakdown> {
    let map = policies.pointer("/pricing/modelOverrides")?.as_object()?;
    let raw = model.trim();
    let (matched_key, entry) = map
        .get(raw)
        .map(|v| (raw.to_string(), v))
        .or_else(|| {
            map.iter()
                .find(|(key, _)| key.trim().eq_ignore_ascii_case(raw))
                .map(|(key, value)| (key.clone(), value))
        })?;
    let entry = entry.as_object()?;
    let base_input = entry.get("inputPer1M").and_then(Value::as_f64)?;
    let base_output = entry.get("outputPer1M").and_then(Value::as_f64)?;
    if !base_input.is_finite() || base_input < 0.0 || !base_output.is_finite() || base_output < 0.0 {
        return None;
    }
    let base_cached = entry
        .get("cachedPer1M")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(base_input);
    let base_cache_write = entry
        .get("cacheWritePer1M")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.0);

    struct Tier {
        threshold: f64,
        input: f64,
        output: f64,
        cached: f64,
        cache_write: f64,
    }
    let mut tiers: Vec<Tier> = Vec::new();
    if let Some(arr) = entry.get("tiers").and_then(Value::as_array) {
        for tier in arr {
            let Some(t) = tier.as_object() else { continue };
            let Some(threshold) = t.get("aboveInputTokens").and_then(Value::as_f64) else {
                continue;
            };
            let Some(tier_input) = t.get("inputPer1M").and_then(Value::as_f64) else {
                continue;
            };
            let Some(tier_output) = t.get("outputPer1M").and_then(Value::as_f64) else {
                continue;
            };
            if !threshold.is_finite()
                || threshold <= 0.0
                || !tier_input.is_finite()
                || tier_input < 0.0
                || !tier_output.is_finite()
                || tier_output < 0.0
            {
                continue;
            }
            let tier_cached = t
                .get("cachedPer1M")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(tier_input);
            let tier_cache_write = t
                .get("cacheWritePer1M")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(0.0);
            tiers.push(Tier {
                threshold,
                input: tier_input,
                output: tier_output,
                cached: tier_cached,
                cache_write: tier_cache_write,
            });
        }
    }
    let input_f = input_tokens as f64;
    // 严格 aboveInputTokens < input，取最大命中阈值档（input==阈值不命中，用基础档）。
    let selected = tiers
        .iter()
        .filter(|t| t.threshold < input_f)
        .max_by(|a, b| {
            a.threshold
                .partial_cmp(&b.threshold)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    let (input_price, output_price, cached_price, cache_write_price) = match selected {
        Some(t) => (t.input, t.output, t.cached, t.cache_write),
        None => (base_input, base_output, base_cached, base_cache_write),
    };
    let mut prices = [input_price, output_price, cached_price, cache_write_price];
    if let Some(tier) = tier {
        usage_stats_peak::adjust_prices(&mut prices, model, tier);
    }
    let [input_price, output_price, cached_price, cache_write_price] = prices;
    let per_m = |tokens: u64, price: f64| tokens as f64 / 1_000_000.0 * price;
    // 档位选择仍按原始 input_tokens（请求体量），计费输入对缓存包含型 app 先扣缓存桶。
    let billable_input =
        billable_input_tokens(app_type, input_tokens, cache_read_tokens, cache_creation_tokens);
    let input_cost = per_m(billable_input, input_price);
    let output_cost = per_m(output_tokens, output_price);
    let cache_read_cost = per_m(cache_read_tokens, cached_price);
    let cache_creation_cost = per_m(cache_creation_tokens, cache_write_price);
    Some(CostBreakdown {
        pricing_model: Some(matched_key),
        input_cost,
        output_cost,
        cache_read_cost,
        cache_creation_cost,
        total_cost: input_cost + output_cost + cache_read_cost + cache_creation_cost,
    })
}

/// 成本计算结果（内部 f64，出口再格式化）。
#[derive(Debug, Clone)]
pub(crate) struct CostBreakdown {
    pub pricing_model: Option<String>,
    pub input_cost: f64,
    pub output_cost: f64,
    pub cache_read_cost: f64,
    pub cache_creation_cost: f64,
    pub total_cost: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_table_covers_mainstream_families() {
        let ids: Vec<String> = builtin_pricing().into_iter().map(|e| e.model_id).collect();
        for expected in [
            "claude-sonnet-4-6",
            "gpt-4o",
            "gemini-2.5-flash",
            "deepseek-chat",
        ] {
            assert!(ids.iter().any(|id| id == expected), "缺少内置模型 {expected}");
        }
    }

    #[test]
    fn merge_overrides_upsert_by_case_insensitive_id_and_keeps_display_name() {
        let overrides = vec![PricingEntry {
            model_id: "CLAUDE-SONNET-4-6".into(),
            display_name: String::new(),
            input_cost_per_million: "9.99".into(),
            output_cost_per_million: "0".into(),
            cache_read_cost_per_million: "0".into(),
            cache_creation_cost_per_million: "0".into(),
        }];
        let merged = merge_pricing(&overrides);
        let hit = merged
            .iter()
            .find(|e| e.model_id.eq_ignore_ascii_case("claude-sonnet-4-6"))
            .expect("覆盖行存在");
        assert_eq!(hit.input_cost_per_million, "9.99");
        assert_eq!(hit.display_name, "Claude Sonnet 4.6");
        // 内置其它模型仍在。
        assert!(merged.iter().any(|e| e.model_id == "gpt-4o"));
    }

    #[test]
    fn find_price_exact_provider_prefix_date_suffix_and_prefix() {
        let entries = merge_pricing(&[]);
        assert!(find_price(&entries, "claude-sonnet-4-6").is_some());
        assert!(find_price(&entries, "openrouter/anthropic/claude-sonnet-4-6").is_some());
        assert!(find_price(&entries, "claude-sonnet-4-6-20260217").is_some());
        // 未知模型返回 None（成本按 0）。
        assert!(find_price(&entries, "totally-unknown-model-xyz").is_none());
    }

    #[test]
    fn cost_breakdown_uses_four_price_components() {
        let entries = merge_pricing(&[]);
        // claude-sonnet-4-6: input 3 / output 15 / cache read 0.30 / cache write 3.75 每百万。
        let c = cost_breakdown(&entries, "claude-sonnet-4-6", "claude-code", 1_000_000, 1_000_000, 1_000_000, 1_000_000);
        assert!((c.input_cost - 3.0).abs() < 1e-9);
        assert!((c.output_cost - 15.0).abs() < 1e-9);
        assert!((c.cache_read_cost - 0.30).abs() < 1e-9);
        assert!((c.cache_creation_cost - 3.75).abs() < 1e-9);
        assert!((c.total_cost - 22.05).abs() < 1e-9);
        assert_eq!(c.pricing_model.as_deref(), Some("claude-sonnet-4-6"));
    }

    #[test]
    fn unknown_model_costs_zero_but_tokens_kept() {
        let entries = merge_pricing(&[]);
        let c = cost_breakdown(&entries, "unknown-x", "", 100, 200, 0, 0);
        assert_eq!(c.total_cost, 0.0);
        assert!(c.pricing_model.is_none());
    }

    #[test]
    fn v4_model_overrides_have_highest_priority() {
        let policies = serde_json::json!({
            "pricing": {"modelOverrides": {
                "gpt-4o": {"inputPer1M": 9.99, "outputPer1M": 20.0, "cachedPer1M": 1.0},
                "custom-x": {"inputPer1M": 5.0, "outputPer1M": 10.0}
            }}
        });
        // 用户覆盖把 gpt-4o 改成 1.0；v4 必须压过它与内置。
        let user = vec![PricingEntry {
            model_id: "gpt-4o".into(),
            display_name: "GPT-4o".into(),
            input_cost_per_million: "1.0".into(),
            output_cost_per_million: "1.0".into(),
            cache_read_cost_per_million: "0".into(),
            cache_creation_cost_per_million: "0".into(),
        }];
        let entries = effective_pricing_entries(&user, &policies);
        let gpt = find_price(&entries, "gpt-4o").expect("gpt-4o 存在");
        assert_eq!(gpt.input_cost_per_million, "9.990000");
        assert_eq!(gpt.output_cost_per_million, "20.000000");
        assert_eq!(gpt.cache_read_cost_per_million, "1.000000");
        assert_eq!(gpt.cache_creation_cost_per_million, "0");
        assert_eq!(gpt.display_name, "gpt-4o", "display_name 取模型 id");
        // 自定义模型进入表且成本为正（input 5 + output 10 = 15 / Mtok）。
        let c = cost_breakdown(&entries, "custom-x", "", 1_000_000, 1_000_000, 0, 0);
        assert!((c.total_cost - 15.0).abs() < 1e-9);
        // 未配置模型仍按 0（不臆造）。
        let c0 = cost_breakdown(&entries, "totally-unknown", "", 1_000_000, 0, 0, 0);
        assert_eq!(c0.total_cost, 0.0);
        assert!(c0.pricing_model.is_none());
    }

    #[test]
    fn v4_direct_cost_tiers_strict_threshold_and_cache_write() {
        let policies = serde_json::json!({
            "pricing": {"modelOverrides": {
                "tier-model": {
                    "inputPer1M": 1.0, "outputPer1M": 2.0, "cachedPer1M": 0.5,
                    "cacheWritePer1M": 0.1,
                    "tiers": [
                        {"aboveInputTokens": 1000, "inputPer1M": 3.0, "outputPer1M": 4.0,
                         "cachedPer1M": 1.0, "cacheWritePer1M": 0.2},
                        {"aboveInputTokens": 10000, "inputPer1M": 5.0, "outputPer1M": 6.0,
                         "cachedPer1M": 2.0, "cacheWritePer1M": 0.3}
                    ]
                }
            }}
        });
        // input=500：无档命中（阈值严格大于），用顶层基础价。
        let low = cost_breakdown_with_v4_overrides(
            &policies, &[], "tier-model", "", 500, 1000, 1000, 1000,
        );
        assert!((low.total_cost - 0.0031).abs() < 1e-9, "low={}", low.total_cost);
        assert_eq!(low.pricing_model.as_deref(), Some("tier-model"));
        // input==1000：严格不命中 1000 档，仍顶层（input 成本 0.001 + 其余 0.0026）。
        let at_threshold = cost_breakdown_with_v4_overrides(
            &policies, &[], "tier-model", "", 1000, 1000, 1000, 1000,
        );
        assert!((at_threshold.total_cost - 0.0036).abs() < 1e-9);
        // input=1500：命中 1000 档（整单按档价，cacheWrite 取档内 0.2）。
        let mid = cost_breakdown_with_v4_overrides(
            &policies, &[], "tier-model", "", 1500, 1000, 1000, 1000,
        );
        assert!((mid.total_cost - 0.0097).abs() < 1e-9, "mid={}", mid.total_cost);
        // input=20000：命中最高 10000 档。
        let high = cost_breakdown_with_v4_overrides(
            &policies, &[], "tier-model", "", 20000, 1000, 1000, 1000,
        );
        assert!((high.total_cost - 0.1083).abs() < 1e-9, "high={}", high.total_cost);
    }

    #[test]
    fn v4_direct_cost_tier_defaults_cached_to_input_and_cache_write_zero() {
        let policies = serde_json::json!({
            "pricing": {"modelOverrides": {
                "tier-default": {
                    "inputPer1M": 1.0, "outputPer1M": 1.0,
                    "tiers": [
                        {"aboveInputTokens": 1000, "inputPer1M": 4.0, "outputPer1M": 8.0}
                    ]
                }
            }}
        });
        // 命中档但未给 cachedPer1M/cacheWritePer1M：cached 默认=档 input(4)，cacheWrite=0。
        let cost = cost_breakdown_with_v4_overrides(
            &policies, &[], "tier-default", "", 2000, 0, 1000, 1000,
        );
        // input 2000*4/1e6=0.008；cache_read 1000*4/1e6=0.004；cache_creation=0。
        assert!((cost.total_cost - 0.012).abs() < 1e-9, "cost={}", cost.total_cost);
        assert_eq!(cost.cache_creation_cost, 0.0);
    }

    #[test]
    fn v4_direct_cost_falls_back_to_effective_entries_when_no_override() {
        let policies = serde_json::json!({"pricing": {"modelOverrides": {}}});
        let entries = vec![PricingEntry {
            model_id: "fallback-model".into(),
            display_name: "Fallback".into(),
            input_cost_per_million: "2.0".into(),
            output_cost_per_million: "3.0".into(),
            cache_read_cost_per_million: "0".into(),
            cache_creation_cost_per_million: "0".into(),
        }];
        let cost = cost_breakdown_with_v4_overrides(
            &policies, &entries, "fallback-model", "", 1_000_000, 1_000_000, 0, 0,
        );
        assert!((cost.total_cost - 5.0).abs() < 1e-9);
        assert_eq!(cost.pricing_model.as_deref(), Some("fallback-model"));
    }

    #[test]
    fn v4_direct_cost_matches_model_case_insensitively() {
        let policies = serde_json::json!({
            "pricing": {"modelOverrides": {"Tier-Model": {"inputPer1M": 1.0, "outputPer1M": 1.0}}}
        });
        let cost = cost_breakdown_with_v4_overrides(
            &policies, &[], "tier-model", "", 1_000_000, 0, 0, 0,
        );
        assert!((cost.total_cost - 1.0).abs() < 1e-9);
        assert_eq!(cost.pricing_model.as_deref(), Some("Tier-Model"));
    }

    #[test]
    fn deepseek_v41_flash_family_priced_nonzero_and_prefix_matches_max_suffix() {
        let entries = merge_pricing(&[]);
        // 裸 id 与带版本 / 档位后缀都能命中（deepseek-v4.1-flash-max 走最长前缀兜底）。
        for model in [
            "deepseek-v4.1-flash",
            "deepseek-v4.1-flash-max",
            "deepseek-v4.1-flash-1017",
            "deepseek-v4.1-flash-1214",
        ] {
            let price = find_price(&entries, model)
                .unwrap_or_else(|| panic!("{model} 应命中内置价表"));
            assert!(
                price.model_id.starts_with("deepseek"),
                "{model} 命中异常价目行：{}",
                price.model_id
            );
            let c = cost_breakdown(&entries, model, "claude-code", 1_000_000, 1_000_000, 0, 0);
            // input 0.3 + output 1.2 = 1.5 / Mtok，必须非零（回归 deepseek 成本全 0）。
            assert!((c.total_cost - 1.5).abs() < 1e-9, "model={model} cost={}", c.total_cost);
        }
        // deepseek-flash 旧 id：对齐 cc-switch 的 1214 档价 0.15/0.6/0.003。
        let c = cost_breakdown(&entries, "deepseek/deepseek-flash", "codex", 1_000_000, 1_000_000, 0, 0);
        assert!((c.total_cost - 0.75).abs() < 1e-9, "cost={}", c.total_cost);
        assert_eq!(c.pricing_model.as_deref(), Some("deepseek-flash"));
    }

    #[test]
    fn gpt6_luna_priced_nonzero() {
        let entries = merge_pricing(&[]);
        let c = cost_breakdown(&entries, "gpt-6-luna", "codex", 1_000_000, 1_000_000, 0, 0);
        // input 0.10 + output 0.50 = 0.60 / Mtok。
        assert!((c.total_cost - 0.60).abs() < 1e-9);
        assert_eq!(c.pricing_model.as_deref(), Some("gpt-6-luna"));
    }

    #[test]
    fn codex_cache_inclusive_input_not_double_billed() {
        let entries = merge_pricing(&[]);
        // codex input_tokens=1000 已含 cache_read=800；新鲜输入只有 200。
        // gpt-6-luna: input 0.10 / cache_read 0.01 / output 0.50 每百万。
        let c = cost_breakdown(&entries, "gpt-6-luna", "codex", 1000, 1000, 800, 0);
        // 新鲜输入 200*0.10/1e6 = 0.00002；缓存读 800*0.01/1e6 = 0.000008；输出 1000*0.50/1e6 = 0.0005。
        let expected = 200.0 * 0.10 / 1e6 + 800.0 * 0.01 / 1e6 + 1000.0 * 0.50 / 1e6;
        assert!((c.total_cost - expected).abs() < 1e-12, "got {}", c.total_cost);
        // 若错误地把 1000 全按输入价计，会得到 0.0001 + 0.000008 + 0.0005，明显更大。
        assert!(c.input_cost < 1000.0 * 0.10 / 1e6);
    }

    #[test]
    fn claude_input_excludes_cache_and_is_billed_full() {
        let entries = merge_pricing(&[]);
        // claude-code 语义：input 是新鲜输入，缓存桶独立计费，不做扣除。
        let c = cost_breakdown(&entries, "claude-sonnet-4-6", "claude-code", 1000, 0, 800, 0);
        let expected = 1000.0 * 3.0 / 1e6 + 800.0 * 0.30 / 1e6;
        assert!((c.total_cost - expected).abs() < 1e-12);
    }
}
