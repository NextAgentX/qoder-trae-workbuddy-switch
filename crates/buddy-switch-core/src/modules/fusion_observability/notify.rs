//! FP-28 · 多渠道通知治理状态机（MG-27-01）。
//!
//! 纯逻辑层：去重窗口抑制、跨午夜静默时段、每渠道令牌桶限速、重试退避决策。
//! 出站发送（HTTP / Bark / Telegram 等）由宿主接线，本模块只做**决策与持久化状态**。
//!
//! # 上游源码锚点（magpie 固定快照 `1161d7fa`，只读）
//!
//! - `internal/chatpush/chatpush.go:1-12`：7 个推送渠道（Telegram / Discord /
//!   Pushover / DingTalk / ServerChan / Ntfy + Bark）；token / webhook / secret
//!   属机密，错误文案不得回带。
//! - `internal/chatpush/chatpush.go:77-88`：各渠道文本长度上限（Telegram 4096、
//!   Discord 2000、Pushover title 250 / message 1024、DingTalk/ServerChan 4096、
//!   ntfy title 1024 / message 4096 / JSON 8192）。
//! - `internal/chatpush/chatpush.go:349-353`：DingTalk 加签 HMAC-SHA256 + base64
//!   （签名在宿主渠道适配器实现，本状态机不持有 secret）。
//! - `internal/gui/bark_daily.go:20-23`：摘要推送宽限 6h、失败重试 15min。
//! - `internal/otlp/otel.go:411-416,424`：429 / 5xx 可重试、`Retry-After` 优先、
//!   退避封顶 60s、最多 3 次——通知重试分类复用同一口径。

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::err::ObsError;
use super::otlp::{classify_status, retry_delay_secs, RetryClass};
use super::persist;

// ───────────────────────────── 渠道 / 级别 ─────────────────────────────

/// 通知渠道（与上游 7 个具名通道一一对应）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChannelKind {
    Bark,
    Telegram,
    Discord,
    Pushover,
    DingTalk,
    ServerChan,
    Ntfy,
}

impl ChannelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChannelKind::Bark => "bark",
            ChannelKind::Telegram => "telegram",
            ChannelKind::Discord => "discord",
            ChannelKind::Pushover => "pushover",
            ChannelKind::DingTalk => "dingtalk",
            ChannelKind::ServerChan => "serverchan",
            ChannelKind::Ntfy => "ntfy",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "bark" => ChannelKind::Bark,
            "telegram" => ChannelKind::Telegram,
            "discord" => ChannelKind::Discord,
            "pushover" => ChannelKind::Pushover,
            "dingtalk" => ChannelKind::DingTalk,
            "serverchan" => ChannelKind::ServerChan,
            "ntfy" => ChannelKind::Ntfy,
            _ => return None,
        })
    }
}

/// 告警级别。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

impl Severity {
    pub fn from_str(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "info" => Severity::Info,
            "warning" | "warn" => Severity::Warning,
            "critical" | "crit" => Severity::Critical,
            _ => return None,
        })
    }
}

/// 一条待治理通知。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationEvent {
    /// 去重键（同一告警的重复上报共用）。
    pub dedup_key: String,
    pub title: String,
    pub body: String,
    pub severity: Severity,
    pub channel: ChannelKind,
    pub occurred_unix: i64,
}

// ───────────────────────────── 静默时段 ─────────────────────────────

/// 静默时段（支持跨午夜；星期掩码 bit0=Mon … bit6=Sun）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuietHours {
    pub enabled: bool,
    /// 起始分钟（0..=1439）。
    pub start_minute: u32,
    /// 结束分钟（0..=1439）；`end <= start` 表示跨午夜。
    pub end_minute: u32,
    /// 星期掩码（bit0=Mon … bit6=Sun）。
    pub days: u8,
    /// Critical 是否穿透静默时段。
    pub critical_passthrough: bool,
}

impl Default for QuietHours {
    fn default() -> Self {
        QuietHours {
            enabled: true,
            start_minute: 22 * 60,
            end_minute: 7 * 60,
            days: 0b1111111,
            critical_passthrough: true,
        }
    }
}

