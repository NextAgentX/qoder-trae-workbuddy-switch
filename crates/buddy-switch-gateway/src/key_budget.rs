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
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use buddy_switch_core::modules::config::{atomic_write, now_ms};
use buddy_switch_core::modules::pricing::{BudgetPolicy, BudgetVerdict};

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
    /// 当前在途请求数（**只在内存**，不跨重启持久化，见模块文档）。
    #[serde(skip)]
    in_flight: u32,
    /// 日账周期起点（`%Y%m%d`）。
    #[serde(default)]
    day_key: String,
    /// 月账周期起点（`%Y%m`）。
    #[serde(default)]
    month_key: String,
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

    /// 累加一笔美元成本（日账 + 月账），跨周期先重置，再落盘。
    pub fn record_cost(&self, key_id: &str, usd: f64) {
        let usd = usd.max(0.0);
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        let (day_key, month_key) = period_keys(now_ms());
        let entry = guard.entry(key_id.to_string()).or_default();
        entry.roll_period(&day_key, &month_key);
        entry.spent_daily_usd += usd;
        entry.spent_monthly_usd += usd;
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

        BudgetSnapshot {
            spent_today: entry.spent_daily_usd,
            spent_this_month: entry.spent_monthly_usd,
            remaining_daily,
            remaining_monthly,
            daily_limit: policy.daily_usd,
            monthly_limit: policy.monthly_usd,
            in_flight: entry.in_flight,
        }
    }

    /// 按产品线作用域判定（镜像通道复用同一账本，键见 [`scoped_key`]）。
    pub fn check_scoped(&self, scope: &str, key_id: &str, policy: &BudgetPolicy) -> BudgetVerdict {
        self.check(&scoped_key(scope, key_id), policy)
    }

    /// 按产品线作用域累加一笔美元成本（镜像通道复用同一账本）。
    pub fn record_cost_scoped(&self, scope: &str, key_id: &str, usd: f64) {
        self.record_cost(&scoped_key(scope, key_id), usd);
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
            in_flight: 1,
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
            in_flight: 0,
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
}
