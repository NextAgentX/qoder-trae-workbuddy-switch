//! 网关健壮性策略面（方向 C5）。
//!
//! 本模块只承载**纯判定与常量**，便于用故障注入用例逐条钉住：
//!
//! - **请求体上限**：超限给明确 413（`payload_too_large`），不把大 body 读进内存；
//! - **超时拆分**：连接 / 响应头 / 非流式正文 / 流式 idle 四段分开归类，对外给
//!   机器可读原因，不混写成一句笼统的「超时」；
//! - **长流 keepalive**：SSE 间隔发心跳帧，默认 15s；
//! - **错误信封脱敏**：出站文案经 `runtime_log::redact` 剥除凭据键值，
//!   `backup::contains_credential_key` 复核 0 命中。
//!
//! 实际的网络 / 流执行在 `routes::relay`、`protocol::usage_tap`；这里只固化判据与
//! 默认值，避免各处硬编码漂移。

use buddy_switch_core::modules::runtime_log;
use std::time::Duration;

/// 缺省请求体上限（字节）。
///
/// **单一来源**：以 [`crate::state::DEFAULT_MAX_BODY_MB`] 为准换算，避免两处常量
/// 各自漂移出不一致的上限（历史上曾出现 256MB 与 64MB 两个口径）。
pub const DEFAULT_MAX_BODY_BYTES: u64 = (crate::state::DEFAULT_MAX_BODY_MB as u64) * 1024 * 1024;

/// SSE 长流心跳间隔（秒）。
pub const KEEPALIVE_PING_INTERVAL_SECS: u64 = 15;

/// 连接建立超时（秒）。
pub const CONNECT_TIMEOUT_SECS: u64 = 30;
/// 等待上游响应头超时（秒）。
pub const HEADER_TIMEOUT_SECS: u64 = 60;
/// 非流式正文读取 idle 超时（秒）。
pub const BODY_IDLE_TIMEOUT_SECS: u64 = 60;
/// 流式相邻 chunk idle 超时（秒）。
pub const STREAM_IDLE_TIMEOUT_SECS: u64 = 60;

/// 连接建立超时（`reqwest::connect_timeout`）。
pub fn connect_timeout() -> Duration {
    Duration::from_secs(CONNECT_TIMEOUT_SECS)
}
/// 等待上游响应头超时（首帧 peek 闸门口径）。
pub fn header_timeout() -> Duration {
    Duration::from_secs(HEADER_TIMEOUT_SECS)
}
/// 非流式正文 idle 超时。
pub fn body_idle_timeout() -> Duration {
    Duration::from_secs(BODY_IDLE_TIMEOUT_SECS)
}
/// 流式相邻 chunk idle 超时（`relay::stream_with_idle_timeout` 口径）。
pub fn stream_idle_timeout() -> Duration {
    Duration::from_secs(STREAM_IDLE_TIMEOUT_SECS)
}
/// SSE 长流心跳间隔（keepalive ping）。
pub fn keepalive_interval() -> Duration {
    Duration::from_secs(KEEPALIVE_PING_INTERVAL_SECS)
}

/// 超限 / 可放行的请求体判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyVerdict {
    /// 未超限，可继续读取。
    Ok,
    /// 超限；附带 `(上限字节, 实际字节)`。
    TooLarge { limit: u64, actual: u64 },
}

impl BodyVerdict {
    /// 按字节数判定。`limit == 0` 视为不限。
    pub fn classify(actual: u64, limit: u64) -> Self {
        if limit > 0 && actual > limit {
            BodyVerdict::TooLarge { limit, actual }
        } else {
            BodyVerdict::Ok
        }
    }

    /// 机器可读原因码（对外错误信封使用）。
    pub fn reason(self) -> Option<&'static str> {
        match self {
            BodyVerdict::Ok => None,
            BodyVerdict::TooLarge { .. } => Some("payload_too_large"),
        }
    }
}

/// 超时发生的阶段（四段分开，便于对外分别归类与看板统计）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeoutPhase {
    /// 连接建立阶段。
    Connect,
    /// 等待响应头阶段。
    Header,
    /// 非流式正文读取阶段。
    BodyIdle,
    /// 流式相邻 chunk idle 阶段。
    StreamIdle,
}

impl TimeoutPhase {
    /// 机器可读原因码。
    pub fn reason(self) -> &'static str {
        match self {
            TimeoutPhase::Connect => "timeout_connect",
            TimeoutPhase::Header => "timeout_header",
            TimeoutPhase::BodyIdle => "timeout_body",
            TimeoutPhase::StreamIdle => "timeout_stream_idle",
        }
    }

    /// 从原因码还原；未知返回 `None`。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "timeout_connect" => Some(TimeoutPhase::Connect),
            "timeout_header" => Some(TimeoutPhase::Header),
            "timeout_body" => Some(TimeoutPhase::BodyIdle),
            "timeout_stream_idle" => Some(TimeoutPhase::StreamIdle),
            _ => None,
        }
    }

    /// 该阶段的缺省超时（秒）。
    pub fn default_secs(self) -> u64 {
        match self {
            TimeoutPhase::Connect => CONNECT_TIMEOUT_SECS,
            TimeoutPhase::Header => HEADER_TIMEOUT_SECS,
            TimeoutPhase::BodyIdle => BODY_IDLE_TIMEOUT_SECS,
            TimeoutPhase::StreamIdle => STREAM_IDLE_TIMEOUT_SECS,
        }
    }
}

