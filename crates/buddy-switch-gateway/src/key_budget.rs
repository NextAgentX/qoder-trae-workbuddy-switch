//! 按 Key 持久化的预算水位（方向 C4）。
//!
//! 与纯内存的 [`buddy_switch_core::modules::pricing::BudgetTracker`] 不同，本模块把
//! 日账 / 月账美元花费与周期起点落盘到 `<home>/<scope>/key_budgets.json`：
//! - **原子写**：先写临时文件再 rename，损坏 / 缺失回落全 0（不臆造历史花费）。
//! - **跨周期自动重置**：读 / 记一笔时按本地日期比对周期起点，跨日重置日账、跨月
//!   重置月账（懒判定，不用定时器）。
//! - 在途并发数不持久化：进程重启后在途请求本就随进程结束，无需跨重启保留。
//!
//! 红线：本模块只记美元水位，不读凭据、不写诊断文本。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use buddy_switch_core::modules::config::{atomic_write, now_ms};
use buddy_switch_core::modules::pricing::{
    BudgetMetric, BudgetPolicy, BudgetVerdict, BudgetWindowKind, BudgetWindowLimit, BudgetWindowUsage,
};

/// 本地日期周期键（`%Y%m%d` 日 / `%Y%m` 月）。用本地时区：用户的「今日 / 本月」按
/// 其所在时区切，不按 UTC 切。
fn period_keys(now_ms: i64) -> (String, String) {
    let naive = chrono::DateTime::from_timestamp_millis(now_ms).unwrap_or_else(chrono::Utc::now);
    let local = naive.with_timezone(&chrono::Local);
    (
        local.format("%Y%m%d").to_string(),
        local.format("%Y%m").to_string(),
    )
}

/// 单把 Key 的持久化水位。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedBudget {
    /// 本周期已花美元（日账）。
    #[serde(default)]
    spent_daily_usd: f64,
    /// 本周期已花美元（月账）。
    #[serde(default)]
    spent_monthly_usd: f64,
    /// 累计已花美元（跨周期不清零；`spendCap` 封顶用）。
    #[serde(default)]
    spent_total_usd: f64,
    /// 当前在途请求数（**只在内存**，不跨重启持久化，见模块文档）。
    #[serde(skip)]
    in_flight: u32,
    /// 日账周期起点（`%Y%m%d`）。
    #[serde(default)]
    day_key: String,
    /// 月账周期起点（`%Y%m`）。
    #[serde(default)]
    month_key: String,
    /// P5 多窗口 / 账号窗口累计：`{window}:{metric}:{account|*}:{period}` → 值。
    /// 周期键随写入更新；旧周期键保留（按周期自然隔离，体量有界）。
    #[serde(default)]
    window_usage: HashMap<String, f64>,
}

impl PersistedBudget {
    /// 跨周期重置：跨日归零日账、跨月归零月账；周期起点随当前日期更新。
    fn roll_period(&mut self, day_key: &str, month_key: &str) {
        if self.day_key != day_key {
            self.spent_daily_usd = 0.0;
            self.day_key = day_key.to_string();
        }
        if self.month_key != month_key {
            self.spent_monthly_usd = 0.0;
            self.month_key = month_key.to_string();
        }
    }
}

/// Key 级金额封顶（P4 `keys[].caps.dailyAmount / monthlyAmount / spendCap` 的运行态视图）。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct KeySpendCaps {
    /// 日账金额封顶；`None` = 不限。
    pub daily_amount: Option<f64>,
    /// 月账金额封顶；`None` = 不限。
    pub monthly_amount: Option<f64>,
    /// 累计金额封顶；`None` = 不限。
    pub spend_cap: Option<f64>,
}

/// 落盘文件形状。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BudgetFile {
    #[serde(default)]
    keys: HashMap<String, PersistedBudget>,
}

/// 对外暴露的预算水位视图（供查询接口 / 前端展示）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BudgetSnapshot {
    /// 今日已花美元。
    pub spent_today: f64,
    /// 本月已花美元。
    pub spent_this_month: f64,
    /// 今日剩余美元；日预算不限为 `None`。
    pub remaining_daily: Option<f64>,
    /// 本月剩余美元；月预算不限为 `None`。
    pub remaining_monthly: Option<f64>,
    /// 日美元预算上限；不限为 `None`。
    pub daily_limit: Option<f64>,
    /// 月美元预算上限；不限为 `None`。
    pub monthly_limit: Option<f64>,
    /// 当前在途请求数。
    pub in_flight: u32,
    /// 今日美元已用百分比（0–100+；未设日预算为 `None`）。
    #[serde(default)]
    pub daily_used_pct: Option<f64>,
    /// 本月美元已用百分比（0–100+；未设月预算为 `None`）。
    #[serde(default)]
    pub monthly_used_pct: Option<f64>,
    /// P5 多窗口 / 账号窗口水位与已用百分比（由 `BudgetPolicy.windows` 驱动）。
    #[serde(default)]
    pub windows: Vec<BudgetWindowUsage>,
}

/// 百分比（0–100+；限额 <= 0 视为 0）。
fn used_pct(used: f64, limit: f64) -> f64 {
    if limit > 0.0 {
        (used / limit) * 100.0
    } else {
        0.0
    }
}

