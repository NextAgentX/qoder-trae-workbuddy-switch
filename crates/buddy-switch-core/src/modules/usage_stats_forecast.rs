//! A3 本月耗尽预测（确定性口径，纯函数 + 存储入口）。
//!
//! 口径（契约 `.tmp-review/fix2-phase2-contract.md` A3）：
//! - `monthToDateUsd`：本地时区本月 1 日 00:00 至 now 的请求 `total_cost_usd` 求和；
//! - `elapsedDays` = 今天是当月第几天（1..=daysInMonth）；
//! - `dailyAvgUsd = monthToDateUsd / max(elapsedDays, 1)`；
//! - `forecastUsd = monthToDateUsd + dailyAvgUsd * remainingDays`；
//! - `basis` 固定文案「本月已用 ÷ 已过天数 × 当月天数」。
//!
//! 不做任何外推 / 机器学习；无记录时全部为 0（不造假）。
//!
//! ## 账期口径（第四轮扩展）
//! - 默认 `forecast.billingCycleStartDay = 1`：自然月（本地时区每月 1 日 00:00 起算），
//!   与旧行为逐字段一致；
//! - `2..=28`：按「每月 startDay 起、次月 (startDay-1) 止」的滚动账期窗口聚合
//!   （见 [`forecast_from_records_with_cycle`]），用于对齐自定义出账日。
//!
//! ## 订阅锚点（第五轮契约 §2）
//! `forecast.followSubscriptionId` 命中 `subscriptions.items[]` 且订阅启用、`renewDay`
//! 合法（1..=31）时，账期窗口改以订阅续费日为锚点：monthly 按月 clamp，yearly 用
//! `startDate` 的月 + `renewDay`（缺省用 startDate 的日）做周年锚点；输出追加
//! `anchorSource`（`billingCycleStartDay` / `subscription`）与仅订阅命中时的
//! `subscriptionId`。订阅被删 / 禁用 / 锚点非法 / followSubscriptionId=null 时回落
//! `forecast.billingCycleStartDay`。
//!
//! ## 仍保留的诚实边界
//! 订阅锚点只决定**用量统计的滚动窗口起点**，不声称与订阅账单的真实扣款时刻 / 金额对齐；
//! yearly 周年按本地日历推算，不做时区 / 闰秒 / 账单周期的业务裁决。

use chrono::{DateTime, Datelike, TimeZone};
use serde_json::{json, Value};

use super::usage_stats_model::{money6, UsageRecord, UsageStore};

/// 纯函数（旧签名 wrapper）：固定自然月账期（`billingCycleStartDay = 1`）。
///
/// 行为与第四轮之前**逐字段一致**；新调用方请用 [`forecast_from_records_with_anchor`]。
/// 仅测试沿用旧签名；生产代码统一走 [`forecast_from_records_with_anchor`]，故标 `#[cfg(test)]`
/// 避免非测试构建（如 server 依赖 core）报 dead_code。
#[cfg(test)]
pub(crate) fn forecast_from_records<Tz: TimeZone>(
    records: &[UsageRecord],
    now: DateTime<Tz>,
) -> Value
where
    Tz::Offset: std::fmt::Display,
{
    forecast_from_records_with_cycle(records, now, 1)
}

/// 账期锚点规格（第五轮 §2 / 第六轮 §4）：描述一个滚动账期窗口的起点锚点。
#[derive(Debug, Clone)]
pub(crate) struct CycleAnchorSpec {
    /// 实际锚点日（monthly = 月内日 1..=31；yearly = 周年月内日 1..=31；序列模式 = anchorDate 日）。
    pub day: u32,
    /// `true` = yearly 旧路径（用 `anniversary_month` + `day` 做周年锚点）；`false` = monthly / 序列模式。
    pub yearly: bool,
    /// yearly 周年锚点月份（来自订阅 `startDate` 的月）；monthly 忽略。
    pub anniversary_month: Option<u32>,
    /// 输出 `anchorSource`：`"billingCycleStartDay"` 或 `"subscription"`。
    pub source: String,
    /// 仅订阅命中时输出 `subscriptionId`。
    pub subscription_id: Option<String>,
    /// 第六轮 §4：有效订阅 `anchorDate`（序列模式起点）；`None` 走旧 renewDay/startDate 规则。
    pub anchor_date: Option<chrono::NaiveDate>,
    /// 序列模式按月步进的月数（monthly=1 / quarterly=3 / yearly=12）；与 `custom_days` 互斥。
    pub period_months: Option<u32>,
    /// 序列模式按天步进的天数（custom 周期，1..=366）。
    pub custom_days: Option<u32>,
}

impl CycleAnchorSpec {
    /// 策略 / payload 显式账期日锚点（旧逻辑，anchorSource=billingCycleStartDay）。
    fn billing_day(day: u32) -> Self {
        Self {
            day,
            yearly: false,
            anniversary_month: None,
            source: "billingCycleStartDay".to_string(),
            subscription_id: None,
            anchor_date: None,
            period_months: None,
            custom_days: None,
        }
    }

    /// 订阅续费锚点（第五轮旧路径：monthly/yearly，anchorSource=subscription）。
    fn subscription(
        day: u32,
        yearly: bool,
        anniversary_month: Option<u32>,
        subscription_id: String,
    ) -> Self {
        Self {
            day,
            yearly,
            anniversary_month,
            source: "subscription".to_string(),
            subscription_id: Some(subscription_id),
            anchor_date: None,
            period_months: None,
            custom_days: None,
        }
    }

    /// 第六轮 §4：订阅 `anchorDate` 序列锚点（monthly/quarterly/yearly 按月步进，custom 按天）。
    fn subscription_sequence(
        anchor_date: chrono::NaiveDate,
        period_months: Option<u32>,
        custom_days: Option<u32>,
        subscription_id: String,
    ) -> Self {
        Self {
            day: anchor_date.day(),
            yearly: false,
            anniversary_month: None,
            source: "subscription".to_string(),
            subscription_id: Some(subscription_id),
            anchor_date: Some(anchor_date),
            period_months,
            custom_days,
        }
    }
}

