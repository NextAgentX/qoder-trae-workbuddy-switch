//! 美元成本核算与 Key 预算 / 并发闸（方向 C4）。
//!
//! ## 口径
//!
//! - 价格表内置一份保守默认值（`input_per_mtok` / `output_per_mtok` /
//!   `cached_per_mtok`，单位：美元 / 百万 token），不联网比价；用户可在自己的
//!   配置里覆写，未收录的模型**不臆造价格**（成本按 0 计，避免假账）。
//! - 双账本：`$` 成本与既有积分 / token 账本并行，互不污染。
//! - 预算判定：日预算、月预算、并发上限三条闸；超限返回 [`BudgetReason`]，
//!   对外错误码 `err.key.budget_exceeded`（见 `error_code::ErrorCode::KeyBudgetExceeded`）。
//!
//! ## 红线
//!
//! 本模块只做纯判定与成本估算，不读凭据、不写诊断文本；任何出站文本仍走
//! `backup::{CREDENTIAL_KEYS, contains_credential_key}` 剥除口径。

use serde::{Deserialize, Serialize};

/// 单模型价格条目（美元 / 百万 token）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceEntry {
    /// 模型名（命名空间内裸名）。
    pub model: String,
    /// 输入价（美元 / 百万 token）。
    pub input_per_mtok: f64,
    /// 输出价（美元 / 百万 token）。
    pub output_per_mtok: f64,
    /// 命中前缀缓存的输入价（美元 / 百万 token）；无缓存价时与输入价同值。
    #[serde(default)]
    pub cached_per_mtok: f64,
    /// 是否免费 / 零倍率。
    #[serde(default)]
    pub free: bool,
    /// 上下文窗口（token）；未知为 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    /// 价格来源标注（如 `builtin` / `user`），目录变更可视。
    #[serde(default)]
    pub source: String,
}

impl PriceEntry {
    /// 单次调用成本（美元）。
    pub fn cost_usd(&self, input: u64, output: u64, cached: u64) -> f64 {
        if self.free {
            return 0.0;
        }
        let cached = cached.min(input);
        let uncached = input.saturating_sub(cached);
        let per_m = |tokens: u64, price: f64| (tokens as f64) * price / 1_000_000.0;
        per_m(uncached, self.input_per_mtok)
            + per_m(cached, self.cached_per_mtok)
            + per_m(output, self.output_per_mtok)
    }
}

/// 内置默认价格表（保守值；未收录模型成本按 0 计，不臆造）。
pub fn builtin_price_table() -> Vec<PriceEntry> {
    vec![
        PriceEntry {
            model: "glm-5.2".to_string(),
            input_per_mtok: 0.0,
            output_per_mtok: 0.0,
            cached_per_mtok: 0.0,
            free: true,
            context_window: Some(128_000),
            source: "builtin".to_string(),
        },
        PriceEntry {
            model: "deepseek-v4-pro".to_string(),
            input_per_mtok: 0.0,
            output_per_mtok: 0.0,
            cached_per_mtok: 0.0,
            free: true,
            context_window: Some(128_000),
            source: "builtin".to_string(),
        },
    ]
}

/// 价格表：内置 + 用户覆写（同名用户条目优先）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceTable {
    #[serde(default)]
    entries: Vec<PriceEntry>,
}

impl Default for PriceTable {
    fn default() -> Self {
        Self {
            entries: builtin_price_table(),
        }
    }
}

impl PriceTable {
    /// 用给定条目构造（用户覆写表；同名条目覆盖内置）。
    pub fn new(entries: Vec<PriceEntry>) -> Self {
        let mut table = Self::default();
        for entry in entries {
            if let Some(existing) = table.entries.iter_mut().find(|e| e.model == entry.model) {
                *existing = entry;
            } else {
                table.entries.push(entry);
            }
        }
        table
    }

    /// 全部条目（只读）。
    pub fn entries(&self) -> &[PriceEntry] {
        &self.entries
    }

    /// 查价格；未收录返回 `None`（调用方按 0 成本处理，不臆造价格）。
    pub fn price(&self, model: &str) -> Option<&PriceEntry> {
        self.entries.iter().find(|e| e.model == model)
    }

    /// 估算单次调用成本（美元）；未收录模型返回 0.0。
    pub fn cost_usd(&self, model: &str, input: u64, output: u64, cached: u64) -> f64 {
        self.price(model)
            .map(|entry| entry.cost_usd(input, output, cached))
            .unwrap_or(0.0)
    }
}

/// 预算 / 并发闸的超限原因（机器可读，对外映射 `err.key.budget_exceeded`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BudgetReason {
    /// 超出日美元预算。
    DailyBudget,
    /// 超出月美元预算。
    MonthlyBudget,
    /// 超出并发上限。
    Concurrency,
}