/// 窗口周期键：日 `%Y%m%d` / 周 `%G%V` / 月 `%Y%m` / 总账 `total`。
fn window_period(kind: BudgetWindowKind, now_ms: i64, day_key: &str, month_key: &str) -> String {
    match kind {
        BudgetWindowKind::Day => day_key.to_string(),
        BudgetWindowKind::Month => month_key.to_string(),
        BudgetWindowKind::Total => "total".to_string(),
        BudgetWindowKind::Week => {
            let naive =
                chrono::DateTime::from_timestamp_millis(now_ms).unwrap_or_else(chrono::Utc::now);
            naive.with_timezone(&chrono::Local).format("%G%V").to_string()
        }
    }
}

fn window_storage_key(
    limit: &BudgetWindowLimit,
    now_ms: i64,
    day_key: &str,
    month_key: &str,
) -> String {
    format!(
        "{}:{}:{}:{}",
        limit.window.as_str(),
        limit.metric.as_str(),
        limit.account.as_deref().unwrap_or("*"),
        window_period(limit.window, now_ms, day_key, month_key)
    )
}

/// 把一笔用量累加到所有窗口（全局 `*` + 具体账号），供多窗口 / 账号窗口判定与快照。
#[allow(clippy::too_many_arguments)]
fn accumulate_windows(
    entry: &mut PersistedBudget,
    now_ms: i64,
    day_key: &str,
    month_key: &str,
    account: Option<&str>,
    usd: f64,
    tokens: u64,
    requests: u64,
    cache_reads: u64,
) {
    let account_key = account.unwrap_or("*");
    for window in [
        BudgetWindowKind::Day,
        BudgetWindowKind::Week,
        BudgetWindowKind::Month,
        BudgetWindowKind::Total,
    ] {
        let period = window_period(window, now_ms, day_key, month_key);
        let mut add = |metric: BudgetMetric, value: f64| {
            if value > 0.0 {
                let key = format!("{}:{}:{}:{}", window.as_str(), metric.as_str(), account_key, period);
                *entry.window_usage.entry(key).or_insert(0.0) += value;
            }
        };
        add(BudgetMetric::Usd, usd);
        add(BudgetMetric::Tokens, tokens as f64);
        add(BudgetMetric::Requests, requests as f64);
        add(BudgetMetric::CacheReads, cache_reads as f64);
    }
}

fn window_used(
    entry: &PersistedBudget,
    limit: &BudgetWindowLimit,
    now_ms: i64,
    day_key: &str,
    month_key: &str,
) -> f64 {
    let key = window_storage_key(limit, now_ms, day_key, month_key);
    entry.window_usage.get(&key).copied().unwrap_or(0.0)
}

/// 返回首个超限的窗口（`account_filter`：`None` 只判全局窗口；`Some` 判全局 + 该账号窗口）。
fn window_exceeded(
    entry: &PersistedBudget,
    policy: &BudgetPolicy,
    now_ms: i64,
    day_key: &str,
    month_key: &str,
    account_filter: Option<&str>,
    account_only: bool,
) -> bool {
    for limit in &policy.windows {
        match (&limit.account, account_filter) {
            (Some(acc), Some(cur)) if acc == cur => {}
            (Some(_), _) => continue,
            (None, _) if account_only => continue,
            (None, _) => {}
        }
        if limit.amount > 0.0
            && window_used(entry, limit, now_ms, day_key, month_key) >= limit.amount
        {
            return true;
        }
    }
    false
}

/// 预算 / 并发闸的 RAII 许可：通过 [`BudgetStore::try_acquire_permit`] 原子占槽，
/// drop 时自动归还（`scope` 为空串表示 WB 既有未加前缀的账本键）。
pub struct BudgetPermit {
    budget: Arc<BudgetStore>,
    scope: String,
    key_id: String,
}

impl Drop for BudgetPermit {
    fn drop(&mut self) {
        self.budget.release_scoped(&self.scope, &self.key_id);
    }
}

impl BudgetStore {
    /// 原子「判定 + 占槽」并返回 RAII 许可；超限时不占槽。
    pub fn try_acquire_permit(
        self: &Arc<Self>,
        scope: &str,
        key_id: &str,
        policy: &BudgetPolicy,
    ) -> Result<BudgetPermit, buddy_switch_core::modules::pricing::BudgetReason> {
        match self.try_acquire_scoped(scope, key_id, policy) {
            BudgetVerdict::Ok => Ok(BudgetPermit {
                budget: Arc::clone(self),
                scope: scope.to_string(),
                key_id: key_id.to_string(),
            }),
            BudgetVerdict::Exceeded(reason) => Err(reason),
        }
    }
}

/// 按 Key 隔离、持久化的预算 / 并发水位。
pub struct BudgetStore {
    path: PathBuf,
    inner: Mutex<HashMap<String, PersistedBudget>>,
}