impl QuietHours {
    /// `minute` 为当日分钟（0..=1439），`weekday` 1=Mon … 7=Sun。
    pub fn is_active(&self, minute: u32, weekday: u8) -> bool {
        if !self.enabled {
            return false;
        }
        let bit = weekday.checked_sub(1).unwrap_or(0);
        if self.days & (1 << bit) == 0 {
            return false;
        }
        let in_window = if self.start_minute <= self.end_minute {
            minute >= self.start_minute && minute < self.end_minute
        } else {
            minute >= self.start_minute || minute < self.end_minute
        };
        in_window
    }

    /// 计算静默结束时刻（Unix 秒）。`now` / `minute` / `weekday` 确定当前位置；
    /// 跨午夜时结束落在次日。
    pub fn quiet_end_unix(&self, now: i64, minute: u32, weekday: u8) -> i64 {
        let day_secs = 86_400i64;
        let end_today = self.end_minute as i64 * 60;
        let now_in_day = minute as i64 * 60;
        let mut offset = end_today - now_in_day;
        if self.end_minute <= self.start_minute && minute >= self.start_minute {
            offset += day_secs;
        }
        if offset <= 0 {
            offset += day_secs;
        }
        let _ = weekday;
        now + offset
    }
}

// ───────────────────────────── 持久化状态 ─────────────────────────────

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct DedupEntry {
    first_unix: i64,
    last_unix: i64,
    suppressed: u64,
    last_sent_unix: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct BucketState {
    tokens: f64,
    last_unix: i64,
}

impl Default for BucketState {
    fn default() -> Self {
        BucketState {
            tokens: 1.0,
            last_unix: 0,
        }
    }
}

/// 可序列化的通知治理台账（去重记录 + 各渠道桶 + 计数）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GovernorState {
    dedup: BTreeMap<String, DedupEntry>,
    buckets: BTreeMap<String, BucketState>,
    sent_count: u64,
    suppressed_count: u64,
    deferred_count: u64,
}

/// 令牌桶配置（容量 + 每秒补充速率）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TokenBucketConfig {
    pub capacity: f64,
    pub refill_per_sec: f64,
}

impl Default for TokenBucketConfig {
    fn default() -> Self {
        TokenBucketConfig {
            capacity: 10.0,
            refill_per_sec: 1.0,
        }
    }
}

/// 重试策略（复用 OTLP 退避口径）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetryConfig {
    pub max_attempts: u32,
    pub base_delay_secs: u32,
    pub max_delay_secs: u32,
}

impl Default for RetryConfig {
    fn default() -> Self {
        RetryConfig {
            max_attempts: 3,
            base_delay_secs: 1,
            max_delay_secs: 60,
        }
    }
}

// ───────────────────────────── 决策 ─────────────────────────────

/// 治理决策结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DispatchDecision {
    /// 放行外发；`suppressed_in_window` 为窗口内被合并的重复条数。
    Send { suppressed_in_window: u64 },
    /// 窗口内重复，抑制外发。
    Suppress { reason: String, suppressed: u64 },
    /// 延迟到指定时刻再发（静默时段 / 限速）。
    Defer { until_unix: i64, reason: String },
}

/// 重试决策。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RetryDecision {
    Retry { delay_secs: u32 },
    Drop,
}

/// 通知治理器：纯状态机，内部锁保护并发同键只放行一个。
pub struct NotifyGovernor {
    state: Mutex<GovernorState>,
    dedup_window_secs: i64,
    quiet: QuietHours,
    buckets: BTreeMap<ChannelKind, TokenBucketConfig>,
    retry: RetryConfig,
}

impl NotifyGovernor {
    /// 构造治理器（空台账）。
    pub fn new(
        dedup_window_secs: i64,
        quiet: QuietHours,
        buckets: BTreeMap<ChannelKind, TokenBucketConfig>,
        retry: RetryConfig,
    ) -> Self {
        NotifyGovernor {
            state: Mutex::new(GovernorState::default()),
            dedup_window_secs,
            quiet,
            buckets,
            retry,
        }
    }

