//! 统一网关**冷却台账**（按「来源 × 成员」记录限流 / 配额封禁的恢复时刻）。
//!
//! # 为什么独立成表
//!
//! 平台 / 上游 / 供应商三类来源各自的账号池已经有自己的熔断状态；本台账是统一入口
//! （gateway_sources 合成注册表）维度的**轻量冷却层**：某次请求拿到 429 / 配额耗尽后，
//! 在 [`RestEntry::until`] 之前不再把该成员放回候选池。
//!
//! # 落盘口径
//!
//! - 文件：`config::store_dir()/gateway_rests.json`，形状
//!   `{ "version": 1, "rests": { "<sourceId>": { "<member>": { until, level, reason } } } }`；
//! - **不含密钥**（只记来源 id / 成员 id / 恢复时刻 / 等级 / 原因）；
//! - 原子写（[`config::atomic_write`]）；读写失败只 `eprintln`，不 panic；
//! - 进程内快照 + 首次懒加载；写时同步落盘并清理已过期条目（`until*1000 <= now_ms`）。
//!
//! # 测试隔离
//!
//! 内部 [`RestStore`] 持有自己的 `path`：单测直接构造临时路径的 `RestStore`，
//! 不触碰真实 `~/.buddy-switch`。全局函数包一层 `static Mutex<RestStore>`，走
//! [`rests_file`] 对应的真实台账。

use std::collections::{hash_map::Entry, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::config;

/// 冷却原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestReason {
    /// 速率限流（429 / rate limit）：退避阶梯逐次递增。
    RateLimit,
    /// 配额耗尽：固定冷却窗口，不递增等级。
    Quota,
}

impl RestReason {
    /// 稳定字面量（落盘 / 日志 / 观测字段，不得改名）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RateLimit => "rate_limit",
            Self::Quota => "quota",
        }
    }
}

/// 台账内单条冷却记录（秒级 `until`；本类型不进 API 明文响应以外的通道）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RestEntry {
    /// 恢复时刻（Unix 秒）。
    pub until: i64,
    /// 连续失败等级（rate_limit 阶梯；quota 恒为 1）。
    pub level: u32,
    /// 原因字面量（[`RestReason::as_str`]）。
    pub reason: String,
}

/// 配额冷却窗口（秒）：固定 1800，不递增。
const QUOTA_WINDOW_SECS: i64 = 1800;
/// 速率限流退避阶梯基数（秒）：`60 * 2^(level-1)`，封顶 [`MAX_WINDOW_SECS`]。
const RATE_BASE_SECS: i64 = 60;
/// 单次冷却窗口上限（秒）。
const MAX_WINDOW_SECS: i64 = 1800;
/// 退避等级上限（再失败也不再递增）。
const MAX_LEVEL: u32 = 6;
/// 冷却窗口下限（秒）：Retry-After 过小也兜住一个最小窗口。
const MIN_WINDOW_SECS: i64 = 5;

/// 计算下一条冷却记录（**纯函数**，便于单测）。
///
/// - `quota`：`until = now + 1800`，`level = 1`，固定窗口**不递增**；
/// - `rate_limit`：等级 = 上一条（未过期）等级 + 1，否则 1，封顶 6；
///   阶梯 `ladder = min(60 * 2^(level-1), 1800)`；
///   有 `retry_after_secs` 时 `wait = clamp(max(retry_after, ladder), 5, 1800)`，
///   否则 `wait = ladder`；`until = now + wait`。
pub fn compute_rest(
    prev: Option<&RestEntry>,
    reason: RestReason,
    retry_after_secs: Option<u64>,
    now_secs: i64,
) -> RestEntry {
    match reason {
        RestReason::Quota => RestEntry {
            until: now_secs + QUOTA_WINDOW_SECS,
            level: 1,
            reason: RestReason::Quota.as_str().to_string(),
        },
        RestReason::RateLimit => {
            let prev_level = match prev {
                // 上一条已过期 ⇒ 视为首次失败，等级从 1 重新起算。
                // 上一条是 quota（固定 1800s，不走 rate-limit 阶梯）⇒ 也不接续递增，
                // 否则一次配额耗尽之后的首次限流会直接跳到 level 2（120s）。
                Some(entry)
                    if entry.until > now_secs
                        && entry.reason == RestReason::RateLimit.as_str() =>
                {
                    entry.level
                }
                _ => 0,
            };
            let level = (prev_level + 1).min(MAX_LEVEL);
            let ladder = (RATE_BASE_SECS * (1i64 << (level - 1).min(5))).clamp(0, MAX_WINDOW_SECS);
            let wait = match retry_after_secs {
                Some(retry_after) => {
                    let retry_after = i64::try_from(retry_after).unwrap_or(MAX_WINDOW_SECS);
                    retry_after
                        .max(ladder)
                        .clamp(MIN_WINDOW_SECS, MAX_WINDOW_SECS)
                }
                None => ladder.clamp(MIN_WINDOW_SECS, MAX_WINDOW_SECS),
            };
            RestEntry {
                until: now_secs + wait,
                level,
                reason: RestReason::RateLimit.as_str().to_string(),
            }
        }
    }
}