impl BudgetStore {
    /// 从文件加载；文件缺失 / 损坏回落空表（不臆造历史花费）。
    pub fn new(path: PathBuf) -> Self {
        let inner = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<BudgetFile>(&text).ok())
            .map(|file| file.keys)
            .unwrap_or_default();
        Self {
            path,
            inner: Mutex::new(inner),
        }
    }

    /// 持久化当前水位（原子写）。写失败只留运行日志，不阻断请求。
    fn save(&self, inner: &HashMap<String, PersistedBudget>) {
        let file = BudgetFile {
            keys: inner.clone(),
        };
        if let Ok(text) = serde_json::to_string_pretty(&file) {
            let _ = atomic_write(&self.path, &text);
        }
    }

    /// 判定（不改水位）。先做跨周期重置，再按策略判定。
    pub fn check(&self, key_id: &str, policy: &BudgetPolicy) -> BudgetVerdict {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        let (day_key, month_key) = period_keys(now_ms());
        let entry = guard.entry(key_id.to_string()).or_default();
        entry.roll_period(&day_key, &month_key);

        if let Some(limit) = policy.max_concurrency {
            if entry.in_flight >= limit {
                return BudgetVerdict::Exceeded(
                    buddy_switch_core::modules::pricing::BudgetReason::Concurrency,
                );
            }
        }
        if let Some(limit) = policy.daily_usd {
            if entry.spent_daily_usd >= limit {
                return BudgetVerdict::Exceeded(
                    buddy_switch_core::modules::pricing::BudgetReason::DailyBudget,
                );
            }
        }
        if let Some(limit) = policy.monthly_usd {
            if entry.spent_monthly_usd >= limit {
                return BudgetVerdict::Exceeded(
                    buddy_switch_core::modules::pricing::BudgetReason::MonthlyBudget,
                );
            }
        }
        if window_exceeded(entry, policy, now_ms(), &day_key, &month_key, None, false) {
            return BudgetVerdict::Exceeded(
                buddy_switch_core::modules::pricing::BudgetReason::WindowBudget,
            );
        }
        BudgetVerdict::Ok
    }

    /// 在途 +1（放行后调用）。
    pub fn acquire(&self, key_id: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        let entry = guard.entry(key_id.to_string()).or_default();
        entry.in_flight = entry.in_flight.saturating_add(1);
    }

    /// 在途 -1（请求结束 / 失败配平）。
    pub fn release(&self, key_id: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(entry) = guard.get_mut(key_id) {
            entry.in_flight = entry.in_flight.saturating_sub(1);
        }
    }

    /// 累加一笔美元成本（日账 + 月账 + 全部窗口），跨周期先重置，再落盘。
    pub fn record_cost(&self, key_id: &str, usd: f64) {
        self.record_usage(key_id, None, usd, 0, 0, 0);
    }

    /// P5：累加一笔完整用量（USD / tokens / requests / cache reads），可带账号维度。
    pub fn record_usage(
        &self,
        key_id: &str,
        account: Option<&str>,
        usd: f64,
        tokens: u64,
        requests: u64,
        cache_reads: u64,
    ) {
        let usd = usd.max(0.0);
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        let now = now_ms();
        let (day_key, month_key) = period_keys(now);
        let entry = guard.entry(key_id.to_string()).or_default();
        entry.roll_period(&day_key, &month_key);
        entry.spent_daily_usd += usd;
        entry.spent_monthly_usd += usd;
        entry.spent_total_usd += usd;
        accumulate_windows(entry, now, &day_key, &month_key, None, usd, tokens, requests, cache_reads);
        if let Some(account) = account.map(str::trim).filter(|s| !s.is_empty()) {
            accumulate_windows(entry, now, &day_key, &month_key, Some(account), usd, tokens, requests, cache_reads);
        }
        self.save(&guard);
    }

    /// 读取某把 Key 的水位视图；不存在 / 全 0 也返回合法空视图。
    pub fn snapshot(&self, key_id: &str, policy: &BudgetPolicy) -> BudgetSnapshot {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        let (day_key, month_key) = period_keys(now_ms());
        let entry = guard.entry(key_id.to_string()).or_default();
        entry.roll_period(&day_key, &month_key);

        let remaining_daily = policy
            .daily_usd
            .map(|limit| (limit - entry.spent_daily_usd).max(0.0));
        let remaining_monthly = policy
            .monthly_usd
            .map(|limit| (limit - entry.spent_monthly_usd).max(0.0));

        let now = now_ms();
        let windows = policy
            .windows
            .iter()
            .map(|limit| {
                let used = window_used(entry, limit, now, &day_key, &month_key);
                BudgetWindowUsage {
                    window: limit.window,
                    metric: limit.metric,
                    account: limit.account.clone(),
                    limit: limit.amount,
                    used,
                    remaining: (limit.amount - used).max(0.0),
                    used_pct: used_pct(used, limit.amount),
                }
            })
            .collect();
        BudgetSnapshot {
            spent_today: entry.spent_daily_usd,
            spent_this_month: entry.spent_monthly_usd,
            remaining_daily,
            remaining_monthly,
            daily_limit: policy.daily_usd,
            monthly_limit: policy.monthly_usd,
            in_flight: entry.in_flight,
            daily_used_pct: policy.daily_usd.map(|limit| used_pct(entry.spent_daily_usd, limit)),
            monthly_used_pct: policy
                .monthly_usd
                .map(|limit| used_pct(entry.spent_monthly_usd, limit)),
            windows,
        }
    }

    /// 按产品线作用域判定（镜像通道复用同一账本，键见 [`scoped_key`]）。
    pub fn check_scoped(&self, scope: &str, key_id: &str, policy: &BudgetPolicy) -> BudgetVerdict {
        self.check(&scoped_key(scope, key_id), policy)
    }

    /// 原子「判定 + 占一个并发槽」：同一把锁内完成检查与 `in_flight + 1`，避免
    /// check 与 acquire 两步之间的竞态；放行后调用方必须配对 [`release_scoped`]。
    pub fn try_acquire_scoped(
        &self,
        scope: &str,
        key_id: &str,
        policy: &BudgetPolicy,
    ) -> BudgetVerdict {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        let (day_key, month_key) = period_keys(now_ms());
        let entry = guard.entry(scoped_key(scope, key_id)).or_default();
        entry.roll_period(&day_key, &month_key);
        if let Some(limit) = policy.max_concurrency {
            if entry.in_flight >= limit {
                return BudgetVerdict::Exceeded(
                    buddy_switch_core::modules::pricing::BudgetReason::Concurrency,
                );
            }
        }
        if let Some(limit) = policy.daily_usd {
            if entry.spent_daily_usd >= limit {
                return BudgetVerdict::Exceeded(
                    buddy_switch_core::modules::pricing::BudgetReason::DailyBudget,
                );
            }
        }
        if let Some(limit) = policy.monthly_usd {
            if entry.spent_monthly_usd >= limit {
                return BudgetVerdict::Exceeded(
                    buddy_switch_core::modules::pricing::BudgetReason::MonthlyBudget,
                );
            }
        }
        if window_exceeded(entry, policy, now_ms(), &day_key, &month_key, None, false) {
            return BudgetVerdict::Exceeded(
                buddy_switch_core::modules::pricing::BudgetReason::WindowBudget,
            );
        }
        entry.in_flight = entry.in_flight.saturating_add(1);
        BudgetVerdict::Ok
    }

    /// 释放 [`try_acquire_scoped`] 占用的并发槽。
    pub fn release_scoped(&self, scope: &str, key_id: &str) {
        self.release(&scoped_key(scope, key_id));
    }

    /// 按产品线作用域累加一笔美元成本（镜像通道复用同一账本）。
    pub fn record_cost_scoped(&self, scope: &str, key_id: &str, usd: f64) {
        self.record_cost(&scoped_key(scope, key_id), usd);
    }

    /// P5：按产品线作用域记录完整用量（带可选账号维度）。
    #[allow(clippy::too_many_arguments)]
    pub fn record_usage_scoped(
        &self,
        scope: &str,
        key_id: &str,
        account: Option<&str>,
        usd: f64,
        tokens: u64,
        requests: u64,
        cache_reads: u64,
    ) {
        self.record_usage(
            &scoped_key(scope, key_id),
            account,
            usd,
            tokens,
            requests,
            cache_reads,
        );
    }

    /// P5：账号窗口是否仍在预算内（全局窗口由 `try_acquire_scoped` 判）。
    pub fn account_within_budget_scoped(
        &self,
        scope: &str,
        key_id: &str,
        policy: &BudgetPolicy,
        account: &str,
    ) -> bool {
        if policy.windows.iter().all(|limit| limit.account.is_none()) {
            return true;
        }
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        let now = now_ms();
        let (day_key, month_key) = period_keys(now);
        let entry = guard.entry(scoped_key(scope, key_id)).or_default();
        entry.roll_period(&day_key, &month_key);
        !window_exceeded(entry, policy, now, &day_key, &month_key, Some(account), true)
    }

    /// 按产品线作用域读取水位视图（镜像通道复用同一账本）。
    pub fn snapshot_scoped(
        &self,
        scope: &str,
        key_id: &str,
        policy: &BudgetPolicy,
    ) -> BudgetSnapshot {
        self.snapshot(&scoped_key(scope, key_id), policy)
    }

    /// P4 供应商 Key 是否在金额封顶内。
    ///
    /// 作用域 `provider:{provider_id}`，`key_id = key_ref`（落盘键 `provider:{provider_id}:{key_ref}`，
    /// 与 `providers_quota.rs` 读取的 Key 级账本键一致）：
    /// - `daily_amount` 看日账；`monthly_amount` 看月账；`spend_cap` 看累计；
    /// - `Some(cap)` 且 `cap <= 0.0` ⇒ 视为封顶（false）；未超（严格 `<`）⇒ true。
    pub fn provider_key_within_caps(
        &self,
        provider_id: &str,
        key_ref: &str,
        caps: &KeySpendCaps,
    ) -> bool {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        let (day_key, month_key) = period_keys(now_ms());
        let entry = guard
            .entry(scoped_key(&format!("provider:{provider_id}"), key_ref))
            .or_default();
        entry.roll_period(&day_key, &month_key);
        if let Some(limit) = caps.daily_amount {
            if limit <= 0.0 || entry.spent_daily_usd >= limit {
                return false;
            }
        }
        if let Some(limit) = caps.monthly_amount {
            if limit <= 0.0 || entry.spent_monthly_usd >= limit {
                return false;
            }
        }
        if let Some(limit) = caps.spend_cap {
            if limit <= 0.0 || entry.spent_total_usd >= limit {
                return false;
            }
        }
        true
    }

    /// P4 记一笔供应商 Key 用量，同时落两处账本键（同一份 `key_budgets.json`）：
    /// - Key 级：`provider:{provider_id}:{key_ref}`（`keys.caps.*` / `keys.spendCap` 封顶读数）；
    /// - 供应商级汇总：`provider:{provider_id}`（供 `providers_quota.rs` 的预算 / 告警 / 用量探针读取）。
    pub fn record_provider_key_usage(
        &self,
        provider_id: &str,
        key_ref: &str,
        usd: f64,
        tokens: u64,
        cache_reads: u64,
    ) {
        self.record_usage_scoped(
            &format!("provider:{provider_id}"),
            key_ref,
            None,
            usd,
            tokens,
            0,
            cache_reads,
        );
        self.record_usage_scoped(
            "provider",
            provider_id,
            None,
            usd,
            tokens,
            0,
            cache_reads,
        );
    }

    /// P4 读取供应商 Key 水位：`(today, this_month, total)`。
    pub fn provider_key_spent(&self, provider_id: &str, key_ref: &str) -> (f64, f64, f64) {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        let (day_key, month_key) = period_keys(now_ms());
        let entry = guard
            .entry(scoped_key(&format!("provider:{provider_id}"), key_ref))
            .or_default();
        entry.roll_period(&day_key, &month_key);
        (
            entry.spent_daily_usd,
            entry.spent_monthly_usd,
            entry.spent_total_usd,
        )
    }

    /// P5 `quota.budget`：读取供应商级汇总水位 `provider:{provider_id}`：`(today, this_month, total)`。
    pub fn provider_spent(&self, provider_id: &str) -> (f64, f64, f64) {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        let (day_key, month_key) = period_keys(now_ms());
        let entry = guard
            .entry(scoped_key("provider", provider_id))
            .or_default();
        entry.roll_period(&day_key, &month_key);
        (
            entry.spent_daily_usd,
            entry.spent_monthly_usd,
            entry.spent_total_usd,
        )
    }

    /// P4 记一笔套餐归因用量（作用域 `provplan:{provider_id}`，`key_id = {key_ref}@{plan}`）；
    /// `plan` 为空串 ⇒ no-op。
    pub fn record_provider_key_plan(
        &self,
        provider_id: &str,
        key_ref: &str,
        plan: &str,
        usd: f64,
        tokens: u64,
    ) {
        let plan = plan.trim();
        if plan.is_empty() {
            return;
        }
        let key_id = format!("{key_ref}@{plan}");
        self.record_usage_scoped(
            &format!("provplan:{provider_id}"),
            &key_id,
            None,
            usd,
            tokens,
            0,
            0,
        );
    }

    /// P4 账号池是否在金额封顶内。
    ///
    /// 作用域 `pool:{provider_id}`，`key_id = account_id`：
    /// - `window_cap` 看日账；`amount_cap` 看累计；
    /// - `Some(cap)` 且 `cap <= 0.0` ⇒ 视为封顶（false）；未超（严格 `<`）⇒ true。
    pub fn account_pool_within_caps(
        &self,
        provider_id: &str,
        account_id: &str,
        window_cap: Option<f64>,
        amount_cap: Option<f64>,
    ) -> bool {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        let (day_key, month_key) = period_keys(now_ms());
        let entry = guard
            .entry(scoped_key(&format!("pool:{provider_id}"), account_id))
            .or_default();
        entry.roll_period(&day_key, &month_key);
        if let Some(limit) = window_cap {
            if limit <= 0.0 || entry.spent_daily_usd >= limit {
                return false;
            }
        }
        if let Some(limit) = amount_cap {
            if limit <= 0.0 || entry.spent_total_usd >= limit {
                return false;
            }
        }
        true
    }

    /// P4 记一笔账号池用量（作用域 `pool:{provider_id}`）。
    pub fn record_account_pool_usage(
        &self,
        provider_id: &str,
        account_id: &str,
        usd: f64,
        tokens: u64,
        cache_reads: u64,
    ) {
        self.record_usage_scoped(
            &format!("pool:{provider_id}"),
            account_id,
            None,
            usd,
            tokens,
            0,
            cache_reads,
        );
    }
}