    /// 从持久化台账恢复（配置由调用方按当前设置注入）。
    pub fn from_state(
        state: GovernorState,
        dedup_window_secs: i64,
        quiet: QuietHours,
        buckets: BTreeMap<ChannelKind, TokenBucketConfig>,
        retry: RetryConfig,
    ) -> Self {
        NotifyGovernor {
            state: Mutex::new(state),
            dedup_window_secs,
            quiet,
            buckets,
            retry,
        }
    }

    /// 治理一条通知；`minute` / `weekday` 供静默时段判定（时钟由调用方注入）。
    pub fn decide(
        &self,
        ev: &NotificationEvent,
        minute: u32,
        weekday: u8,
        now: i64,
    ) -> DispatchDecision {
        let mut guard = self.state.lock().unwrap();

        // 1. 静默时段（Critical 可穿透）。
        let active = self.quiet.is_active(minute, weekday);
        if active && !(ev.severity == Severity::Critical && self.quiet.critical_passthrough) {
            let until = self.quiet.quiet_end_unix(now, minute, weekday);
            guard.deferred_count += 1;
            return DispatchDecision::Defer {
                until_unix: until,
                reason: "quiet_hours".to_string(),
            };
        }

        // 2. 去重窗口。
        let mut entry = guard
            .dedup
            .entry(ev.dedup_key.clone())
            .or_default()
            .clone();
        let in_window = now - entry.last_unix < self.dedup_window_secs && entry.last_unix > 0;
        if in_window {
            entry.suppressed += 1;
            let suppressed = entry.suppressed;
            guard.dedup.insert(ev.dedup_key.clone(), entry);
            guard.suppressed_count += 1;
            return DispatchDecision::Suppress {
                reason: "dedup_window".to_string(),
                suppressed,
            };
        }
        let suppressed_in_window = entry.suppressed;
        entry.first_unix = now;
        entry.last_unix = now;
        entry.suppressed = 0;
        entry.last_sent_unix = now;
        guard.dedup.insert(ev.dedup_key.clone(), entry);

        // 3. 每渠道令牌桶。
        let bucket_key = ev.channel.as_str().to_string();
        let config = self
            .buckets
            .get(&ev.channel)
            .cloned()
            .unwrap_or_default();
        let bucket = guard
            .buckets
            .entry(bucket_key)
            .or_insert_with(BucketState::default);
        let elapsed = (now - bucket.last_unix).max(0) as f64;
        let refill = elapsed * config.refill_per_sec.max(0.0);
        bucket.tokens = (bucket.tokens + refill).min(config.capacity.max(0.0));
        bucket.last_unix = now;

        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            guard.sent_count += 1;
            DispatchDecision::Send {
                suppressed_in_window,
            }
        } else {
            let missing = 1.0 - bucket.tokens;
            let wait = if config.refill_per_sec > 0.0 {
                (missing / config.refill_per_sec).ceil() as i64
            } else {
                self.dedup_window_secs.max(1)
            };
            guard.deferred_count += 1;
            DispatchDecision::Defer {
                until_unix: now + wait.max(1),
                reason: "rate_limited".to_string(),
            }
        }
    }

    /// 按出站结果规划重试；不可重试 / 成功 / 次数耗尽返回 [`RetryDecision::Drop`]。
    pub fn plan_retry(
        &self,
        status: u16,
        retry_after: Option<u32>,
        attempt: u32,
    ) -> RetryDecision {
        match classify_status(status) {
            RetryClass::Ok | RetryClass::NonRetryable => RetryDecision::Drop,
            RetryClass::Retryable => {
                let delay = retry_delay_secs(attempt, retry_after, self.retry.base_delay_secs);
                match delay {
                    Some(d) => RetryDecision::Retry {
                        delay_secs: d.min(self.retry.max_delay_secs),
                    },
                    None => RetryDecision::Drop,
                }
            }
        }
    }

    /// 读取当前台账快照。
    pub fn snapshot(&self) -> GovernorState {
        self.state.lock().unwrap().clone()
    }

    /// 原子写入台账 JSON（临时文件 + rename；损坏读取 fail-closed）。
    pub fn save_state(&self, path: &std::path::Path) -> Result<(), ObsError> {
        persist::write_json_atomic(path, &*self.state.lock().unwrap())
    }

    /// 从文件读取台账（损坏文件隔离到 `.corrupt-<ts>` 旁证）。
    pub fn load_state(path: &std::path::Path) -> Result<GovernorState, ObsError> {
        persist::read_json_failclosed(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn governor(window: i64) -> NotifyGovernor {
        let mut buckets = BTreeMap::new();
        buckets.insert(
            ChannelKind::Telegram,
            TokenBucketConfig {
                capacity: 100.0,
                refill_per_sec: 100.0,
            },
        );
        NotifyGovernor::new(
            window,
            QuietHours::default(),
            buckets,
            RetryConfig::default(),
        )
    }

    fn event(key: &str, severity: Severity) -> NotificationEvent {
        event_on(key, severity, ChannelKind::Telegram)
    }

    fn event_on(
        key: &str,
        severity: Severity,
        channel: ChannelKind,
    ) -> NotificationEvent {
        NotificationEvent {
            dedup_key: key.to_string(),
            title: "t".to_string(),
            body: "b".to_string(),
            severity,
            channel,
            occurred_unix: 0,
        }
    }

    #[test]
    fn first_event_sends_and_duplicates_are_suppressed_in_window() {
        let g = governor(60);
        let ev = event("k-1", Severity::Warning);
        match g.decide(&ev, 12 * 60, 1, 1_000) {
            DispatchDecision::Send { suppressed_in_window } => assert_eq!(suppressed_in_window, 0),
            other => panic!("expected Send, got {other:?}"),
        }
        for _ in 0..3 {
            match g.decide(&ev, 12 * 60, 1, 1_001) {
                DispatchDecision::Suppress { suppressed, .. } => assert!(suppressed >= 1),
                other => panic!("expected Suppress, got {other:?}"),
            }
        }
        // 窗口过后重发，附带上一轮被合并条数。
        match g.decide(&ev, 12 * 60, 1, 1_000 + 61) {
            DispatchDecision::Send { suppressed_in_window } => {
                assert_eq!(suppressed_in_window, 3);
            }
            other => panic!("expected Send, got {other:?}"),
        }
        let snap = g.snapshot();
        assert_eq!(snap.sent_count, 2);
        assert_eq!(snap.suppressed_count, 3);
    }

    #[test]
    fn quiet_hours_blocks_non_critical_and_critical_passes() {
        let quiet = QuietHours {
            enabled: true,
            start_minute: 22 * 60,
            end_minute: 7 * 60,
            days: 0b1111111,
            critical_passthrough: true,
        };
        let mut buckets = BTreeMap::new();
        buckets.insert(
            ChannelKind::Bark,
            TokenBucketConfig {
                capacity: 10.0,
                refill_per_sec: 1.0,
            },
        );
        let g = NotifyGovernor::new(60, quiet, buckets, RetryConfig::default());

        // 23:30 非 Critical → 延迟到静默结束。
        let ev = event("q", Severity::Warning);
        match g.decide(&ev, 23 * 60 + 30, 1, 1_000) {
            DispatchDecision::Defer { until_unix, reason } => {
                assert_eq!(reason, "quiet_hours");
                assert!(until_unix > 1_000);
            }
            other => panic!("expected Defer, got {other:?}"),
        }
        // 03:00 跨午夜仍在静默内。
        match g.decide(&ev, 3 * 60, 1, 1_000) {
            DispatchDecision::Defer { .. } => {}
            other => panic!("expected Defer, got {other:?}"),
        }
        // Critical 穿透。
        let crit = event("q-crit", Severity::Critical);
        match g.decide(&crit, 3 * 60, 1, 1_000) {
            DispatchDecision::Send { .. } => {}
            other => panic!("expected Send, got {other:?}"),
        }
        // 12:00 不在静默内。
        let day = event("q-day", Severity::Warning);
        match g.decide(&day, 12 * 60, 1, 1_000) {
            DispatchDecision::Send { .. } => {}
            other => panic!("expected Send, got {other:?}"),
        }
    }

    #[test]
    fn weekday_mask_blocks_off_day() {
        let quiet = QuietHours {
            enabled: true,
            start_minute: 0,
            end_minute: 1440,
            days: 0b0000010, // 仅周二
            critical_passthrough: false,
        };
        let g = NotifyGovernor::new(
            60,
            quiet,
            BTreeMap::new(),
            RetryConfig::default(),
        );
        // 周一（weekday=1）掩码未置位 → 不静默。
        match g.decide(&event("w", Severity::Info), 12 * 60, 1, 1) {
            DispatchDecision::Send { .. } => {}
            other => panic!("expected Send, got {other:?}"),
        }
    }

    #[test]
    fn token_bucket_defers_when_empty() {
        let mut buckets = BTreeMap::new();
        buckets.insert(
            ChannelKind::Ntfy,
            TokenBucketConfig {
                capacity: 1.0,
                refill_per_sec: 0.0,
            },
        );
        let g = NotifyGovernor::new(60, QuietHours {
            enabled: false,
            ..Default::default()
        }, buckets, RetryConfig::default());
        let ev = event_on("b", Severity::Info, ChannelKind::Ntfy);
        assert!(matches!(g.decide(&ev, 12 * 60, 1, 1), DispatchDecision::Send { .. }));
        let ev2 = event_on("b2", Severity::Info, ChannelKind::Ntfy);
        match g.decide(&ev2, 12 * 60, 1, 2) {
            DispatchDecision::Defer { reason, .. } => assert_eq!(reason, "rate_limited"),
            other => panic!("expected Defer, got {other:?}"),
        }
    }

    #[test]
    fn retry_plan_classifies_status() {
        let g = governor(60);
        assert!(matches!(g.plan_retry(200, None, 0), RetryDecision::Drop));
        assert!(matches!(g.plan_retry(403, None, 0), RetryDecision::Drop));
        match g.plan_retry(429, Some(7), 0) {
            RetryDecision::Retry { delay_secs } => assert_eq!(delay_secs, 7),
            other => panic!("expected Retry, got {other:?}"),
        }
        match g.plan_retry(503, None, 1) {
            RetryDecision::Retry { delay_secs } => assert!(delay_secs > 0),
            other => panic!("expected Retry, got {other:?}"),
        }
        assert!(matches!(g.plan_retry(503, None, 2), RetryDecision::Drop));
    }

    #[test]
    fn concurrent_same_key_only_one_send() {
        let g = std::sync::Arc::new(governor(60));
        let mut handles = Vec::new();
        for _ in 0..16 {
            let g = g.clone();
            handles.push(std::thread::spawn(move || {
                let ev = event("race-key", Severity::Warning);
                g.decide(&ev, 12 * 60, 1, 1_000)
            }));
        }
        let mut sends = 0u64;
        let mut suppresses = 0u64;
        for h in handles {
            match h.join().unwrap() {
                DispatchDecision::Send { .. } => sends += 1,
                DispatchDecision::Suppress { .. } => suppresses += 1,
                DispatchDecision::Defer { .. } => {}
            }
        }
        assert_eq!(sends, 1, "同键并发只应放行一个");
        assert_eq!(suppresses, 15);
    }

    #[test]
    fn state_roundtrip_and_corrupt_file_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notify.json");
        let g = governor(60);
        let _ = g.decide(&event("p", Severity::Info), 12 * 60, 1, 1);
        g.save_state(&path).unwrap();
        let loaded = NotifyGovernor::load_state(&path).unwrap();
        assert_eq!(loaded.sent_count, 1);

        std::fs::write(&path, "{ broken").unwrap();
        match NotifyGovernor::load_state(&path) {
            Err(ObsError::Corrupt { path: aside, .. }) => {
                assert!(aside.exists());
                assert!(!path.exists());
            }
            other => panic!("expected Corrupt, got {other:?}"),
        }
    }
}
