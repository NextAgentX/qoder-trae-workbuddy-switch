//! P4 B5 · 上游熔断器（进程内状态机，不落盘）。
//!
//! ## 状态机
//!
//! ```text
//! Closed --(连续失败 >= failure_threshold)--> Open(until = now + cooldown)
//! Open   --(now >= until)------------------> HalfOpen
//! HalfOpen --(连续成功 >= half_open_successes)--> Closed
//! HalfOpen --(任一失败)--------------------> Open(until = now + cooldown)
//! ```
//!
//! 默认 **关闭**（[`CircuitBreakerConfig::enabled`] = false）——既有的换号 / 降级行为零变化；
//! 开启后按来源 id 记状态，键为 `SourceSpec.id`（统一网关内唯一），失败判据沿用
//! `unified::routes::retryable_status`（5xx / 429 / 超时类），成功判据为 2xx。
//!
//! ## 边界
//!
//! - 仅内存：进程重启后全部 Closed（不持久化，避免旧故障长期挡住请求）；
//! - 全部来源都熔断时调用方 **fail-open** 仍试主目标（熔断器不应让网关整体不可用）；
//! - 流式中途失败不计入（首字节前失败才计入；流中断由既有 failover 处理）。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

/// 熔断器配置（`UnifiedGatewayConfig.circuit_breaker`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CircuitBreakerConfig {
    /// 总开关（默认 **关**）。
    #[serde(default)]
    pub enabled: bool,
    /// 连续失败多少打开（默认 4）。
    #[serde(default = "default_failure_threshold")]
    pub failure_threshold: u32,
    /// 半开态连续成功多少关闭（默认 2）。
    #[serde(default = "default_half_open_successes")]
    pub half_open_successes: u32,
    /// 打开后的冷却（毫秒；默认 60s）。
    #[serde(default = "default_cooldown_ms")]
    pub cooldown_ms: i64,
}

fn default_failure_threshold() -> u32 {
    4
}
fn default_half_open_successes() -> u32 {
    2
}
fn default_cooldown_ms() -> i64 {
    60_000
}

impl Default for CircuitBreakerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            failure_threshold: default_failure_threshold(),
            half_open_successes: default_half_open_successes(),
            cooldown_ms: default_cooldown_ms(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Closed { failures: u32 },
    Open { until_ms: i64 },
    HalfOpen { successes: u32 },
}

struct Entry {
    state: State,
}

fn registry() -> &'static Mutex<HashMap<String, Entry>> {
    static REGISTRY: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 当前毫秒时间戳（调用方与单测共用）。
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// 是否允许尝试该来源。关闭态恒 `true`；冷却到期的 Open 会先转 HalfOpen。
pub fn allow(key: &str, now_ms: i64, config: &CircuitBreakerConfig) -> bool {
    if !config.enabled {
        return true;
    }
    let mut guard = registry().lock().unwrap_or_else(|error| error.into_inner());
    let entry = guard.entry(key.to_string()).or_insert(Entry {
        state: State::Closed { failures: 0 },
    });
    match entry.state {
        State::Closed { .. } => true,
        State::Open { until_ms } => {
            if now_ms >= until_ms {
                entry.state = State::HalfOpen { successes: 0 };
                true
            } else {
                false
            }
        }
        State::HalfOpen { .. } => true,
    }
}

/// 记录一次成功（2xx）。HalfOpen 累计成功达到阈值 → Closed；Open 态下的迟到成功忽略。
pub fn record_success(key: &str, config: &CircuitBreakerConfig) {
    if !config.enabled {
        return;
    }
    let mut guard = registry().lock().unwrap_or_else(|error| error.into_inner());
    let entry = guard.entry(key.to_string()).or_insert(Entry {
        state: State::Closed { failures: 0 },
    });
    entry.state = match entry.state {
        State::Closed { .. } => State::Closed { failures: 0 },
        State::HalfOpen { successes } => {
            let successes = successes.saturating_add(1);
            if successes >= config.half_open_successes.max(1) {
                State::Closed { failures: 0 }
            } else {
                State::HalfOpen { successes }
            }
        }
        open @ State::Open { .. } => open,
    };
}