/// 无持久化水位的通道（trae / qoder / unified 尚未接预算台账）构造**同形空快照**：
/// 花费 / 在途为 0，上限取策略配置；不臆造历史花费。
///
/// 与 [`BudgetStore::snapshot`] 输出同一套字段，前端按同一构件渲染。
pub fn zero_snapshot(policy: &BudgetPolicy) -> BudgetSnapshot {
    BudgetSnapshot {
        spent_today: 0.0,
        spent_this_month: 0.0,
        remaining_daily: policy.daily_usd,
        remaining_monthly: policy.monthly_usd,
        daily_limit: policy.daily_usd,
        monthly_limit: policy.monthly_usd,
        in_flight: 0,
        daily_used_pct: policy.daily_usd.map(|_| 0.0),
        monthly_used_pct: policy.monthly_usd.map(|_| 0.0),
        windows: policy
            .windows
            .iter()
            .map(|limit| BudgetWindowUsage {
                window: limit.window,
                metric: limit.metric,
                account: limit.account.clone(),
                limit: limit.amount,
                used: 0.0,
                remaining: limit.amount.max(0.0),
                used_pct: 0.0,
            })
            .collect(),
    }
}

/// 构造跨产品线共享账本的键：`{scope}:{key_id}`。
///
/// WB / trae / qoder / unified 落**同一份** `key_budgets.json`；用产品线作用域前缀
/// 避免不同产品线同名 Key 互相覆盖。`scope` 为空时退化为裸 `key_id`（WB 现状）。
pub fn scoped_key(scope: &str, key_id: &str) -> String {
    let scope = scope.trim();
    if scope.is_empty() {
        key_id.to_string()
    } else {
        format!("{scope}:{key_id}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buddy_switch_core::modules::pricing::BudgetReason;

    fn policy() -> BudgetPolicy {
        BudgetPolicy {
            windows: Vec::new(),
            daily_usd: Some(5.0),
            monthly_usd: Some(100.0),
            max_concurrency: Some(2),
        }
    }

    #[test]
    fn persistence_round_trips_spent_watermark() {
        let dir = std::env::temp_dir().join(format!("key-budget-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join("key_budgets.json");

        let store = BudgetStore::new(path.clone());
        store.record_cost("k1", 1.25);
        store.record_cost("k1", 0.75);
        let snap = store.snapshot("k1", &policy());
        assert!((snap.spent_today - 2.0).abs() < 1e-9);
        assert!((snap.spent_this_month - 2.0).abs() < 1e-9);
        assert!((snap.remaining_daily.unwrap() - 3.0).abs() < 1e-9);

        // 重新加载：水位跨重启保留。
        let reopened = BudgetStore::new(path.clone());
        let snap2 = reopened.snapshot("k1", &policy());
        assert!((snap2.spent_today - 2.0).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 镜像产品线（trae/qoder/unified）复用同一账本：作用域键 `{scope}:{key_id}`，
    /// 计费后快照花费 > 0、跨重启保留；超限被日账闸门拦下；不同作用域同名 Key 不串账。
    #[test]
    fn mirror_scoped_key_records_cost_and_blocks_over_limit() {
        let dir = std::env::temp_dir().join(format!("key-budget-scoped-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join("key_budgets.json");

        let store = BudgetStore::new(path.clone());
        // trae 键记两笔合计 2.0 USD。
        store.record_cost_scoped("trae", "k1", 1.25);
        store.record_cost_scoped("trae", "k1", 0.75);
        let snap = store.snapshot_scoped("trae", "k1", &policy());
        assert!(snap.spent_today > 0.0, "镜像键计费后快照花费必须 > 0");
        assert!((snap.spent_today - 2.0).abs() < 1e-9);

        // 作用域隔离：qoder 同名 k1 仍是空账。
        let other = store.snapshot_scoped("qoder", "k1", &policy());
        assert_eq!(other.spent_today, 0.0);

        // 超日账上限：再来 6.0 ⇒ 累计 8.0 ≥ 5.0，日账闸门拒绝。
        store.record_cost_scoped("trae", "k1", 6.0);
        let verdict = store.check_scoped("trae", "k1", &policy());
        assert!(
            matches!(verdict, BudgetVerdict::Exceeded(BudgetReason::DailyBudget)),
            "超日账必须被拦：{verdict:?}"
        );

        // 重新加载：花费水位跨进程保留（在途回落 0，见另一用例）。
        let reopened = BudgetStore::new(path);
        let snap2 = reopened.snapshot_scoped("trae", "k1", &policy());
        assert!(snap2.spent_today > 0.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn try_acquire_scoped_is_atomic_and_released_explicitly() {
        let dir = std::env::temp_dir().join(format!("key-budget-try-acquire-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let store = BudgetStore::new(dir.join("key_budgets.json"));
        let policy = BudgetPolicy {
            windows: Vec::new(),
            daily_usd: None,
            monthly_usd: None,
            max_concurrency: Some(1),
        };
        assert_eq!(store.try_acquire_scoped("unified", "k1", &policy), BudgetVerdict::Ok);
        assert!(matches!(
            store.try_acquire_scoped("unified", "k1", &policy),
            BudgetVerdict::Exceeded(BudgetReason::Concurrency)
        ));
        // 作用域隔离：别的产品线 / 别的 Key 不受影响。
        assert_eq!(store.try_acquire_scoped("trae", "k1", &policy), BudgetVerdict::Ok);
        assert_eq!(store.try_acquire_scoped("unified", "k2", &policy), BudgetVerdict::Ok);
        store.release_scoped("unified", "k1");
        assert_eq!(store.try_acquire_scoped("unified", "k1", &policy), BudgetVerdict::Ok);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_window_account_windows_and_used_pct() {
        use buddy_switch_core::modules::pricing::{BudgetMetric, BudgetWindowKind, BudgetWindowLimit};
        let dir = std::env::temp_dir().join(format!("key-budget-windows-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let store = BudgetStore::new(dir.join("key_budgets.json"));
        let mut policy = policy();
        policy.daily_usd = Some(10.0);
        policy.monthly_usd = Some(100.0);
        policy.windows = vec![
            BudgetWindowLimit { window: BudgetWindowKind::Day, metric: BudgetMetric::Usd, amount: 2.0, account: None },
            BudgetWindowLimit { window: BudgetWindowKind::Day, metric: BudgetMetric::Requests, amount: 1.0, account: Some("acc-a".to_string()) },
        ];
        store.record_usage_scoped("unified", "k-win", Some("acc-a"), 1.5, 1000, 1, 0);
        let snap = store.snapshot_scoped("unified", "k-win", &policy);
        assert_eq!(snap.spent_today, 1.5);
        assert_eq!(snap.daily_used_pct, Some(15.0));
        assert_eq!(snap.monthly_used_pct, Some(1.5));
        let global = snap.windows.iter().find(|w| w.account.is_none()).expect("全局日窗口");
        assert_eq!(global.limit, 2.0);
        assert_eq!(global.used, 1.5);
        assert_eq!(global.remaining, 0.5);
        assert_eq!(global.used_pct, 75.0);
        let account = snap.windows.iter().find(|w| w.account.as_deref() == Some("acc-a")).expect("账号请求窗口");
        assert_eq!(account.used, 1.0);
        assert_eq!(account.used_pct, 100.0);
        assert_eq!(account.remaining, 0.0);
        // 账号窗口：只有 acc-a 耗尽，acc-b 仍可选中；全局窗口超限统一拒绝。
        assert!(!store.account_within_budget_scoped("unified", "k-win", &policy, "acc-a"));
        assert!(store.account_within_budget_scoped("unified", "k-win", &policy, "acc-b"));
        // 再记 0.6 USD 越过全局日窗口 2.0 上限。
        store.record_usage_scoped("unified", "k-win", Some("acc-b"), 0.6, 0, 0, 0);
        assert!(matches!(
            store.try_acquire_scoped("unified", "k-win", &policy),
            BudgetVerdict::Exceeded(BudgetReason::WindowBudget)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn in_flight_is_in_memory_only_not_persisted_to_disk() {
        let dir = std::env::temp_dir().join(format!("key-budget-inflight-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join("key_budgets.json");

        let store = BudgetStore::new(path.clone());
        // 先记一笔花费触发落盘；在途计数只在内存，不写进这份文件。
        store.record_cost("k1", 1.0);
        store.acquire("k1");
        store.acquire("k1");
        let snap = store.snapshot("k1", &policy());
        assert_eq!(snap.in_flight, 2, "在途计数在进程内必须可见");

        // 落盘文件不得序列化在途字段（进程重启后在途请求本就随进程结束）。
        let text = std::fs::read_to_string(&path).expect("read persisted file");
        assert!(!text.contains("inFlight"), "在途字段不得写盘：{text}");
        assert!(!text.contains("in_flight"), "在途字段不得写盘：{text}");

        // 重新加载：在途回落 0，花费水位保留。
        let reopened = BudgetStore::new(path.clone());
        let snap2 = reopened.snapshot("k1", &policy());
        assert_eq!(snap2.in_flight, 0, "重启后在途必须回落 0");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_file_falls_back_to_zero_not_fabricated() {
        let dir = std::env::temp_dir().join(format!("key-budget-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join("key_budgets.json");
        std::fs::write(&path, "{not json").expect("write corrupt");

        let store = BudgetStore::new(path);
        let snap = store.snapshot("k1", &policy());
        assert_eq!(snap.spent_today, 0.0);
        assert_eq!(snap.spent_this_month, 0.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cross_period_rolls_daily_and_monthly_watermark() {
        let mut entry = PersistedBudget {
            spent_daily_usd: 4.0,
            spent_monthly_usd: 90.0,
            spent_total_usd: 94.0,
            in_flight: 1,
            window_usage: HashMap::new(),
            day_key: "20000101".to_string(),
            month_key: "200001".to_string(),
        };
        let (day, month) = period_keys(now_ms());
        entry.roll_period(&day, &month);
        assert_eq!(entry.spent_daily_usd, 0.0);
        assert_eq!(entry.spent_monthly_usd, 0.0);
        assert_eq!(entry.day_key, day);
        assert_eq!(entry.month_key, month);
    }

    #[test]
    fn same_period_does_not_reset() {
        let (day, month) = period_keys(now_ms());
        let mut entry = PersistedBudget {
            spent_daily_usd: 2.0,
            spent_monthly_usd: 30.0,
            spent_total_usd: 32.0,
            in_flight: 0,
            window_usage: HashMap::new(),
            day_key: day.clone(),
            month_key: month.clone(),
        };
        entry.roll_period(&day, &month);
        assert_eq!(entry.spent_daily_usd, 2.0);
        assert_eq!(entry.spent_monthly_usd, 30.0);
    }

    #[test]
    fn zero_snapshot_shares_same_field_shape_as_persisted_snapshot() {
        let dir = std::env::temp_dir().join(format!("key-budget-shape-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let store = BudgetStore::new(dir.join("key_budgets.json"));
        store.record_cost("k1", 1.0);

        let persisted = store.snapshot("k1", &policy());
        let zero = zero_snapshot(&policy());

        // 两通道（HTTP 持久化 / 镜像空台账）输出同一套字段，前端按同一构件渲染。
        let persisted_value = serde_json::to_value(&persisted).unwrap();
        let zero_value = serde_json::to_value(&zero).unwrap();
        let persisted_keys: Vec<_> = persisted_value
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        let zero_keys: Vec<_> = zero_value.as_object().unwrap().keys().cloned().collect();
        assert_eq!(persisted_keys, zero_keys);

        // 空台账快照：花费 / 在途为 0，上限与策略一致。
        assert_eq!(zero.spent_today, 0.0);
        assert_eq!(zero.spent_this_month, 0.0);
        assert_eq!(zero.in_flight, 0);
        assert_eq!(zero.daily_limit, Some(5.0));
        assert_eq!(zero.monthly_limit, Some(100.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn provider_key_caps_scope_isolation_and_boundaries() {
        let dir = std::env::temp_dir().join(format!("key-budget-provider-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let store = BudgetStore::new(dir.join("key_budgets.json"));

        let caps = KeySpendCaps {
            daily_amount: Some(5.0),
            monthly_amount: Some(100.0),
            spend_cap: Some(10.0),
        };
        store.record_provider_key_usage("prov-a", "k1", 4.0, 100, 0);
        assert!(store.provider_key_within_caps("prov-a", "k1", &caps));
        // 作用域隔离：另一 provider 同名 key_ref 仍是空账。
        assert!(store.provider_key_within_caps("prov-b", "k1", &caps));

        // 日账越界：再记 1.0 ⇒ 日账 5.0 >= 5.0 ⇒ 拒绝（严格 <）。
        store.record_provider_key_usage("prov-a", "k1", 1.0, 10, 0);
        assert!(!store.provider_key_within_caps("prov-a", "k1", &caps));
        let (today, month, total) = store.provider_key_spent("prov-a", "k1");
        assert!((today - 5.0).abs() < 1e-9);
        assert!((month - 5.0).abs() < 1e-9);
        assert!((total - 5.0).abs() < 1e-9);
        // 供应商级汇总键 `provider:{id}` 与 `providers_quota.rs` 读取口径一致（月账 5.0）。
        let aggregate = store.snapshot_scoped("provider", "prov-a", &policy());
        assert!((aggregate.spent_today - 5.0).abs() < 1e-9);
        assert!((aggregate.spent_this_month - 5.0).abs() < 1e-9);
        let other_aggregate = store.snapshot_scoped("provider", "prov-b", &policy());
        assert_eq!(other_aggregate.spent_this_month, 0.0);

        // 累计封顶：再记 6.0 ⇒ total 11 >= 10。
        store.record_provider_key_usage("prov-a", "k1", 6.0, 10, 0);
        let total_only = KeySpendCaps {
            daily_amount: None,
            monthly_amount: None,
            spend_cap: Some(10.0),
        };
        assert!(!store.provider_key_within_caps("prov-a", "k1", &total_only));
        // cap <= 0 视为封顶。
        let zero_daily = KeySpendCaps {
            daily_amount: Some(0.0),
            monthly_amount: None,
            spend_cap: None,
        };
        assert!(!store.provider_key_within_caps("prov-a", "k1", &zero_daily));
        // 不存在的 key 空账不限。
        assert!(store.provider_key_within_caps("prov-b", "nope", &caps));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn provider_key_plan_writes_isolated_plan_scope() {
        let dir = std::env::temp_dir().join(format!("key-budget-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let store = BudgetStore::new(dir.join("key_budgets.json"));

        store.record_provider_key_plan("prov-x", "k1", "pro", 2.0, 100);
        store.record_provider_key_plan("prov-x", "k1", "free", 1.0, 50);
        // 空 plan ⇒ no-op。
        store.record_provider_key_plan("prov-x", "k1", "  ", 9.0, 1);

        let snap_pro = store.snapshot_scoped("provplan:prov-x", "k1@pro", &policy());
        assert_eq!(snap_pro.spent_today, 2.0);
        let snap_free = store.snapshot_scoped("provplan:prov-x", "k1@free", &policy());
        assert_eq!(snap_free.spent_today, 1.0);
        // plan 归因不污染 provider key 作用域。
        let snap_prov = store.snapshot_scoped("provider:prov-x", "k1", &policy());
        assert_eq!(snap_prov.spent_today, 0.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn account_pool_caps_and_scope_isolation() {
        let dir = std::env::temp_dir().join(format!("key-budget-pool-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let store = BudgetStore::new(dir.join("key_budgets.json"));

        store.record_account_pool_usage("prov-a", "acc1", 3.0, 100, 0);
        assert!(store.account_pool_within_caps("prov-a", "acc1", Some(5.0), Some(10.0)));
        // 作用域隔离：另一 provider 同名账号空账。
        assert!(store.account_pool_within_caps("prov-b", "acc1", Some(5.0), Some(10.0)));

        // 日账（window_cap）越界：再记 3.0 ⇒ 6.0 >= 5.0。
        store.record_account_pool_usage("prov-a", "acc1", 3.0, 10, 0);
        assert!(!store.account_pool_within_caps("prov-a", "acc1", Some(5.0), None));
        // 累计（amount_cap）看 total：6.0 >= 6.0。
        assert!(!store.account_pool_within_caps("prov-a", "acc1", None, Some(6.0)));
        // cap <= 0 视为封顶（空账也不放行）。
        assert!(!store.account_pool_within_caps("prov-a", "acc1", Some(0.0), None));
        assert!(!store.account_pool_within_caps("prov-b", "acc1", Some(0.0), None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn spent_total_usd_accumulates_and_survives_reload() {
        let dir = std::env::temp_dir().join(format!("key-budget-total-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join("key_budgets.json");
        let store = BudgetStore::new(path.clone());

        store.record_provider_key_usage("prov-t", "k1", 1.5, 100, 0);
        store.record_provider_key_usage("prov-t", "k1", 2.5, 100, 0);
        let (_, _, total) = store.provider_key_spent("prov-t", "k1");
        assert!((total - 4.0).abs() < 1e-9);

        let text = std::fs::read_to_string(&path).expect("read persisted file");
        assert!(text.contains("spentTotalUsd"), "累计花费必须落盘：{text}");
        assert!(text.contains("provider:prov-t:k1"), "Key 级账本键：{text}");
        assert!(text.contains("provider:prov-t\""), "供应商级汇总账本键：{text}");

        let reopened = BudgetStore::new(path);
        let (_, _, total2) = reopened.provider_key_spent("prov-t", "k1");
        assert!((total2 - 4.0).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