/// 落盘文件外层结构（`version` 便于将来迁移）。
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RestFile {
    version: u32,
    rests: HashMap<String, HashMap<String, RestEntry>>,
}

/// 持有自己路径的冷却台账（进程内快照 + 落盘）。
///
/// 全局函数用 [`RestStore::global`]；测试直接 `RestStore::load(temp_path)` 构造，
/// 不污染真实用户目录。
pub(crate) struct RestStore {
    path: PathBuf,
    rests: HashMap<String, HashMap<String, RestEntry>>,
    loaded: bool,
}

impl RestStore {
    /// 从 `path` 懒加载；文件缺失 / 损坏按空台账处理（eprintln 告警，不 panic）。
    pub fn load(path: PathBuf) -> Self {
        Self {
            path,
            rests: HashMap::new(),
            loaded: false,
        }
    }

    fn ensure_loaded(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        match std::fs::read(&self.path) {
            Ok(bytes) => match serde_json::from_slice::<RestFile>(&bytes) {
                Ok(file) => self.rests = file.rests,
                Err(error) => eprintln!("[gateway_rests] 解析台账失败：{error}"),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => eprintln!("[gateway_rests] 读取台账失败：{error}"),
        }
    }

    /// 清理已过期条目（`until*1000 <= now_ms`）。返回是否有条目被清掉。
    fn prune_expired(&mut self, now_ms: i64) -> bool {
        let mut removed = false;
        self.rests.retain(|_, members| {
            members.retain(|_, entry| entry.until.saturating_mul(1000) > now_ms);
            if members.is_empty() {
                removed = true;
            }
            !members.is_empty()
        });
        removed
    }

    /// 写盘：先清过期条目，再原子落盘；失败只告警。
    fn save(&mut self, now_ms: i64) {
        self.prune_expired(now_ms);
        let file = RestFile {
            version: 1,
            rests: self.rests.clone(),
        };
        let content = match serde_json::to_string_pretty(&file) {
            Ok(content) => content,
            Err(error) => {
                eprintln!("[gateway_rests] 序列化台账失败：{error}");
                return;
            }
        };
        if let Err(error) = config::ensure_private_dir(&self.path.parent().map(Path::to_path_buf).unwrap_or_default()) {
            eprintln!("[gateway_rests] 创建台账目录失败：{error}");
        }
        if let Err(error) = config::atomic_write(&self.path, &content) {
            eprintln!("[gateway_rests] 写入台账失败：{error}");
        }
    }

    fn entry(&self, source_id: &str, member: &str, now_ms: i64) -> Option<&RestEntry> {
        self.rests
            .get(source_id)
            .and_then(|members| members.get(member))
            .filter(|entry| entry.until.saturating_mul(1000) > now_ms)
    }

    fn note_failure(
        &mut self,
        source_id: &str,
        member: &str,
        reason: RestReason,
        retry_after_secs: Option<u64>,
        now_ms: i64,
    ) -> i64 {
        self.ensure_loaded();
        let now_secs = now_ms / 1000;
        let prev = self.rests.get(source_id).and_then(|m| m.get(member));
        let entry = compute_rest(prev, reason, retry_after_secs, now_secs);
        self.rests
            .entry(source_id.to_string())
            .or_default()
            .insert(member.to_string(), entry.clone());
        self.save(now_ms);
        entry.until
    }

    /// 删除成员条目；返回是否原本存在（存在才需要落盘）。
    fn note_success(&mut self, source_id: &str, member: &str, now_ms: i64) -> bool {
        self.ensure_loaded();
        let existed = match self.rests.entry(source_id.to_string()) {
            Entry::Occupied(mut members) => members.get_mut().remove(member).is_some(),
            Entry::Vacant(_) => false,
        };
        if existed {
            if let Some(members) = self.rests.get(source_id) {
                if members.is_empty() {
                    self.rests.remove(source_id);
                }
            }
            self.save(now_ms);
        }
        existed
    }

    fn rest_until_ms(&mut self, source_id: &str, member: &str, now_ms: i64) -> Option<i64> {
        self.ensure_loaded();
        self.entry(source_id, member, now_ms)
            .map(|entry| entry.until.saturating_mul(1000))
    }

    fn resting_until_ms(&mut self, source_id: &str, now_ms: i64) -> HashMap<String, i64> {
        self.ensure_loaded();
        self.rests
            .get(source_id)
            .map(|members| {
                members
                    .iter()
                    .filter(|(_, entry)| entry.until.saturating_mul(1000) > now_ms)
                    .map(|(member, entry)| (member.clone(), entry.until.saturating_mul(1000)))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn earliest_resting_ms(&mut self, source_id: &str, now_ms: i64) -> Option<(String, i64)> {
        self.resting_until_ms(source_id, now_ms)
            .into_iter()
            .min_by_key(|(_, until_ms)| *until_ms)
    }

    fn clear_member(&mut self, source_id: &str, member: &str, now_ms: i64) {
        self.ensure_loaded();
        let existed = match self.rests.entry(source_id.to_string()) {
            Entry::Occupied(mut members) => members.get_mut().remove(member).is_some(),
            Entry::Vacant(_) => false,
        };
        if existed {
            if let Some(members) = self.rests.get(source_id) {
                if members.is_empty() {
                    self.rests.remove(source_id);
                }
            }
            self.save(now_ms);
        }
    }

    fn clear_source(&mut self, source_id: &str, now_ms: i64) {
        self.ensure_loaded();
        if self.rests.remove(source_id).is_some() {
            self.save(now_ms);
        }
    }

    fn clear_all(&mut self, now_ms: i64) {
        self.ensure_loaded();
        if !self.rests.is_empty() {
            self.rests.clear();
            self.save(now_ms);
        }
    }

    fn snapshot(&mut self, now_ms: i64) -> Value {
        self.ensure_loaded();
        self.prune_snapshot(now_ms)
    }

    /// 快照前先在内存视图上过滤过期条目（不改落盘文件）。
    fn prune_snapshot(&self, now_ms: i64) -> Value {
        let rests: HashMap<String, HashMap<String, RestEntry>> = self
            .rests
            .iter()
            .map(|(source_id, members)| {
                let kept: HashMap<String, RestEntry> = members
                    .iter()
                    .filter(|(_, entry)| entry.until.saturating_mul(1000) > now_ms)
                    .map(|(member, entry)| (member.clone(), entry.clone()))
                    .collect();
                (source_id.clone(), kept)
            })
            .filter(|(_, members)| !members.is_empty())
            .collect();
        json!({ "version": 1, "rests": rests })
    }
}

fn chrono_now_ms() -> i64 {
    config::now_ms()
}

/// 进程内全局台账：**绑定加载时使用的路径**。
///
/// `rests_file()` 随 `BUDDY_SWITCH_HOME` 变化（便携部署切换 / 单测用
/// `HomeOverrideGuard` 把 home 指到临时目录）；若只有一个不带路径的
/// `RestStore`，第一次调用时的目录会被终身缓存：
/// - 后续 home 切换后仍读写旧目录（测试里是已被删除的临时目录，写盘把它又建出来）；
/// - 读到的还是上一个 home 的冷却快照。
///
/// 因此每次操作前比对当前 [`rests_file`]，路径变了就按新路径重建台账。
struct GlobalStore {
    path: PathBuf,
    store: RestStore,
}

impl GlobalStore {
    fn new(path: PathBuf) -> Self {
        let store = RestStore::load(path.clone());
        Self { path, store }
    }
}

fn global_store() -> &'static Mutex<GlobalStore> {
    static GLOBAL: OnceLock<Mutex<GlobalStore>> = OnceLock::new();
    GLOBAL.get_or_init(|| Mutex::new(GlobalStore::new(rests_file())))
}

/// 在当前 home 对应的全局台账上执行一次操作（必要时切到新路径）。
fn with_global_store<T>(f: impl FnOnce(&mut RestStore) -> T) -> T {
    let current = rests_file();
    let mut guard = global_store()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.path != current {
        guard.path = current.clone();
        guard.store = RestStore::load(current);
    }
    f(&mut guard.store)
}

/// 台账文件路径（`config::store_dir()/gateway_rests.json`）。
pub fn rests_file() -> PathBuf {
    config::store_dir().join("gateway_rests.json")
}

/// 记录一次失败；返回恢复时刻（秒）。
pub fn note_failure(
    source_id: &str,
    member: &str,
    reason: RestReason,
    retry_after_secs: Option<u64>,
    now_ms: i64,
) -> i64 {
    with_global_store(|store| {
        store.note_failure(source_id, member, reason, retry_after_secs, now_ms)
    })
}

/// 记录一次成功：删除该成员的冷却条目（存在才落盘）。
pub fn note_success(source_id: &str, member: &str) {
    with_global_store(|store| store.note_success(source_id, member, chrono_now_ms()));
}

/// 未过期的恢复时刻（毫秒）；已过期 / 无记录返回 `None`。
pub fn rest_until_ms(source_id: &str, member: &str, now_ms: i64) -> Option<i64> {
    with_global_store(|store| store.rest_until_ms(source_id, member, now_ms))
}

/// 该来源下全部未过期成员 → 恢复时刻（毫秒）。
pub fn resting_until_ms(source_id: &str, now_ms: i64) -> HashMap<String, i64> {
    with_global_store(|store| store.resting_until_ms(source_id, now_ms))
}

/// 该来源下恢复时刻最早的未过期成员。
pub fn earliest_resting_ms(source_id: &str, now_ms: i64) -> Option<(String, i64)> {
    with_global_store(|store| store.earliest_resting_ms(source_id, now_ms))
}

/// 清掉单个成员的冷却条目。
pub fn clear_member(source_id: &str, member: &str) {
    with_global_store(|store| store.clear_member(source_id, member, chrono_now_ms()));
}

/// 清掉整个来源的冷却条目。
pub fn clear_source(source_id: &str) {
    with_global_store(|store| store.clear_source(source_id, chrono_now_ms()));
}

/// 清空全部冷却条目。
pub fn clear_all() {
    with_global_store(|store| store.clear_all(chrono_now_ms()));
}

/// 台账快照（`{ version, rests }` 形状；已过期条目不出现）。
pub fn snapshot() -> Value {
    with_global_store(|store| store.snapshot(chrono_now_ms()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> RestStore {
        let dir = tempfile::tempdir().expect("tempdir");
        RestStore::load(dir.path().join("gateway_rests.json"))
    }

    #[test]
    fn rate_limit_ladder_grows_to_window_cap() {
        let now = 1_000_000;
        let mut prev: Option<RestEntry> = None;
        let expected_ladder = [60, 120, 240, 480, 960, 1800];
        for (level, &ladder) in expected_ladder.iter().enumerate() {
            let entry = compute_rest(prev.as_ref(), RestReason::RateLimit, None, now);
            assert_eq!(entry.level, (level + 1) as u32);
            assert_eq!(entry.until, now + ladder, "level {} 阶梯应为 {ladder}", level + 1);
            prev = Some(entry);
        }
        // 再失败：等级封顶 6，窗口封顶 1800。
        let capped = compute_rest(prev.as_ref(), RestReason::RateLimit, None, now);
        assert_eq!(capped.level, 6);
        assert_eq!(capped.until, now + 1800);
    }

    #[test]
    fn retry_after_takes_max_and_clamps_to_bounds() {
        let now = 1_000_000;
        // retry_after 大于阶梯 ⇒ 取 retry_after；超上限钳到 1800。
        let high = compute_rest(None, RestReason::RateLimit, Some(3000), now);
        assert_eq!(high.until, now + 1800);
        // retry_after 小于阶梯 ⇒ 取阶梯（下限钳位 5 只在 retry_after 高于阶梯时才可能生效）。
        let low = compute_rest(None, RestReason::RateLimit, Some(2), now);
        assert_eq!(low.until, now + 60);
        // retry_after 落在阶梯之上 ⇒ 取 retry_after。
        let mid = compute_rest(None, RestReason::RateLimit, Some(100), now);
        assert_eq!(mid.until, now + 100);
        // 已有高等级：retry_after 小于阶梯 ⇒ 取阶梯（level 3 → level 4，阶梯 480）。
        let prev = RestEntry { until: now + 999, level: 3, reason: "rate_limit".into() };
        let below = compute_rest(Some(&prev), RestReason::RateLimit, Some(30), now);
        assert_eq!(below.until, now + 480);
    }

    #[test]
    fn quota_fixed_window_does_not_increment() {
        let now = 1_000_000;
        let prev = RestEntry { until: now + 999, level: 6, reason: "rate_limit".into() };
        let entry = compute_rest(Some(&prev), RestReason::Quota, None, now);
        assert_eq!(entry.level, 1);
        assert_eq!(entry.until, now + 1800);
        assert_eq!(entry.reason, "quota");
    }

    #[test]
    fn rate_limit_after_quota_restarts_ladder_at_level_one() {
        let now = 1_000_000;
        let prev = RestEntry { until: now + 999, level: 1, reason: "quota".into() };
        let entry = compute_rest(Some(&prev), RestReason::RateLimit, None, now);
        assert_eq!(entry.level, 1, "quota 不接续 rate-limit 阶梯");
        assert_eq!(entry.until, now + 60);
        assert_eq!(entry.reason, "rate_limit");
    }

    #[test]
    fn global_store_switches_path_when_home_changes() {
        let dir_a = tempfile::tempdir().expect("tempdir a");
        let dir_b = tempfile::tempdir().expect("tempdir b");
        // 临时 home 需要 `.buddy-switch` 外的真实目录；HomeOverrideGuard 要求目录存在。
        {
            let _guard = config::HomeOverrideGuard::set(dir_a.path());
            let until = note_failure("src-home", "m1", RestReason::Quota, None, 1_000_000);
            assert!(until > 0);
            assert!(rests_file().exists(), "A 目录应落盘");
            assert_eq!(rest_until_ms("src-home", "m1", 1_000_000), Some(until * 1000));
        }
        // 换 home 后必须按新路径重新加载：不得读到 A 的缓存，也不得把 B 写进 A。
        {
            let _guard = config::HomeOverrideGuard::set(dir_b.path());
            assert_eq!(
                rest_until_ms("src-home", "m1", 1_000_000),
                None,
                "新 home 的台账不得继承上一个 home 的冷却快照"
            );
            let until_b = note_failure("src-home", "m2", RestReason::Quota, None, 2_000_000);
            assert!(until_b > 0);
            assert!(rests_file().exists(), "B 目录应落盘");
        }
        {
            let _guard = config::HomeOverrideGuard::set(dir_a.path());
            assert!(rest_until_ms("src-home", "m2", 2_000_000).is_none(), "m2 只属于 B");
            assert!(rest_until_ms("src-home", "m1", 1_000_000).is_some(), "A 的 m1 仍在");
        }
    }

    #[test]
    fn success_clears_entry_and_expired_are_pruned_on_write() {
        let mut store = temp_store();
        let now_ms = 1_000_000;
        let until = store.note_failure("src-a", "mem-1", RestReason::RateLimit, None, now_ms);
        assert!(until > 0);
        assert_eq!(store.rest_until_ms("src-a", "mem-1", now_ms), Some(until * 1000));

        // 成功 ⇒ 条目被删。
        assert!(store.note_success("src-a", "mem-1", now_ms));
        assert!(store.rest_until_ms("src-a", "mem-1", now_ms).is_none());

        // 重新记一条（quota，固定 1800），过期后写盘清理。
        let quota_until = store.note_failure("src-a", "mem-1", RestReason::Quota, None, now_ms);
        let expired_ms = (quota_until + 1) * 1000;
        store.save(expired_ms);
        assert!(store.rest_until_ms("src-a", "mem-1", expired_ms).is_none());
        assert!(store.rests.is_empty(), "写盘时应清掉已过期条目");
    }

    #[test]
    fn persistence_roundtrip_via_temp_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("gateway_rests.json");
        {
            let mut store = RestStore::load(path.clone());
            store.note_failure("src-b", "mem-2", RestReason::Quota, None, 1_000_000);
            assert!(path.exists(), "落盘文件应存在");
        }
        // 新实例从同一文件加载。
        let mut reopened = RestStore::load(path);
        assert_eq!(
            reopened.rest_until_ms("src-b", "mem-2", 1_000_000),
            Some((1_000_000 / 1000 + 1800) * 1000)
        );
        let snap = reopened.snapshot(1_000_000);
        assert_eq!(snap["version"], 1);
        assert!(snap["rests"]["src-b"]["mem-2"].is_object());
    }

    #[test]
    fn earliest_resting_picks_minimum_until() {
        let mut store = temp_store();
        let now_ms = 1_000_000;
        store.note_failure("src-c", "slow", RestReason::Quota, None, now_ms);
        store.note_failure("src-c", "fast", RestReason::RateLimit, None, now_ms);
        let earliest = store.earliest_resting_ms("src-c", now_ms).expect("应有冷却成员");
        assert_eq!(earliest.0, "fast");
        assert!(earliest.1 <= now_ms + 1800 * 1000);

        store.clear_member("src-c", "fast", now_ms);
        let after = store.earliest_resting_ms("src-c", now_ms).expect("slow 仍在");
        assert_eq!(after.0, "slow");
        store.clear_source("src-c", now_ms);
        assert!(store.earliest_resting_ms("src-c", now_ms).is_none());
    }
}
