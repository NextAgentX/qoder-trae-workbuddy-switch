//! DeepSeek 峰谷计价（对齐 cc-switch `proxy/usage/peak_pricing.rs`）。
//!
//! 官方高峰时段单价是空闲时段的两倍；价格表里每个模型只有一行，存的是高峰价（内置）
//! 或空闲价（如 `deepseek-flash` 的 1214 档 / models.dev 同步价）。[`adjust_prices`]
//! 认出表里是哪一档再换算，所以价格表本身不用改。
//!
//! 会话日志不记请求地址，[`resolve_session_schedule`] 按本仓供应商台账
//! （`store_dir()/providers.json`）的 base URL / 协议槽地址判断是否走已知分峰谷的
//! 供应商；`meta.peakPricing` 显式开关与 cc-switch 同义。未配置相关供应商时不分峰谷。

use chrono::{DateTime, Datelike, NaiveDate, Timelike, Utc, Weekday};

/// 峰谷从北京时间 2026-08-17 零点起生效，更早的请求（首次导入旧日志）不分时段。
const STARTED_AT: i64 = 1_786_896_000;

/// 仿射基准的模型族：只有 V4 起的 Flash / Pro 分时段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Flash,
    Pro,
}

/// 请求落在哪一档。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PeakTier {
    Peak,
    OffPeak,
}

impl PeakTier {
    /// 写进 `UsageRecord.pricing_tier` 的值（与 cc-switch `proxy_request_logs.pricing_tier` 同字面）。
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Peak => "peak",
            Self::OffPeak => "off_peak",
        }
    }

    pub(crate) fn parse(tier: Option<&str>) -> Option<Self> {
        match tier {
            Some("peak") => Some(Self::Peak),
            Some("off_peak") => Some(Self::OffPeak),
            _ => None,
        }
    }
}

/// 各家的高峰时段（UTC）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PeakSchedule {
    /// DeepSeek 官方：周一到周五 01:00–04:00、06:00–10:00，中国法定节假日除外。
    DeepSeek,
    /// 同样的两段，节假日照常算高峰。
    Weekdays,
    /// 同样的两段，周末也算。
    Daily,
    /// Ollama Cloud：周一到周五 12:00–18:00。
    Ollama,
}

/// 中国法定节假日里落在周一到周五的日子（官方全天按空闲价）。与 cc-switch 同一份表。
#[rustfmt::skip]
const HOLIDAYS: &[(i32, u32, u32)] = &[
    (2026, 9, 25),
    (2026, 10, 1), (2026, 10, 2), (2026, 10, 5), (2026, 10, 6), (2026, 10, 7),
    (2027, 1, 1),
    (2027, 2, 5), (2027, 2, 8), (2027, 2, 9), (2027, 2, 10), (2027, 2, 11), (2027, 2, 12),
    (2027, 4, 5),
    (2027, 5, 3), (2027, 5, 4), (2027, 5, 5),
    (2027, 6, 9),
    (2027, 9, 15),
    (2027, 10, 1), (2027, 10, 4), (2027, 10, 5), (2027, 10, 6), (2027, 10, 7),
];

/// 已知分峰谷的供应商（按地址认，域名含子域，可带路径前缀），最多 4 个地址组里取第一个命中。
/// 最后一列是没动过开关时是否默认打开（与 cc-switch `KNOWN_PROVIDERS` 保持一致）。
const KNOWN_PROVIDERS: &[(&str, PeakSchedule, bool)] = &[
    ("api.deepseek.com", PeakSchedule::DeepSeek, true),
    ("aliyuncs.com", PeakSchedule::DeepSeek, true),
    ("api.minimax.cn", PeakSchedule::DeepSeek, true),
    ("api.minimaxi.com", PeakSchedule::DeepSeek, true),
    ("api.minimax.io", PeakSchedule::DeepSeek, true),
    ("api.cline.bot", PeakSchedule::DeepSeek, true),
    ("ollama.com", PeakSchedule::Ollama, true),
    ("api.commandcode.ai", PeakSchedule::Weekdays, true),
    ("opencode.ai/zen/go", PeakSchedule::Weekdays, true),
    ("opencode.ai/inference/go", PeakSchedule::Weekdays, true),
    ("opencode.ai", PeakSchedule::Weekdays, false),
    ("aihubmix.com", PeakSchedule::Daily, false),
    ("teamorouter.com", PeakSchedule::Weekdays, false),
    ("volces.com", PeakSchedule::Weekdays, false),
    ("bytepluses.com", PeakSchedule::Weekdays, false),
    ("tencent.com", PeakSchedule::Weekdays, false),
    ("tencentmaas.com", PeakSchedule::Weekdays, false),
    ("tencentmaas.cn", PeakSchedule::Weekdays, false),
    ("tencentcloudmaas.com", PeakSchedule::Weekdays, false),
];