impl BudgetReason {
    /// 协议标识（跨版本稳定）。
    pub fn as_str(self) -> &'static str {
        match self {
            BudgetReason::DailyBudget => "daily_budget",
            BudgetReason::MonthlyBudget => "monthly_budget",
            BudgetReason::Concurrency => "concurrency",
        }
    }

    /// 从协议标识还原；未知返回 `None`。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "daily_budget" => Some(BudgetReason::DailyBudget),
            "monthly_budget" => Some(BudgetReason::MonthlyBudget),
            "concurrency" => Some(BudgetReason::Concurrency),
            _ => None,
        }
    }
}

/// Key 预算策略：三条闸均可单独关闭（`None` = 不限）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetPolicy {
    /// 日美元预算（`None` = 不限）。
    #[serde(default)]
    pub daily_usd: Option<f64>,
    /// 月美元预算（`None` = 不限）。
    #[serde(default)]
    pub monthly_usd: Option<f64>,
    /// 并发上限（`None` = 不限）。
    #[serde(default)]
    pub max_concurrency: Option<u32>,
}

impl Default for BudgetPolicy {
    fn default() -> Self {
        // 默认保守：不设预算 / 并发闸（沿用既有行为，新开关默认关）。
        Self {
            daily_usd: None,
            monthly_usd: None,
            max_concurrency: None,
        }
    }
}

/// 某把 Key 的预算 / 并发运行水位。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetTracker {
    /// 本周期已花美元（日账）。
    #[serde(default)]
    pub spent_daily_usd: f64,
    /// 本周期已花美元（月账）。
    #[serde(default)]
    pub spent_monthly_usd: f64,
    /// 当前在途请求数。
    #[serde(default)]
    pub in_flight: u32,
}

/// 预算判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetVerdict {
    /// 通过，可放行。
    Ok,
    /// 被某条闸拦下。
    Exceeded(BudgetReason),
}

impl BudgetTracker {
    /// 按策略判定当前是否可放行（不改动水位）。
    pub fn check(&self, policy: &BudgetPolicy) -> BudgetVerdict {
        if let Some(limit) = policy.max_concurrency {
            if self.in_flight >= limit {
                return BudgetVerdict::Exceeded(BudgetReason::Concurrency);
            }
        }
        if let Some(limit) = policy.daily_usd {
            if self.spent_daily_usd >= limit {
                return BudgetVerdict::Exceeded(BudgetReason::DailyBudget);
            }
        }
        if let Some(limit) = policy.monthly_usd {
            if self.spent_monthly_usd >= limit {
                return BudgetVerdict::Exceeded(BudgetReason::MonthlyBudget);
            }
        }
        BudgetVerdict::Ok
    }

    /// 记录一笔成本（日账 + 月账同时累加）。
    pub fn record_cost(&mut self, usd: f64) {
        let usd = usd.max(0.0);
        self.spent_daily_usd += usd;
        self.spent_monthly_usd += usd;
    }

    /// 周期切换：日账 / 月账按调用方传入的新水位归零（懒判定，不用定时器）。
    pub fn reset_period(&mut self, monthly: bool) {
        self.spent_daily_usd = 0.0;
        if monthly {
            self.spent_monthly_usd = 0.0;
        }
    }

    /// 在途 +1（放行后调用）。
    pub fn acquire(&mut self) {
        self.in_flight = self.in_flight.saturating_add(1);
    }

    /// 在途 -1（请求结束调用）。
    pub fn release(&mut self) {
        self.in_flight = self.in_flight.saturating_sub(1);
    }

    /// 剩余日预算（美元；不限为 `None`）。
    pub fn remaining_daily(&self, policy: &BudgetPolicy) -> Option<f64> {
        policy
            .daily_usd
            .map(|limit| (limit - self.spent_daily_usd).max(0.0))
    }