/// 记录一次可重试失败。Closed 连续达到阈值 → Open；HalfOpen 任一失败 → Open。
pub fn record_failure(key: &str, now_ms: i64, config: &CircuitBreakerConfig) {
    if !config.enabled {
        return;
    }
    let mut guard = registry().lock().unwrap_or_else(|error| error.into_inner());
    let entry = guard.entry(key.to_string()).or_insert(Entry {
        state: State::Closed { failures: 0 },
    });
    let until = now_ms.saturating_add(config.cooldown_ms.max(1));
    entry.state = match entry.state {
        State::Closed { failures } => {
            let failures = failures.saturating_add(1);
            if failures >= config.failure_threshold.max(1) {
                State::Open { until_ms: until }
            } else {
                State::Closed { failures }
            }
        }
        State::HalfOpen { .. } => State::Open { until_ms: until },
        State::Open { .. } => State::Open { until_ms: until },
    };
}

/// 当前状态快照（诊断 / 单测）：`closed` / `open` / `half-open`。
pub fn state_of(key: &str, now_ms: i64, _config: &CircuitBreakerConfig) -> &'static str {
    let mut guard = registry().lock().unwrap_or_else(|error| error.into_inner());
    let Some(entry) = guard.get_mut(key) else {
        return "closed";
    };
    match entry.state {
        State::Closed { .. } => "closed",
        State::Open { until_ms } => {
            if now_ms >= until_ms {
                entry.state = State::HalfOpen { successes: 0 };
                "half-open"
            } else {
                "open"
            }
        }
        State::HalfOpen { .. } => "half-open",
    }
}

/// 单测重置（仅测试构建可用）。
#[cfg(test)]
pub fn reset_for_tests() {
    registry()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled() -> CircuitBreakerConfig {
        CircuitBreakerConfig {
            enabled: true,
            ..Default::default()
        }
    }

    /// 4 次失败打开 → 冷却期内拒绝 → 冷却后半开 → 2 次成功关闭。
    #[test]
    fn opens_after_four_failures_and_closes_after_two_half_open_successes() {
        reset_for_tests();
        let config = enabled();
        let key = "test-source-open-close";
        assert!(allow(key, 0, &config), "初始 Closed 放行");
        for index in 0..3 {
            record_failure(key, index, &config);
            assert!(allow(key, index, &config), "未达阈值仍放行（第 {index} 次）");
        }
        record_failure(key, 3, &config);
        assert!(!allow(key, 4, &config), "第 4 次失败后必须打开");
        assert_eq!(state_of(key, 4, &config), "open");

        // 冷却 60s 后半开（最后一条失败在 3ms，冷却到 60003ms）；半开允许探测。
        assert!(allow(key, 60_010, &config), "冷却到期转半开并放行");
        assert_eq!(state_of(key, 60_010, &config), "half-open");
        record_success(key, &config);
        assert!(allow(key, 60_011, &config), "半开第 1 次成功仍保持探测");
        record_success(key, &config);
        assert_eq!(state_of(key, 60_012, &config), "closed", "2 次成功关闭");
    }

    /// 半开态任一失败立即重新打开（冷却重新计时）。
    #[test]
    fn half_open_failure_reopens() {
        reset_for_tests();
        let config = enabled();
        let key = "test-source-half-open-failure";
        for index in 0..4 {
            record_failure(key, index, &config);
        }
        assert!(!allow(key, 10, &config));
        assert!(allow(key, 60_010, &config), "冷却后进入半开");
        record_failure(key, 60_011, &config);
        assert!(!allow(key, 60_012, &config), "半开失败必须重新打开");
        assert!(allow(key, 120_020, &config), "再次冷却后重新半开");
    }

    /// 关闭态（默认）恒放行，不记录任何状态。
    #[test]
    fn disabled_config_is_always_allow() {
        reset_for_tests();
        let config = CircuitBreakerConfig::default();
        let key = "test-source-disabled";
        for index in 0..10 {
            record_failure(key, index, &config);
        }
        assert!(allow(key, 0, &config));
        assert_eq!(state_of(key, 0, &config), "closed");
    }

    /// 连续成功清零失败计数（Closed 态不会误打开）。
    #[test]
    fn success_resets_failure_streak() {
        reset_for_tests();
        let config = enabled();
        let key = "test-source-reset-streak";
        for index in 0..3 {
            record_failure(key, index, &config);
        }
        record_success(key, &config);
        for index in 3..6 {
            record_failure(key, index, &config);
        }
        assert!(allow(key, 6, &config), "成功清零后重新计数，不应打开");
        assert_eq!(state_of(key, 6, &config), "closed");
    }
}