impl PeakSchedule {
    fn is_peak(self, at: DateTime<Utc>) -> bool {
        let hour = at.hour();
        let weekday = !matches!(at.weekday(), Weekday::Sat | Weekday::Sun);
        let window = (1..4).contains(&hour) || (6..10).contains(&hour);
        match self {
            Self::DeepSeek => window && weekday && !is_holiday(at.date_naive()),
            Self::Weekdays => window && weekday,
            Self::Daily => window,
            Self::Ollama => weekday && (12..18).contains(&hour),
        }
    }

    /// 请求在 `started_at`（Unix 秒）开始时算哪一档；峰谷生效之前是 `None`。
    fn tier_at(self, started_at: i64) -> Option<PeakTier> {
        if started_at < STARTED_AT {
            return None;
        }
        let at = DateTime::<Utc>::from_timestamp(started_at, 0)?;
        Some(if self.is_peak(at) {
            PeakTier::Peak
        } else {
            PeakTier::OffPeak
        })
    }
}

fn is_holiday(date: NaiveDate) -> bool {
    HOLIDAYS.contains(&(date.year(), date.month(), date.day()))
}

/// 有峰谷的只有 V4 起的 Flash 和 Pro；V3、R1 等旧模型各家都不分时段。
/// 写法兼容：`deepseek-flash`、`deepseek/deepseek-v4.1-flash`、`deepseek-v4-1-flash-261214`、
/// `global:deepseek-v4-pro`、`accounts/fireworks/models/deepseek-v4p1-flash`。
fn family(model: &str) -> Option<Family> {
    let model = model.to_ascii_lowercase();
    let rest = model.rsplit_once("deepseek-")?.1;
    let rest = match rest.strip_prefix("v4") {
        Some(rest) => [".1", "-1", "p1"]
            .iter()
            .find_map(|minor| rest.strip_prefix(minor))
            .unwrap_or(rest)
            .strip_prefix('-')?,
        None => rest,
    };
    let name = rest.split(['-', ':', '[', '@']).next()?;
    match name {
        "flash" => Some(Family::Flash),
        "pro" => Some(Family::Pro),
        _ => None,
    }
}

/// 该模型是否有峰谷时段。
pub(crate) fn has_peak_hours(model: &str) -> bool {
    family(model).is_some()
}

/// 官方高峰价：输入、输出、缓存读，美元 / 百万 token（与内置价表 `deepseek-flash` 对应
/// 档位一致的是空闲价）。用于判断表里存的是哪一档。
fn peak_rates(family: Family) -> [f64; 3] {
    match family {
        Family::Flash => [0.3, 1.2, 0.006],
        Family::Pro => [1.32, 3.96, 0.044],
    }
}

/// 把单价（input / output / cache_read / cache_write）换算到 `tier` 这一档。
/// 表价正好是官方高峰价 → 空闲减半；否则（同步来的空闲价、用户自己填的价）→ 高峰翻倍。
pub(crate) fn adjust_prices(prices: &mut [f64; 4], model: &str, tier: PeakTier) {
    let Some(family) = family(model) else {
        return;
    };
    let peak = peak_rates(family);
    let table_is_peak = (prices[0] - peak[0]).abs() < 1e-9
        && (prices[1] - peak[1]).abs() < 1e-9
        && (prices[2] - peak[2]).abs() < 1e-9;
    let factor = match (tier, table_is_peak) {
        (PeakTier::Peak, false) => 2.0,
        (PeakTier::OffPeak, true) => 0.5,
        _ => return,
    };
    for price in prices.iter_mut() {
        *price *= factor;
    }
}

/// 请求在 `started_at` 毫秒时按 `schedule` 算哪一档；模型不分峰谷 / 未配置分峰谷供应商时为 `None`。
pub(crate) fn tier(
    schedule: Option<PeakSchedule>,
    model: &str,
    created_at_ms: i64,
) -> Option<PeakTier> {
    family(model)?;
    schedule?.tier_at(created_at_ms.div_euclid(1000))
}