/// 纯函数（旧签名）：给定请求记录、参考时刻与账期起始日（monthly，1..=28），产出预测 JSON。
///
/// 第四轮口径保留；第五轮起内部委托 [`forecast_from_records_with_anchor`]，
/// 输出额外带 `anchorSource="billingCycleStartDay"`（旧字段值逐字段不变）。
/// 仅测试沿用；生产走 [`forecast_from_records_with_anchor`]。
#[cfg(test)]
pub(crate) fn forecast_from_records_with_cycle<Tz: TimeZone>(
    records: &[UsageRecord],
    now: DateTime<Tz>,
    billing_cycle_start_day: u32,
) -> Value
where
    Tz::Offset: std::fmt::Display,
{
    // 防御：直接调用方传入非法值时回落自然月（策略层 normalize 已兜底，这里双保险）。
    let day = if (1..=28).contains(&billing_cycle_start_day) {
        billing_cycle_start_day
    } else {
        1
    };
    forecast_from_records_with_anchor(records, now, &CycleAnchorSpec::billing_day(day))
}

/// 纯函数：按锚点规格计算滚动账期预测（第五轮契约 §2）。
///
/// 窗口（本地时区）：最近一个锚点日 00:00（含）～ 下一锚点日 00:00 前
/// （`cycleEnd` = 下一锚点日前一天，含）。monthly 下一锚点 = 下月锚点日（clamp）；
/// yearly 下一锚点 = 下一年同月同日（clamp，如 2/29 → 非闰年 2/28）。
/// `cycleTotalDays` = 窗口天数；`elapsedDays` = 1-based 第几天；`remainingDays = total - elapsed`。
pub(crate) fn forecast_from_records_with_anchor<Tz: TimeZone>(
    records: &[UsageRecord],
    now: DateTime<Tz>,
    spec: &CycleAnchorSpec,
) -> Value
where
    Tz::Offset: std::fmt::Display,
{
    let year = now.year();
    let month = now.month();
    let now_ms = now.timestamp_millis();
    let tz = now.timezone();
    let today = now.date_naive();

    // 旧自然月字段：startDay=1 时与旧实现逐字段一致（monthStart 恒为当前自然月 1 日）。
    let first_day = chrono::NaiveDate::from_ymd_opt(year, month, 1);
    let next_month_first = if month == 12 {
        chrono::NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        chrono::NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    let days_in_month = match (first_day, next_month_first) {
        (Some(first), Some(next)) => (next - first).num_days() as u32,
        _ => 30,
    };

    // 最近一个锚点日（本地日历）与下一锚点日。
    let (anchor_naive, next_anchor_naive) = if let Some(date0) = spec.anchor_date {
        // 第六轮 §4：订阅 anchorDate 序列（monthly/quarterly/yearly 按月步进，custom 按天）。
        if let Some(cycle_days) = spec.custom_days {
            anchor_sequence_days(date0, today, cycle_days)
        } else {
            anchor_sequence_months(date0, today, spec.period_months.unwrap_or(1))
        }
    } else if spec.yearly {
        let anniversary_month = spec.anniversary_month.unwrap_or(month);
        let this_year = clamp_day_in_month(year, anniversary_month, spec.day);
        let anchor = if this_year <= today {
            this_year
        } else {
            clamp_day_in_month(year - 1, anniversary_month, spec.day)
        };
        let next = clamp_day_in_month(anchor.year() + 1, anniversary_month, spec.day);
        (anchor, next)
    } else {
        let this_month = clamp_day_in_month(year, month, spec.day);
        let anchor = if this_month <= today {
            this_month
        } else {
            let (prev_y, prev_m) = prev_month(year, month);
            clamp_day_in_month(prev_y, prev_m, spec.day)
        };
        let next = next_month_anchor(anchor.year(), anchor.month(), spec.day);
        (anchor, next)
    };

    let cycle_start_y = anchor_naive.year();
    let cycle_start_m = anchor_naive.month();
    let cycle_start_d = anchor_naive.day();
    let cycle_start_ms = tz
        .with_ymd_and_hms(cycle_start_y, cycle_start_m, cycle_start_d, 0, 0, 0)
        .single()
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(now_ms);

    // 账期最后一天（含）= 下一锚点日前一天。
    let cycle_end_naive = next_anchor_naive.pred_opt().unwrap_or(anchor_naive);
    let cycle_total_days = (next_anchor_naive - anchor_naive).num_days() as u32;

    // elapsedDays = now 在账期内的 1-based 第几天；钳制到 [1, cycle_total_days]。
    let elapsed_days = ((today - anchor_naive).num_days() as u32 + 1)
        .clamp(1, cycle_total_days.max(1));
    let remaining_days = cycle_total_days.saturating_sub(elapsed_days);

    // 窗口求和：[cycleStartMs, nowMs]（now 必在下一锚点之前，等价于下一锚点 00:00 前）。
    let mut window_sum = 0.0f64;
    for record in records {
        if record.created_at >= cycle_start_ms && record.created_at <= now_ms
            && record.total_cost_usd.is_finite() && record.total_cost_usd > 0.0
        {
            window_sum += record.total_cost_usd;
        }
    }
    let daily_avg = window_sum / elapsed_days.max(1) as f64;
    let forecast = window_sum + daily_avg * remaining_days as f64;

    let basis = if spec.source == "billingCycleStartDay" && !spec.yearly && spec.day == 1 {
        "本月已用 ÷ 已过天数 × 当月天数"
    } else {
        "账期已用 ÷ 账期已过天数 × 账期总天数"
    };

    let mut out = json!({
        // 旧字段全部保留；startDay=1 时与旧实现逐字段一致。
        "monthStart": format!("{year:04}-{month:02}-01"),
        "asOf": now.format("%Y-%m-%d").to_string(),
        "monthToDateUsd": money6(window_sum),
        "elapsedDays": elapsed_days,
        "daysInMonth": days_in_month,
        "remainingDays": remaining_days,
        "dailyAvgUsd": money6(daily_avg),
        "forecastUsd": money6(forecast),
        "basis": basis,
        // 第四轮追加：自定义账期口径；第五轮：订阅锚点时为 renewDay；
        // 第六轮 §4：统一输出当前 cycleStart 的实际日（序列 / clamp 后也取真实锚点日）。
        "billingCycleStartDay": anchor_naive.day(),
        "cycleStart": anchor_naive.format("%Y-%m-%d").to_string(),
        "cycleEnd": cycle_end_naive.format("%Y-%m-%d").to_string(),
        "cycleTotalDays": cycle_total_days,
        // 第五轮追加：锚点来源；subscriptionId 仅订阅命中时插入。
        "anchorSource": spec.source,
    });
    if let Some(subscription_id) = &spec.subscription_id {
        out["subscriptionId"] = json!(subscription_id);
    }
    out
}

/// 该年月的天数（本地日历）。
fn days_in_month_count(year: i32, month: u32) -> u32 {
    let first = chrono::NaiveDate::from_ymd_opt(year, month, 1);
    let next = if month == 12 {
        chrono::NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        chrono::NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    match (first, next) {
        (Some(first), Some(next)) => (next - first).num_days() as u32,
        _ => 30,
    }
}

/// 把日 clamp 到该年月最后一天（如 2 月 31 → 28/29），返回合法日期。
fn clamp_day_in_month(year: i32, month: u32, day: u32) -> chrono::NaiveDate {
    let last = days_in_month_count(year, month);
    let clamped = day.clamp(1, last);
    chrono::NaiveDate::from_ymd_opt(year, month, clamped)
        .unwrap_or_else(|| chrono::NaiveDate::from_ymd_opt(year, month, 1).unwrap())
}

/// 上一个月的 (年, 月)。
fn prev_month(year: i32, month: u32) -> (i32, u32) {
    if month == 1 {
        (year - 1, 12)
    } else {
        (year, month - 1)
    }
}

/// 下月同一锚点日（clamp，如 1/31 → 2/28）。
fn next_month_anchor(year: i32, month: u32, day: u32) -> chrono::NaiveDate {
    let (next_y, next_m) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    clamp_day_in_month(next_y, next_m, day)
}

/// 第六轮 §4：从 `anchorDate` 起按月步进（monthly=1 / quarterly=3 / yearly=12），
/// 返回 `<= today` 的最近锚点与下一锚点；同日 clamp 到目标月最后一天（2/29 → 非闰 2/28）。
fn anchor_sequence_months(
    date0: chrono::NaiveDate,
    today: chrono::NaiveDate,
    step_months: u32,
) -> (chrono::NaiveDate, chrono::NaiveDate) {
    let step = step_months.max(1);
    let mut k = 0u32;
    loop {
        let candidate = add_months_clamp(date0, (k + 1) * step);
        if candidate <= today {
            k += 1;
        } else {
            break;
        }
    }
    let anchor = add_months_clamp(date0, k * step);
    let next = add_months_clamp(date0, (k + 1) * step);
    (anchor, next)
}

/// 第六轮 §4：从 `anchorDate` 起按固定天数步进（custom 周期），返回最近锚点与下一锚点。
fn anchor_sequence_days(
    date0: chrono::NaiveDate,
    today: chrono::NaiveDate,
    cycle_days: u32,
) -> (chrono::NaiveDate, chrono::NaiveDate) {
    let step = cycle_days.max(1) as i64;
    let elapsed = (today - date0).num_days().max(0);
    let k = (elapsed / step) as u32;
    let anchor = date0 + chrono::Duration::days((k as i64) * step);
    let next = anchor + chrono::Duration::days(step);
    (anchor, next)
}

/// 日期加 `months` 个自然月，日 clamp 到目标月最后一天（如 1/31 +1 月 → 2/28）。
fn add_months_clamp(date: chrono::NaiveDate, months: u32) -> chrono::NaiveDate {
    let total = date.year() * 12 + (date.month() as i32 - 1) + months as i32;
    let year = total / 12;
    let month = total % 12 + 1;
    let last = days_in_month_count(year, month as u32);
    let day = date.day().min(last);
    chrono::NaiveDate::from_ymd_opt(year, month as u32, day)
        .unwrap_or_else(|| chrono::NaiveDate::from_ymd_opt(year, month as u32, 1).unwrap())
}

/// 解析账期锚点规格（第五轮契约 §2 优先级）：
/// 1. payload 显式合法 `billingCycleStartDay` / `billing_cycle_start_day`（1..=28）；
/// 2. `forecast.followSubscriptionId` 命中启用且锚点合法的订阅；
/// 3. 策略 `forecast.billingCycleStartDay`（1..=28）；
/// 4. 回落 1（自然月）。
pub(crate) fn resolve_anchor_spec(
    policy: &Value,
    payload: &Value,
    today: chrono::NaiveDate,
) -> CycleAnchorSpec {
    // 1) payload 显式合法日最高优先（非法值不阻断后续订阅 / 策略回落）。
    if let Some(day) = payload
        .get("billingCycleStartDay")
        .or_else(|| payload.get("billing_cycle_start_day"))
        .and_then(Value::as_u64)
        .filter(|day| (1..=28).contains(day))
    {
        return CycleAnchorSpec::billing_day(day as u32);
    }

    // 2) followSubscriptionId 命中订阅。
    let follow_id = policy
        .pointer("/forecast/followSubscriptionId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(follow_id) = follow_id {
        if let Some(subscription) = policy
            .pointer("/subscriptions/items")
            .and_then(Value::as_array)
            .and_then(|items| {
                items.iter().find(|item| {
                    item.get("id")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        == Some(follow_id)
                })
            })
        {
            if let Some(spec) = subscription_anchor_spec(subscription, follow_id, today) {
                return spec;
            }
        }
    }

    // 3) 策略 billingCycleStartDay（1..=28）；4) 回落 1。
    let policy_day = policy
        .pointer("/forecast/billingCycleStartDay")
        .and_then(Value::as_u64)
        .filter(|day| (1..=28).contains(day))
        .unwrap_or(1);
    CycleAnchorSpec::billing_day(policy_day as u32)
}

/// 从订阅条目解析锚点（第六轮 §4）；订阅被禁用 / 缺合法锚点时返回 `None`（调用方回落策略日）。
///
/// 优先级：
/// 1. `enabled != false`（缺省 true）；
/// 2. 有效 `anchorDate`（合法日历日且 `<= today`）：按 `billingCycle` 走序列
///    （monthly=1 月 / quarterly=3 月 / yearly=12 月 / custom=cycleDays 天，custom 需合法 1..=366）；
/// 3. 无有效 anchorDate：yearly 用 startDate 月 + renewDay（缺省 startDate 日）；
///    monthly / quarterly（退化 monthly）用 renewDay 1..=31；custom 无 anchorDate 直接回落。
fn subscription_anchor_spec(
    subscription: &Value,
    subscription_id: &str,
    today: chrono::NaiveDate,
) -> Option<CycleAnchorSpec> {
    // enabled 缺省视为 true；仅显式 `false` 才禁用。
    let enabled = subscription
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if !enabled {
        return None;
    }

    let renew_day = subscription
        .get("renewDay")
        .and_then(Value::as_u64)
        .filter(|day| (1..=31).contains(day))
        .map(|day| day as u32);

    let billing_cycle = subscription
        .get("billingCycle")
        .and_then(Value::as_str)
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "monthly".to_string());

    // 有效 anchorDate：合法日历日且不晚于今天（未来日期视为无效，回落旧规则）。
    let anchor_date = subscription
        .get("anchorDate")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|raw| !raw.is_empty())
        .and_then(|raw| chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok())
        .filter(|date| *date <= today);

    if let Some(date) = anchor_date {
        return match billing_cycle.as_str() {
            "monthly" => Some(CycleAnchorSpec::subscription_sequence(
                date,
                Some(1),
                None,
                subscription_id.to_string(),
            )),
            "quarterly" => Some(CycleAnchorSpec::subscription_sequence(
                date,
                Some(3),
                None,
                subscription_id.to_string(),
            )),
            "yearly" => Some(CycleAnchorSpec::subscription_sequence(
                date,
                Some(12),
                None,
                subscription_id.to_string(),
            )),
            "custom" => {
                let cycle_days = subscription
                    .get("cycleDays")
                    .and_then(Value::as_u64)
                    .filter(|days| (1..=366).contains(days))?;
                Some(CycleAnchorSpec::subscription_sequence(
                    date,
                    None,
                    Some(cycle_days as u32),
                    subscription_id.to_string(),
                ))
            }
            // 非法 billingCycle 已在 normalize 剔除；防御性按 monthly。
            _ => Some(CycleAnchorSpec::subscription_sequence(
                date,
                Some(1),
                None,
                subscription_id.to_string(),
            )),
        };
    }

    // 无有效 anchorDate：沿用第五轮旧规则。
    let start_date = subscription
        .get("startDate")
        .and_then(Value::as_str)
        .and_then(|raw| chrono::NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d").ok());

    if billing_cycle == "yearly" {
        if let Some(start) = start_date {
            // yearly 周年：月 = startDate 月；日 = 合法 renewDay，缺省用 startDate 的日。
            let day = renew_day.unwrap_or(start.day());
            return Some(CycleAnchorSpec::subscription(
                day,
                true,
                Some(start.month()),
                subscription_id.to_string(),
            ));
        }
        // yearly 缺 startDate → 退化 monthly（仍需合法 renewDay）。
    }

    // custom 无有效 anchorDate / cycleDays：无法按天序列，回落策略日（不输出 subscriptionId）。
    if billing_cycle == "custom" {
        return None;
    }

    // monthly，以及 quarterly 无 anchorDate 时退化为 monthly（周期=1 月，报告注明）。
    let day = renew_day?;
    Some(CycleAnchorSpec::subscription(
        day,
        false,
        None,
        subscription_id.to_string(),
    ))
}

/// 存储入口：读 `records.json` 快照后按本机时区计算。
///
/// 锚点来源（第五轮契约 §2）：payload 显式合法 `billingCycleStartDay` /
/// `billing_cycle_start_day` 优先，否则 `forecast.followSubscriptionId` 命中订阅，
/// 否则读 `v4_policies.forecast.billingCycleStartDay`，均非法回落 1（自然月）。
/// 命令名 / 路由不变；`payload.days` 仍为前向兼容保留参数。
pub(crate) fn build_forecast(store: &UsageStore, payload: Value) -> Result<Value, String> {
    let snapshot = store.load_records_arc();
    let policy = crate::modules::v4_policies::load_v4_policies();
    let today = chrono::Local::now().date_naive();
    let spec = resolve_anchor_spec(&policy, &payload, today);
    Ok(forecast_from_records_with_anchor(
        &snapshot.records,
        chrono::Local::now(),
        &spec,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// 第六轮 §4：固定参考日期（时区可控的纯函数测试统一用它）。
    fn test_today() -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap()
    }

    fn record(created_at_ms: i64, cost: f64) -> UsageRecord {
        UsageRecord {
            request_id: String::new(),
            provider_id: "p".into(),
            provider_name: "P".into(),
            app_type: String::new(),
            model: "m".into(),
            request_model: None,
            pricing_model: None,
            input_tokens: 0,
            fresh_input_tokens: None,
            input_token_semantics: None,
            output_tokens: 0,
            cache_read_tokens: 0,
            cache_creation_tokens: 0,
            input_cost_usd: 0.0,
            output_cost_usd: 0.0,
            cache_read_cost_usd: 0.0,
            cache_creation_cost_usd: 0.0,
            cost_multiplier: 1.0,
            pricing_tier: None,
            total_cost_usd: cost,
            latency_ms: None,
            status_code: 200,
            error_message: None,
            created_at: created_at_ms,
            data_source: String::new(),
        }
    }

    #[test]
    fn forecast_uses_calendar_month_and_linear_projection() {
        // 固定偏移 -08:00 的 2026-12-20 12:00，避免测试机时区影响。
        let now = chrono::FixedOffset::west_opt(8 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 12, 20, 12, 0, 0)
            .single()
            .unwrap();
        let ms = |day: u32| {
            chrono::FixedOffset::west_opt(8 * 3600)
                .unwrap()
                .with_ymd_and_hms(2026, 12, day, 12, 0, 0)
                .single()
                .unwrap()
                .timestamp_millis()
        };
        let records = vec![record(ms(1), 6.0), record(ms(15), 4.0), record(ms(25), 99.0)];
        let value = forecast_from_records(&records, now);
        assert_eq!(value["monthToDateUsd"], "10.000000");
        assert_eq!(value["elapsedDays"], 20);
        assert_eq!(value["daysInMonth"], 31);
        assert_eq!(value["remainingDays"], 11);
        assert_eq!(value["dailyAvgUsd"], "0.500000");
        // 10 + 0.5 * 11 = 15.5
        assert_eq!(value["forecastUsd"], "15.500000");
        assert_eq!(value["basis"], "本月已用 ÷ 已过天数 × 当月天数");
    }

    #[test]
    fn forecast_empty_records_are_zero_not_null() {
        let now = chrono::Local::now();
        let value = forecast_from_records(&[], now);
        assert_eq!(value["monthToDateUsd"], "0.000000");
        assert_eq!(value["forecastUsd"], "0.000000");
        assert!(value["elapsedDays"].as_u64().unwrap() >= 1);
    }

    fn fixed_now(y: i32, m: u32, d: u32, h: u32) -> chrono::DateTime<chrono::FixedOffset> {
        chrono::FixedOffset::west_opt(8 * 3600)
            .unwrap()
            .with_ymd_and_hms(y, m, d, h, 0, 0)
            .single()
            .unwrap()
    }

    #[test]
    fn forecast_cycle_one_matches_wrapper_and_appends_cycle_fields() {
        let now = fixed_now(2026, 12, 20, 12);
        let via_wrapper = forecast_from_records(&[], now);
        let via_cycle = forecast_from_records_with_cycle(&[], now, 1);
        assert_eq!(via_wrapper, via_cycle, "旧 wrapper 必须与 cycle=1 完全一致");
        assert_eq!(via_cycle["billingCycleStartDay"], 1);
        assert_eq!(via_cycle["cycleStart"], "2026-12-01");
        assert_eq!(via_cycle["cycleEnd"], "2026-12-31");
        assert_eq!(via_cycle["cycleTotalDays"], 31);
        assert_eq!(via_cycle["monthStart"], "2026-12-01");
        assert_eq!(via_cycle["elapsedDays"], 20);
        assert_eq!(via_cycle["daysInMonth"], 31);
        assert_eq!(via_cycle["remainingDays"], 11);
        assert_eq!(via_cycle["basis"], "本月已用 ÷ 已过天数 × 当月天数");
        assert_eq!(via_cycle["anchorSource"], "billingCycleStartDay");
        assert!(via_cycle.get("subscriptionId").is_none());
    }

    #[test]
    fn forecast_cycle_15_december_window_elapsed_6_total_31() {
        let now = fixed_now(2026, 12, 20, 12);
        let tz = chrono::FixedOffset::west_opt(8 * 3600).unwrap();
        let ms = |y: i32, m: u32, d: u32, h: u32| {
            tz.with_ymd_and_hms(y, m, d, h, 0, 0)
                .single()
                .unwrap()
                .timestamp_millis()
        };
        // 12-01 落在窗口外（< 12-15 00:00）；12-15 12:00 与 12-18 12:00 落在窗口内。
        let records = vec![
            record(ms(2026, 12, 1, 12), 6.0),
            record(ms(2026, 12, 15, 12), 4.0),
            record(ms(2026, 12, 18, 12), 99.0),
        ];
        let value = forecast_from_records_with_cycle(&records, now, 15);
        assert_eq!(value["billingCycleStartDay"], 15);
        assert_eq!(value["cycleStart"], "2026-12-15");
        assert_eq!(value["cycleEnd"], "2027-01-14");
        assert_eq!(value["cycleTotalDays"], 31);
        assert_eq!(value["elapsedDays"], 6);
        assert_eq!(value["remainingDays"], 25);
        assert_eq!(value["monthToDateUsd"], "103.000000");
        assert_eq!(value["dailyAvgUsd"], "17.166667");
        assert_eq!(value["forecastUsd"], "532.166667");
        assert_eq!(value["basis"], "账期已用 ÷ 账期已过天数 × 账期总天数");
        // 旧字段保留：monthStart 仍是当前自然月 1 日，daysInMonth 仍是 12 月 31 天。
        assert_eq!(value["monthStart"], "2026-12-01");
        assert_eq!(value["daysInMonth"], 31);
        assert_eq!(value["asOf"], "2026-12-20");
    }

    #[test]
    fn forecast_cycle_28_cross_year_january_window() {
        // now=2027-01-03，startDay=28（day < 28）→ 账期 2026-12-28 ～ 2027-01-27。
        let now = fixed_now(2027, 1, 3, 12);
        let value = forecast_from_records_with_cycle(&[], now, 28);
        assert_eq!(value["cycleStart"], "2026-12-28");
        assert_eq!(value["cycleEnd"], "2027-01-27");
        assert_eq!(value["cycleTotalDays"], 31);
        assert_eq!(value["elapsedDays"], 7);
        assert_eq!(value["remainingDays"], 24);
        assert_eq!(value["billingCycleStartDay"], 28);
    }

    #[test]
    fn forecast_cycle_15_at_december_end_crosses_into_january() {
        // 12 月跨年 startDay=15：now=2026-12-31 → 账期 2026-12-15 ～ 2027-01-14。
        let now = fixed_now(2026, 12, 31, 12);
        let value = forecast_from_records_with_cycle(&[], now, 15);
        assert_eq!(value["cycleStart"], "2026-12-15");
        assert_eq!(value["cycleEnd"], "2027-01-14");
        assert_eq!(value["cycleTotalDays"], 31);
        assert_eq!(value["elapsedDays"], 17);
        assert_eq!(value["remainingDays"], 14);
    }

    #[test]
    fn forecast_invalid_cycle_day_falls_back_to_natural_month() {
        let now = fixed_now(2026, 12, 20, 12);
        for bad in [0u32, 29u32, 99u32] {
            let value = forecast_from_records_with_cycle(&[], now, bad);
            assert_eq!(value["billingCycleStartDay"], 1, "非法 {bad} 必须回落 1");
            assert_eq!(value["cycleStart"], "2026-12-01");
            assert_eq!(value["cycleEnd"], "2026-12-31");
        }
    }

    #[test]
    fn forecast_cycle_window_boundary_inclusive_start_exclusive_day_before() {
        let tz = chrono::FixedOffset::west_opt(8 * 3600).unwrap();
        let now = fixed_now(2026, 12, 20, 12);
        let at_start = tz
            .with_ymd_and_hms(2026, 12, 15, 0, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let before_start = tz
            .with_ymd_and_hms(2026, 12, 14, 23, 59, 59)
            .single()
            .unwrap()
            .timestamp_millis();
        let records = vec![record(at_start, 7.0), record(before_start, 3.0)];
        let value = forecast_from_records_with_cycle(&records, now, 15);
        assert_eq!(
            value["monthToDateUsd"], "7.000000",
            "账期起点当天 00:00 计入，前一天 23:59:59 不计入"
        );
    }

    // ---- 第五轮契约 §2：订阅锚点解析与窗口 ----

    fn sub_item(
        id: &str,
        enabled: Option<bool>,
        renew_day: Option<Value>,
        billing_cycle: Option<&str>,
        start_date: Option<&str>,
    ) -> Value {
        let mut item = serde_json::Map::new();
        item.insert("id".to_string(), json!(id));
        if let Some(enabled) = enabled {
            item.insert("enabled".to_string(), json!(enabled));
        }
        if let Some(day) = renew_day {
            item.insert("renewDay".to_string(), day);
        }
        if let Some(billing) = billing_cycle {
            item.insert("billingCycle".to_string(), json!(billing));
        }
        if let Some(start) = start_date {
            item.insert("startDate".to_string(), json!(start));
        }
        Value::Object(item)
    }

    fn policy_with_subscriptions(forecast: Value, items: Vec<Value>) -> Value {
        json!({ "forecast": forecast, "subscriptions": { "items": items } })
    }

    #[test]
    fn resolve_anchor_payload_overrides_subscription_and_policy() {
        let sub = sub_item("sub-1", Some(true), Some(json!(15)), Some("monthly"), None);
        let policy = policy_with_subscriptions(
            json!({ "billingCycleStartDay": 20, "followSubscriptionId": "sub-1" }),
            vec![sub],
        );
        // payload 显式合法日最高优先（即使 followSubscriptionId 命中）。
        let spec = resolve_anchor_spec(&policy, &json!({ "billingCycleStartDay": 10 }), test_today());
        assert_eq!(spec.source, "billingCycleStartDay");
        assert_eq!(spec.day, 10);
        assert!(spec.subscription_id.is_none());

        // 无 payload → 订阅命中。
        let spec = resolve_anchor_spec(&policy, &json!({}), test_today());
        assert_eq!(spec.source, "subscription");
        assert_eq!(spec.subscription_id.as_deref(), Some("sub-1"));
        assert_eq!(spec.day, 15);
        assert!(!spec.yearly);

        // followSubscriptionId=null → 回落策略日。
        let policy_null = policy_with_subscriptions(
            json!({ "billingCycleStartDay": 20, "followSubscriptionId": null }),
            vec![sub_item("sub-1", Some(true), Some(json!(15)), None, None)],
        );
        let spec = resolve_anchor_spec(&policy_null, &json!({}), test_today());
        assert_eq!(spec.source, "billingCycleStartDay");
        assert_eq!(spec.day, 20);
        assert!(spec.subscription_id.is_none());
    }

    #[test]
    fn resolve_anchor_disabled_deleted_or_bad_renew_falls_back() {
        // 订阅 disabled。
        let disabled = sub_item("sub-1", Some(false), Some(json!(15)), None, None);
        let policy = policy_with_subscriptions(
            json!({ "billingCycleStartDay": 20, "followSubscriptionId": "sub-1" }),
            vec![disabled],
        );
        let spec = resolve_anchor_spec(&policy, &json!({}), test_today());
        assert_eq!(spec.source, "billingCycleStartDay");
        assert_eq!(spec.day, 20);

        // 订阅被删（items 空）。
        let policy_gone = policy_with_subscriptions(
            json!({ "billingCycleStartDay": 20, "followSubscriptionId": "gone" }),
            vec![],
        );
        assert_eq!(resolve_anchor_spec(&policy_gone, &json!({}), test_today()).day, 20);

        // renewDay 非法（32）→ 回落。
        let bad_renew = sub_item("sub-1", Some(true), Some(json!(32)), None, None);
        let policy_bad = policy_with_subscriptions(
            json!({ "billingCycleStartDay": 20, "followSubscriptionId": "sub-1" }),
            vec![bad_renew],
        );
        assert_eq!(resolve_anchor_spec(&policy_bad, &json!({}), test_today()).day, 20);

        // 策略日也非法 → 1。
        let policy_fallback = policy_with_subscriptions(
            json!({ "billingCycleStartDay": 99, "followSubscriptionId": "gone" }),
            vec![],
        );
        assert_eq!(resolve_anchor_spec(&policy_fallback, &json!({}), test_today()).day, 1);
    }

    #[test]
    fn resolve_anchor_yearly_uses_start_date_month_and_renew_day() {
        // yearly + startDate 2024-03-15 + renewDay 20 → 周年月 3、日 20。
        let sub = sub_item(
            "sub-y",
            Some(true),
            Some(json!(20)),
            Some("yearly"),
            Some("2024-03-15"),
        );
        let policy = policy_with_subscriptions(
            json!({ "followSubscriptionId": "sub-y" }),
            vec![sub],
        );
        let spec = resolve_anchor_spec(&policy, &json!({}), test_today());
        assert!(spec.yearly);
        assert_eq!(spec.anniversary_month, Some(3));
        assert_eq!(spec.day, 20);

        // yearly 缺 renewDay → 用 startDate 的日 15。
        let sub_no_renew = sub_item(
            "sub-y2",
            Some(true),
            None,
            Some("yearly"),
            Some("2024-03-15"),
        );
        let policy2 = policy_with_subscriptions(
            json!({ "followSubscriptionId": "sub-y2" }),
            vec![sub_no_renew],
        );
        let spec2 = resolve_anchor_spec(&policy2, &json!({}), test_today());
        assert!(spec2.yearly);
        assert_eq!(spec2.anniversary_month, Some(3));
        assert_eq!(spec2.day, 15);

        // yearly 缺 startDate → 退化为 monthly（仍需合法 renewDay）。
        let sub_no_start = sub_item(
            "sub-y3",
            Some(true),
            Some(json!(10)),
            Some("yearly"),
            None,
        );
        let policy3 = policy_with_subscriptions(
            json!({ "followSubscriptionId": "sub-y3" }),
            vec![sub_no_start],
        );
        let spec3 = resolve_anchor_spec(&policy3, &json!({}), test_today());
        assert!(!spec3.yearly);
        assert_eq!(spec3.day, 10);
    }

    #[test]
    fn forecast_subscription_anchor_renew_day_15_cross_month() {
        let now = fixed_now(2026, 12, 20, 12);
        let spec = CycleAnchorSpec::subscription(15, false, None, "sub-1".into());
        let value = forecast_from_records_with_anchor(&[], now, &spec);
        assert_eq!(value["anchorSource"], "subscription");
        assert_eq!(value["subscriptionId"], "sub-1");
        assert_eq!(value["billingCycleStartDay"], 15);
        assert_eq!(value["cycleStart"], "2026-12-15");
        assert_eq!(value["cycleEnd"], "2027-01-14");
        assert_eq!(value["cycleTotalDays"], 31);
        assert_eq!(value["elapsedDays"], 6);
    }

    #[test]
    fn forecast_subscription_anchor_renew_day_28_january() {
        let now = fixed_now(2027, 1, 3, 12);
        let spec = CycleAnchorSpec::subscription(28, false, None, "s".into());
        let value = forecast_from_records_with_anchor(&[], now, &spec);
        assert_eq!(value["cycleStart"], "2026-12-28");
        assert_eq!(value["cycleEnd"], "2027-01-27");
        assert_eq!(value["elapsedDays"], 7);
    }

    #[test]
    fn forecast_subscription_anchor_renew_day_31_clamps_february() {
        // 非闰年 2026：now=3/15，最近锚点为 2/28（31 clamp），下一锚点 3/31。
        let now = fixed_now(2026, 3, 15, 12);
        let spec = CycleAnchorSpec::subscription(31, false, None, "s".into());
        let value = forecast_from_records_with_anchor(&[], now, &spec);
        assert_eq!(value["cycleStart"], "2026-02-28", "非闰年 2 月 31 clamp 到 28");
        assert_eq!(value["cycleEnd"], "2026-03-30");

        // 闰年 2024：2/31 clamp 到 2/29。
        let now_leap = fixed_now(2024, 3, 15, 12);
        let value_leap = forecast_from_records_with_anchor(&[], now_leap, &spec);
        assert_eq!(value_leap["cycleStart"], "2024-02-29");
    }

    #[test]
    fn forecast_subscription_yearly_anniversary_anchor() {
        let now = fixed_now(2026, 12, 20, 12);
        let spec = CycleAnchorSpec::subscription(15, true, Some(3), "sub-y".into());
        let value = forecast_from_records_with_anchor(&[], now, &spec);
        assert_eq!(value["anchorSource"], "subscription");
        assert_eq!(value["subscriptionId"], "sub-y");
        assert_eq!(value["cycleStart"], "2026-03-15");
        assert_eq!(value["cycleEnd"], "2027-03-14");
        assert_eq!(value["cycleTotalDays"], 365);
        assert_eq!(value["billingCycleStartDay"], 15);
    }

    #[test]
    fn forecast_null_follow_id_matches_legacy_cycle_output() {
        let now = fixed_now(2026, 12, 20, 12);
        let policy = json!({
            "forecast": { "billingCycleStartDay": 1, "followSubscriptionId": null }
        });
        let spec = resolve_anchor_spec(&policy, &json!({}), test_today());
        assert_eq!(spec.source, "billingCycleStartDay");
        assert_eq!(spec.day, 1);
        let via_anchor = forecast_from_records_with_anchor(&[], now, &spec);
        let via_legacy = forecast_from_records_with_cycle(&[], now, 1);
        assert_eq!(via_anchor, via_legacy, "followSubscriptionId=null 必须与旧 monthly 输出一致");
        assert!(via_anchor.get("subscriptionId").is_none());
    }

    // ===== 第六轮 §4：anchorDate 序列（monthly / quarterly / yearly / custom）=====

    #[test]
    fn anchor_date_monthly_sequence_crosses_months() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 3, 20).unwrap();
        let policy = json!({
            "forecast": {"billingCycleStartDay": 20, "followSubscriptionId": "sub1"},
            "subscriptions": {"items": [{
                "id": "sub1", "enabled": true, "billingCycle": "monthly",
                "anchorDate": "2026-01-15"
            }]}
        });
        let spec = resolve_anchor_spec(&policy, &json!({}), today);
        assert_eq!(spec.source, "subscription");
        assert_eq!(spec.subscription_id.as_deref(), Some("sub1"));
        assert_eq!(spec.period_months, Some(1));
        let out = forecast_from_records_with_anchor(&[], fixed_now(2026, 3, 20, 12), &spec);
        assert_eq!(out["cycleStart"], "2026-03-15");
        assert_eq!(out["cycleEnd"], "2026-04-14");
        assert_eq!(out["cycleTotalDays"], 31);
        assert_eq!(out["billingCycleStartDay"], 15);
        assert_eq!(out["anchorSource"], "subscription");
        assert_eq!(out["subscriptionId"], "sub1");
    }

    #[test]
    fn anchor_date_quarterly_sequence_steps_three_months() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 6, 20).unwrap();
        let policy = json!({
            "forecast": {"billingCycleStartDay": 20, "followSubscriptionId": "sub1"},
            "subscriptions": {"items": [{
                "id": "sub1", "enabled": true, "billingCycle": "quarterly",
                "anchorDate": "2026-01-10"
            }]}
        });
        let spec = resolve_anchor_spec(&policy, &json!({}), today);
        assert_eq!(spec.period_months, Some(3));
        let out = forecast_from_records_with_anchor(&[], fixed_now(2026, 6, 20, 12), &spec);
        assert_eq!(out["cycleStart"], "2026-04-10");
        assert_eq!(out["cycleEnd"], "2026-07-09");
        assert_eq!(out["cycleTotalDays"], 91);
        assert_eq!(out["billingCycleStartDay"], 10);
    }

    #[test]
    fn anchor_date_yearly_sequence_clamps_feb29_to_non_leap() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        let policy = json!({
            "forecast": {"billingCycleStartDay": 20, "followSubscriptionId": "sub1"},
            "subscriptions": {"items": [{
                "id": "sub1", "enabled": true, "billingCycle": "yearly",
                "anchorDate": "2024-02-29"
            }]}
        });
        let spec = resolve_anchor_spec(&policy, &json!({}), today);
        assert_eq!(spec.period_months, Some(12));
        let out = forecast_from_records_with_anchor(&[], fixed_now(2026, 3, 1, 12), &spec);
        // 2024-02-29 → 2025-02-28 → 2026-02-28（非闰 clamp），下一锚点 2027-02-28。
        assert_eq!(out["cycleStart"], "2026-02-28");
        assert_eq!(out["cycleEnd"], "2027-02-27");
        assert_eq!(out["billingCycleStartDay"], 28);
    }

    #[test]
    fn anchor_date_custom_days_sequence() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 1, 25).unwrap();
        let policy = json!({
            "forecast": {"billingCycleStartDay": 20, "followSubscriptionId": "sub1"},
            "subscriptions": {"items": [{
                "id": "sub1", "enabled": true, "billingCycle": "custom",
                "anchorDate": "2026-01-01", "cycleDays": 10
            }]}
        });
        let spec = resolve_anchor_spec(&policy, &json!({}), today);
        assert_eq!(spec.custom_days, Some(10));
        let out = forecast_from_records_with_anchor(&[], fixed_now(2026, 1, 25, 12), &spec);
        assert_eq!(out["cycleStart"], "2026-01-21");
        assert_eq!(out["cycleEnd"], "2026-01-30");
        assert_eq!(out["cycleTotalDays"], 10);
        assert_eq!(out["billingCycleStartDay"], 21);
    }

    #[test]
    fn future_anchor_date_falls_back_to_renew_day() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let policy = json!({
            "forecast": {"billingCycleStartDay": 20, "followSubscriptionId": "sub1"},
            "subscriptions": {"items": [{
                "id": "sub1", "enabled": true, "billingCycle": "monthly",
                "anchorDate": "2099-01-01", "renewDay": 15
            }]}
        });
        let spec = resolve_anchor_spec(&policy, &json!({}), today);
        assert!(spec.anchor_date.is_none(), "未来 anchorDate 必须视为无效");
        assert_eq!(spec.day, 15);
        assert_eq!(spec.source, "subscription");
        assert_eq!(spec.subscription_id.as_deref(), Some("sub1"));
    }

    #[test]
    fn custom_without_anchor_date_falls_back_to_policy_day() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let policy = json!({
            "forecast": {"billingCycleStartDay": 20, "followSubscriptionId": "sub1"},
            "subscriptions": {"items": [{
                "id": "sub1", "enabled": true, "billingCycle": "custom",
                "cycleDays": 10, "renewDay": 15
            }]}
        });
        let spec = resolve_anchor_spec(&policy, &json!({}), today);
        assert_eq!(spec.source, "billingCycleStartDay");
        assert!(spec.subscription_id.is_none());
        assert_eq!(spec.day, 20);
    }

    #[test]
    fn payload_explicit_day_beats_anchor_date_subscription() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 3, 20).unwrap();
        let policy = json!({
            "forecast": {"billingCycleStartDay": 20, "followSubscriptionId": "sub1"},
            "subscriptions": {"items": [{
                "id": "sub1", "enabled": true, "billingCycle": "monthly",
                "anchorDate": "2026-01-15"
            }]}
        });
        let spec = resolve_anchor_spec(&policy, &json!({ "billingCycleStartDay": 10 }), today);
        assert_eq!(spec.source, "billingCycleStartDay");
        assert!(spec.subscription_id.is_none());
        assert!(spec.anchor_date.is_none());
        assert_eq!(spec.day, 10);
    }

    #[test]
    fn quarterly_without_anchor_date_degrades_to_monthly_renew_day() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let policy = json!({
            "forecast": {"billingCycleStartDay": 20, "followSubscriptionId": "sub1"},
            "subscriptions": {"items": [{
                "id": "sub1", "enabled": true, "billingCycle": "quarterly", "renewDay": 15
            }]}
        });
        let spec = resolve_anchor_spec(&policy, &json!({}), today);
        assert_eq!(spec.day, 15);
        assert!(!spec.yearly);
        assert!(spec.anchor_date.is_none());
        assert!(spec.period_months.is_none());
        assert_eq!(spec.source, "subscription");
    }
}