/// 流中断的归类（对端关闭 / 客户端断开 / 上游报错断流）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamBreak {
    /// 上游正常结束（`[DONE]` 或 body 读完）。
    Completed,
    /// 流被对端提前关闭（未收到结束标记）。
    ClosedEarly,
    /// 客户端主动断开（下游不再消费）。
    ClientAborted,
}

impl StreamBreak {
    /// 机器可读原因码。
    pub fn reason(self) -> &'static str {
        match self {
            StreamBreak::Completed => "completed",
            StreamBreak::ClosedEarly => "stream_closed_early",
            StreamBreak::ClientAborted => "client_aborted",
        }
    }
}

/// 出站错误文案脱敏：先 `redact` 剥除凭据键值。
///
/// 脱敏口径与 `logging::request_failure_detail` 一致：凭据值替换为 `<redacted>`，
/// 键名标签可保留；调用方不得再把原始上游凭据值带出网关。
pub fn sanitize_error_message(raw: &str) -> String {
    runtime_log::redact(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── 故障注入：413 ────────────────────────────────────────────────

    #[test]
    fn body_too_large_classifies_413_with_machine_reason() {
        let verdict = BodyVerdict::classify(DEFAULT_MAX_BODY_BYTES + 1, DEFAULT_MAX_BODY_BYTES);
        assert_eq!(
            verdict,
            BodyVerdict::TooLarge {
                limit: DEFAULT_MAX_BODY_BYTES,
                actual: DEFAULT_MAX_BODY_BYTES + 1,
            }
        );
        assert_eq!(verdict.reason(), Some("payload_too_large"));
    }

    #[test]
    fn body_at_or_under_limit_is_ok() {
        assert_eq!(
            BodyVerdict::classify(DEFAULT_MAX_BODY_BYTES, DEFAULT_MAX_BODY_BYTES),
            BodyVerdict::Ok
        );
        assert_eq!(
            BodyVerdict::classify(1024, DEFAULT_MAX_BODY_BYTES).reason(),
            None
        );
        // limit == 0 视为不限。
        assert_eq!(BodyVerdict::classify(u64::MAX, 0), BodyVerdict::Ok);
    }

    // ── 故障注入：超时（四段分别归类）─────────────────────────────────

    #[test]
    fn timeout_phases_round_trip_to_machine_codes() {
        for phase in [
            TimeoutPhase::Connect,
            TimeoutPhase::Header,
            TimeoutPhase::BodyIdle,
            TimeoutPhase::StreamIdle,
        ] {
            assert_eq!(TimeoutPhase::parse(phase.reason()), Some(phase));
            assert!(phase.default_secs() > 0);
        }
        assert!(TimeoutPhase::parse("nope").is_none());
    }

    #[test]
    fn timeout_reasons_are_distinct_per_phase() {
        let reasons = [
            TimeoutPhase::Connect.reason(),
            TimeoutPhase::Header.reason(),
            TimeoutPhase::BodyIdle.reason(),
            TimeoutPhase::StreamIdle.reason(),
        ];
        let unique: std::collections::HashSet<_> = reasons.iter().collect();
        assert_eq!(unique.len(), 4, "四段超时原因码不得合并");
    }

    // ── 故障注入：流中断 ──────────────────────────────────────────────

    #[test]
    fn stream_break_reasons_distinguish_early_close_and_client_abort() {
        assert_eq!(StreamBreak::ClosedEarly.reason(), "stream_closed_early");
        assert_eq!(StreamBreak::ClientAborted.reason(), "client_aborted");
        assert_eq!(StreamBreak::Completed.reason(), "completed");
    }

    // ── 故障注入：进程 kill / 无响应 → 脱敏后不得带出凭据 ────────────────

    #[test]
    fn sanitized_error_drops_upstream_credential_material() {
        let raw =
            "upstream 500; Authorization: Bearer sk-secret-123456; refresh_token=rt-secret-9876";
        let sanitized = sanitize_error_message(raw);
        assert!(!sanitized.contains("sk-secret-123456"));
        assert!(!sanitized.contains("rt-secret-9876"));
        assert!(sanitized.contains("<redacted>"));
        // 原始凭据值必须 0 命中；键名标签按脱敏口径可保留。
        assert!(
            buddy_switch_core::modules::backup::CREDENTIAL_KEYS
                .iter()
                .all(|key| !sanitized.contains(&format!("{key}=sk-secret"))),
            "不得残留带凭据值的键"
        );
    }

    #[test]
    fn sanitize_preserves_non_credential_upstream_reason() {
        let raw = "code=11128 unapproved channel; api_key=leaked-value";
        let sanitized = sanitize_error_message(raw);
        assert!(sanitized.contains("code=11128 unapproved channel"));
        assert!(!sanitized.contains("leaked-value"));
    }

    #[test]
    fn keepalive_interval_is_fifteen_seconds() {
        assert_eq!(KEEPALIVE_PING_INTERVAL_SECS, 15);
        assert_eq!(keepalive_interval(), Duration::from_secs(15));
    }

    #[test]
    fn timeout_durations_match_constants() {
        assert_eq!(connect_timeout(), Duration::from_secs(CONNECT_TIMEOUT_SECS));
        assert_eq!(header_timeout(), Duration::from_secs(HEADER_TIMEOUT_SECS));
        assert_eq!(
            body_idle_timeout(),
            Duration::from_secs(BODY_IDLE_TIMEOUT_SECS)
        );
        assert_eq!(
            stream_idle_timeout(),
            Duration::from_secs(STREAM_IDLE_TIMEOUT_SECS)
        );
    }
}