/// 按 URL 判断是否指向 `address`（域名含子域，可带路径前缀；`rest` 已剥离 `scheme://`）。
fn address_matches(url: &str, address: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let target = rest
        .split(|c: char| matches!(c, '?' | '#') || c.is_whitespace())
        .next()
        .unwrap_or_default();
    let (authority, path) = target.split_once('/').unwrap_or((target, ""));
    let (host, prefix) = address.split_once('/').unwrap_or((address, ""));
    let name = authority.split(':').next().unwrap_or_default();
    let same_host = name
        .strip_suffix(host)
        .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'));
    let same_path = prefix.is_empty()
        || path
            .strip_prefix(prefix)
            .is_some_and(|tail| tail.is_empty() || tail.starts_with('/'));
    same_host && same_path
}

/// 一个供应商记录按地址 / 显式开关解析出的时段；`None` = 不分峰谷。
fn schedule_of_record(record: &crate::modules::providers::ProviderRecord) -> Option<PeakSchedule> {
    let mut urls: Vec<&str> = vec![record.base_url.as_str()];
    if let Some(slots) = &record.slots {
        for slot in slots.values() {
            if let Some(url) = slot.base_url.as_deref() {
                urls.push(url);
            }
        }
    }
    let known = KNOWN_PROVIDERS
        .iter()
        .find(|(address, ..)| urls.iter().any(|url| address_matches(url, address)));
    let explicit = record.meta.as_ref().and_then(|meta| meta.peak_pricing);
    let on = explicit.unwrap_or_else(|| known.is_some_and(|(.., default_on)| *default_on));
    on.then(|| known.map_or(PeakSchedule::DeepSeek, |(_, schedule, _)| *schedule))
}