    /// 剩余月预算（美元；不限为 `None`）。
    pub fn remaining_monthly(&self, policy: &BudgetPolicy) -> Option<f64> {
        policy
            .monthly_usd
            .map(|limit| (limit - self.spent_monthly_usd).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cost_uses_input_output_cached_prices() {
        let entry = PriceEntry {
            model: "m".to_string(),
            input_per_mtok: 2.0,
            output_per_mtok: 8.0,
            cached_per_mtok: 0.5,
            free: false,
            context_window: None,
            source: "builtin".to_string(),
        };
        // 1000 输入（其中 200 命中缓存）+ 500 输出。
        let usd = entry.cost_usd(1000, 500, 200);
        let expected =
            800.0 * 2.0 / 1_000_000.0 + 200.0 * 0.5 / 1_000_000.0 + 500.0 * 8.0 / 1_000_000.0;
        assert!((usd - expected).abs() < 1e-12);
    }

    #[test]
    fn free_entry_costs_zero() {
        let entry = PriceEntry {
            model: "f".to_string(),
            input_per_mtok: 9.0,
            output_per_mtok: 9.0,
            cached_per_mtok: 9.0,
            free: true,
            context_window: None,
            source: "builtin".to_string(),
        };
        assert_eq!(entry.cost_usd(10_000_000, 10_000_000, 10_000_000), 0.0);
    }

    #[test]
    fn unknown_model_costs_zero_not_fabricated() {
        let table = PriceTable::default();
        assert!(table.price("does-not-exist").is_none());
        assert_eq!(table.cost_usd("does-not-exist", 1000, 1000, 0), 0.0);
    }

    #[test]
    fn user_entry_overrides_builtin_same_model() {
        let table = PriceTable::new(vec![PriceEntry {
            model: "glm-5.2".to_string(),
            input_per_mtok: 1.5,
            output_per_mtok: 6.0,
            cached_per_mtok: 0.3,
            free: false,
            context_window: Some(256_000),
            source: "user".to_string(),
        }]);
        let entry = table.price("glm-5.2").unwrap();
        assert_eq!(entry.source, "user");
        assert!(!entry.free);
    }

    #[test]
    fn within_budget_passes() {
        let policy = BudgetPolicy {
            daily_usd: Some(10.0),
            monthly_usd: Some(200.0),
            max_concurrency: Some(4),
        };
        let mut tracker = BudgetTracker {
            spent_daily_usd: 3.0,
            spent_monthly_usd: 40.0,
            in_flight: 2,
        };
        assert_eq!(tracker.check(&policy), BudgetVerdict::Ok);
        assert_eq!(tracker.remaining_daily(&policy), Some(7.0));
        assert_eq!(tracker.remaining_monthly(&policy), Some(160.0));
        tracker.record_cost(1.0);
        assert_eq!(tracker.spent_daily_usd, 4.0);
        assert_eq!(tracker.spent_monthly_usd, 41.0);
    }

    #[test]
    fn daily_budget_exceeded_is_detected() {
        let policy = BudgetPolicy {
            daily_usd: Some(5.0),
            monthly_usd: None,
            max_concurrency: None,
        };
        let tracker = BudgetTracker {
            spent_daily_usd: 5.0,
            spent_monthly_usd: 1.0,
            in_flight: 0,
        };
        assert_eq!(
            tracker.check(&policy),
            BudgetVerdict::Exceeded(BudgetReason::DailyBudget)
        );
    }

    #[test]
    fn monthly_budget_exceeded_is_detected() {
        let policy = BudgetPolicy {
            daily_usd: None,
            monthly_usd: Some(100.0),
            max_concurrency: None,
        };
        let tracker = BudgetTracker {
            spent_daily_usd: 99.0,
            spent_monthly_usd: 100.0,
            in_flight: 0,
        };
        assert_eq!(
            tracker.check(&policy),
            BudgetVerdict::Exceeded(BudgetReason::MonthlyBudget)
        );
    }

    #[test]
    fn concurrency_limit_exceeded_is_detected() {
        let policy = BudgetPolicy {
            daily_usd: None,
            monthly_usd: None,
            max_concurrency: Some(3),
        };
        let tracker = BudgetTracker {
            spent_daily_usd: 0.0,
            spent_monthly_usd: 0.0,
            in_flight: 3,
        };
        assert_eq!(
            tracker.check(&policy),
            BudgetVerdict::Exceeded(BudgetReason::Concurrency)
        );
    }

    #[test]
    fn unlimited_policy_never_blocks() {
        let policy = BudgetPolicy::default();
        let tracker = BudgetTracker {
            spent_daily_usd: f64::MAX,
            spent_monthly_usd: f64::MAX,
            in_flight: u32::MAX,
        };
        assert_eq!(tracker.check(&policy), BudgetVerdict::Ok);
        assert!(tracker.remaining_daily(&policy).is_none());
        assert!(tracker.remaining_monthly(&policy).is_none());
    }

    #[test]
    fn acquire_release_track_in_flight() {
        let mut tracker = BudgetTracker::default();
        tracker.acquire();
        tracker.acquire();
        assert_eq!(tracker.in_flight, 2);
        tracker.release();
        assert_eq!(tracker.in_flight, 1);
        tracker.release();
        tracker.release();
        assert_eq!(tracker.in_flight, 0, "release 不允许降到负数");
    }

    #[test]
    fn budget_reason_round_trips() {
        for reason in [
            BudgetReason::DailyBudget,
            BudgetReason::MonthlyBudget,
            BudgetReason::Concurrency,
        ] {
            assert_eq!(BudgetReason::parse(reason.as_str()), Some(reason));
        }
        assert!(BudgetReason::parse("nope").is_none());
    }
}