/// 从本仓供应商台账解析会话日志用的峰谷时段：
/// 命中的供应商都指向同一时段时采用；有冲突（或未配置）时不分峰谷（与 cc-switch
/// 「几家设置不一样就不猜」的 `agreed_schedule` 同向）。
pub(crate) fn resolve_session_schedule() -> Option<PeakSchedule> {
    let mut agreed: Option<PeakSchedule> = None;
    for record in crate::modules::providers::records_snapshot() {
        let Some(schedule) = schedule_of_record(&record) else {
            continue;
        };
        match agreed {
            None => agreed = Some(schedule),
            Some(prev) if prev != schedule => return None,
            _ => {}
        }
    }
    agreed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> i64 {
        DateTime::parse_from_rfc3339(text).unwrap().timestamp()
    }

    #[test]
    fn official_windows_skip_weekends_and_holidays() {
        for (time, expected) in [
            ("2026-12-21T08:59:59+08:00", Some(PeakTier::OffPeak)),
            ("2026-12-21T09:00:00+08:00", Some(PeakTier::Peak)),
            ("2026-12-21T11:59:59+08:00", Some(PeakTier::Peak)),
            ("2026-12-21T12:00:00+08:00", Some(PeakTier::OffPeak)),
            ("2026-12-21T14:00:00+08:00", Some(PeakTier::Peak)),
            ("2026-12-21T17:59:59+08:00", Some(PeakTier::Peak)),
            ("2026-12-21T18:00:00+08:00", Some(PeakTier::OffPeak)),
            ("2026-12-19T10:00:00+08:00", Some(PeakTier::OffPeak)),
            ("2026-10-01T10:00:00+08:00", Some(PeakTier::OffPeak)),
            ("2027-02-12T10:00:00+08:00", Some(PeakTier::OffPeak)),
            ("2027-02-15T10:00:00+08:00", Some(PeakTier::Peak)),
            ("2026-08-14T10:00:00+08:00", None),
            ("2026-08-17T10:00:00+08:00", Some(PeakTier::Peak)),
        ] {
            assert_eq!(
                PeakSchedule::DeepSeek.tier_at(at(time)),
                expected,
                "{time}"
            );
        }
    }

    #[test]
    fn only_v4_generation_models_have_peak_hours() {
        for model in [
            "deepseek-flash",
            "DeepSeek-V4-Flash",
            "deepseek/deepseek-v4.1-flash",
            "deepseek-v4-1-flash-261214",
            "deepseek-v4-flash-0731",
            "global:deepseek-v4.1-flash",
            "accounts/fireworks/models/deepseek-v4p1-flash",
        ] {
            assert_eq!(family(model), Some(Family::Flash), "{model}");
        }
        for model in ["deepseek-v4-pro", "deepseek-pro", "deepseek-v4-pro[1m]"] {
            assert_eq!(family(model), Some(Family::Pro), "{model}");
        }
        for model in [
            "deepseek-v3.2",
            "deepseek-r1",
            "deepseek-chat",
            "deepseek-v4",
            "deepseek-v5-flash",
            "gemini-3.5-flash",
            "gpt-6-pro",
        ] {
            assert_eq!(family(model), None, "{model}");
        }
    }

    #[test]
    fn table_price_is_read_as_whichever_rate_it_is() {
        let model = "deepseek-v4.1-flash";
        let peak = [0.3, 1.2, 0.006, 0.0];
        let off = [0.15, 0.6, 0.003, 0.0];
        for table in [peak, off] {
            let mut p = table;
            adjust_prices(&mut p, model, PeakTier::Peak);
            assert_eq!(p, peak);
            let mut p = table;
            adjust_prices(&mut p, model, PeakTier::OffPeak);
            assert_eq!(p, off);
        }
        // 用户自己填的价当作空闲价
        let mut custom = [1.0, 2.0, 0.1, 0.0];
        adjust_prices(&mut custom, model, PeakTier::Peak);
        assert_eq!(custom, [2.0, 4.0, 0.2, 0.0]);
        // 旧模型不分时段
        let mut old = [0.3, 1.2, 0.006, 0.0];
        adjust_prices(&mut old, "deepseek-v3.2", PeakTier::Peak);
        assert_eq!(old, [0.3, 1.2, 0.006, 0.0]);
    }

    #[test]
    fn known_provider_addresses_match_hosts_and_path_prefixes() {
        for (url, expected) in [
            ("https://api.deepseek.com/anthropic", Some((PeakSchedule::DeepSeek, true))),
            ("https://dashscope.aliyuncs.com/apps/anthropic", Some((PeakSchedule::DeepSeek, true))),
            ("https://api.minimax.io/anthropic", Some((PeakSchedule::DeepSeek, true))),
            ("https://api.cline.bot/api/v1", Some((PeakSchedule::DeepSeek, true))),
            ("https://ollama.com", Some((PeakSchedule::Ollama, true))),
            ("https://api.commandcode.ai/provider", Some((PeakSchedule::Weekdays, true))),
            ("https://opencode.ai/zen/go/v1", Some((PeakSchedule::Weekdays, true))),
            ("https://opencode.ai/inference/go/v1", Some((PeakSchedule::Weekdays, true))),
            ("https://opencode.ai/zen/v1", Some((PeakSchedule::Weekdays, false))),
            ("https://aihubmix.com/v1", Some((PeakSchedule::Daily, false))),
            ("https://relay.example/api.deepseek.com", None),
            ("https://notapi.deepseek.com.example", None),
        ] {
            let hit = KNOWN_PROVIDERS
                .iter()
                .find(|(address, ..)| address_matches(url, address));
            assert_eq!(
                hit.map(|(_, schedule, default_on)| (*schedule, *default_on)),
                expected,
                "{url}"
            );
        }
    }

    #[test]
    fn provider_record_schedule_uses_address_and_explicit_switch() {
        use crate::modules::providers::{ProviderMeta, ProviderRecord};
        let mut record = ProviderRecord::default();
        record.base_url = "https://api.deepseek.com/anthropic".into();
        assert_eq!(schedule_of_record(&record), Some(PeakSchedule::DeepSeek));
        record.meta = Some(ProviderMeta {
            peak_pricing: Some(false),
            ..Default::default()
        });
        assert_eq!(schedule_of_record(&record), None);

        let mut relay = ProviderRecord::default();
        relay.base_url = "https://relay.example/v1".into();
        assert_eq!(schedule_of_record(&relay), None);
        relay.meta = Some(ProviderMeta {
            peak_pricing: Some(true),
            ..Default::default()
        });
        assert_eq!(schedule_of_record(&relay), Some(PeakSchedule::DeepSeek));
    }

    #[test]
    fn tier_requires_schedule_and_peak_model() {
        let ms = at("2026-12-21T10:00:00+08:00") * 1000;
        assert_eq!(tier(None, "deepseek-flash", ms), None);
        assert_eq!(
            tier(Some(PeakSchedule::DeepSeek), "deepseek-flash", ms),
            Some(PeakTier::Peak)
        );
        assert_eq!(
            tier(Some(PeakSchedule::DeepSeek), "gpt-6.3-astra", ms),
            None
        );
        assert_eq!(tier(Some(PeakSchedule::DeepSeek), "deepseek-flash", 0), None);
    }
}
