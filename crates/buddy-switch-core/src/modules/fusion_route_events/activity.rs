//! 路由活动（`routeActivity`）纯函数：上游 Magpie
//! `internal/gateway/route_events.go` 的 `activityOf` / `activityChange` 移植。
//!
//! 只保留对外允许的字段：路由 ID（base36，绝不用会话/账号/Key 指纹）、时间、
//! agent、provider、model、attempt、fallback、phase、status、failed、ms、ttft_ms；
//! 错误文本、会话、文件夹、账号等一律不进入活动结构。

use serde::{Deserialize, Serialize};

// ---- 阶段常量（上游 route_events.go 70–77 行）----

pub const PHASE_STARTED: &str = "started";
pub const PHASE_ATTEMPT: &str = "attempt";
pub const PHASE_RESPONDING: &str = "responding";
pub const PHASE_TRY_DONE: &str = "attempt_done";
pub const PHASE_DONE: &str = "done";
pub const PHASE_DROPPED: &str = "dropped";

// ---- 取消判定（上游 internal/usage/ledger.go 57–68 行）----

/// 上游 `StatusCanceled`：nginx 499，客户端关闭请求。
pub const STATUS_CANCELED: i32 = 499;
/// 上游 `AgentCanceled`：usage 日志记录的 agent 主动取消错误串。
pub const AGENT_CANCELED: &str = "the agent canceled the request";

/// `usage.CanceledBy(status, err)`：只有状态 499 且错误串恰好等于
/// `AgentCanceled` 才算 agent 主动取消；499 但别的错误（如 magpie 自己超时）
/// 仍是失败。
pub fn canceled_by(status: i32, err: &str) -> bool {
    status == STATUS_CANCELED && err == AGENT_CANCELED
}

// ---- 输入模型（对应上游 Route / Try / Weighed 的必要字段）----

/// 一次尝试（上游 `Try`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TryInput {
    /// 尝试所用 seat 的 ID（账号/Key 指纹），只用于匹配 provider，绝不外发。
    pub id: String,
    /// seat 上配置的模型。
    pub model: String,
    /// 实际应答时选用的模型（`tr.Served`）；非空时优先于 `model`。
    #[serde(default)]
    pub served: String,
    pub status: i32,
    #[serde(default)]
    pub millis: i64,
    /// 上游 `tr.TTFT`。
    #[serde(default)]
    pub ttft: i64,
    /// 上游 `tr.firstMs`：首内容到达距开始的毫秒数（TTFT 为 0 时兜底）。
    #[serde(default)]
    pub first_ms: i64,
    pub done: bool,
    #[serde(default)]
    pub error: String,
}

/// 候选 seat（上游 `Weighed`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SeatInput {
    /// seat ID（账号/Key 指纹），不外发。
    pub id: String,
    pub provider: String,
    pub model: String,
}

/// 一条路由（上游 `Route`）。`error` 仅参与失败判定，绝不序列化进活动。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RouteInput {
    pub id: i64,
    /// 上游 `time.Time`；内核层以 RFC3339 字符串承载。
    pub time: String,
    pub agent: String,
    #[serde(default)]
    pub tries: Vec<TryInput>,
    #[serde(default)]
    pub order: Vec<SeatInput>,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub status: i32,
    #[serde(default)]
    pub error: String,
    /// 路由是否已从 trace 移除（上游 `offFeed`）；为 true 时后续迟到更新不再上推送。
    #[serde(default)]
    pub off_feed: bool,
    /// 整体耗时（上游 `r.Millis`）。
    #[serde(default)]
    pub millis: i64,
}

// ---- 对外活动结构（上游 routeActivity，字段名与 omitempty 规则一一对应）----

/// 喂给 route-events 订阅者的路由活动快照。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct RouteActivity {
    pub id: String,
    pub time: String,
    pub agent: String,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub provider: String,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub model: String,
    pub attempt: i32,
    pub fallback: bool,
    pub phase: String,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub status: i32,
    #[serde(skip_serializing_if = "is_false")]
    pub failed: bool,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub ms: i64,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub ttft_ms: i64,
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}
fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}
fn is_false(v: &bool) -> bool {
    !v
}

/// 手写 base36 小写编码（上游 `strconv.FormatInt(r.ID, 36)`）。
/// 不依赖 `hex`/`rand` 等 crate。
pub fn format_base36(mut n: u64) -> String {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".to_string();
    }
    let mut out = String::new();
    while n > 0 {
        let rem = (n % 36) as usize;
        out.push(DIGITS[rem] as char);
        n /= 36;
    }
    out.chars().rev().collect()
}

/// `activityOf`：把一条路由折算成对外活动快照。
///
/// 赋值顺序严格照上游 79–108 行：
/// 1. 无 try：`phase=started, attempt=len(tries)`；
/// 2. 有 try：model/status/ms/ttft、failed、fallback、`phase=attempt`，
///    再按 seat id+model 匹配 provider；
/// 3. `ttft > 0` → `responding`；`tr.done` → `attempt_done`；
/// 4. `r.done` → `done`，status/ms 取整体，failed 按整体重算。
pub fn activity_of(r: &RouteInput) -> RouteActivity {
    let mut a = RouteActivity {
        id: format_base36(r.id as u64),
        time: r.time.clone(),
        agent: r.agent.clone(),
        provider: String::new(),
        model: String::new(),
        attempt: r.tries.len() as i32,
        fallback: false,
        phase: PHASE_STARTED.to_string(),
        status: 0,
        failed: false,
        ms: 0,
        ttft_ms: 0,
    };

    if let Some(tr) = r.tries.last() {
        let served = if !tr.served.is_empty() {
            tr.served.clone()
        } else {
            tr.model.clone()
        };
        let ttft = if tr.ttft > 0 { tr.ttft } else { tr.first_ms };
        a.model = served;
        a.status = tr.status;
        a.ms = tr.millis;
        a.ttft_ms = ttft;
        a.failed = (tr.error != "" || tr.status >= 400) && !canceled_by(tr.status, &tr.error);
        a.fallback = r.tries.len() > 1;
        a.phase = PHASE_ATTEMPT.to_string();
        // 只透传匹配 seat 的 provider；seat ID / Who（账号、Key 指纹）不外发。
        for seat in &r.order {
            if seat.id == tr.id && seat.model == tr.model {
                a.provider = seat.provider.clone();
                break;
            }
        }
        if a.ttft_ms > 0 {
            a.phase = PHASE_RESPONDING.to_string();
        }
        if tr.done {
            a.phase = PHASE_TRY_DONE.to_string();
        }
    }

    if r.done {
        a.phase = PHASE_DONE.to_string();
        a.status = r.status;
        a.ms = r.millis;
        // agent 主动取消不算失败（与路由页、usage 台账口径一致）。
        a.failed = (r.status >= 400 || r.error != "") && !canceled_by(r.status, &r.error);
    }

    a
}

/// `activityChange(before, after)`：两次活动之间的变更类型。
///
/// switch 顺序照上游 110–123 行：
/// `request_finished` → `attempt_started` → `attempt_finished` →
/// `first_content` → 默认 `route_changed`。
pub fn activity_change(before: &RouteActivity, after: &RouteActivity) -> &'static str {
    if after.phase == PHASE_DONE && before.phase != PHASE_DONE {
        return "request_finished";
    }
    if after.attempt > before.attempt {
        return "attempt_started";
    }
    if after.phase == PHASE_TRY_DONE && before.phase != PHASE_TRY_DONE {
        return "attempt_finished";
    }
    if after.ttft_ms > 0 && before.ttft_ms == 0 {
        return "first_content";
    }
    "route_changed"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base36_parse(s: &str) -> u64 {
        let mut n: u64 = 0;
        for c in s.chars() {
            let d = match c {
                '0'..='9' => (c as u8 - b'0') as u64,
                'a'..='z' => (c as u8 - b'a' + 10) as u64,
                _ => panic!("bad digit {c}"),
            };
            n = n * 36 + d;
        }
        n
    }

    #[test]
    fn base36_one_digit() {
        assert_eq!(format_base36(1), "1");
        assert_eq!(format_base36(35), "z");
    }

    #[test]
    fn base36_two_digits() {
        assert_eq!(format_base36(36), "10");
        assert_eq!(format_base36(1295), "zz"); // 36*35 + 35
    }

    #[test]
    fn base36_zero_and_big_u64() {
        assert_eq!(format_base36(0), "0");
        let big: u64 = u64::MAX;
        let enc = format_base36(big);
        assert_eq!(base36_parse(&enc), big);
        assert!(enc.len() > 10);
    }

    #[test]
    fn canceled_by_only_499_with_agent_string() {
        assert!(canceled_by(499, AGENT_CANCELED));
        assert!(!canceled_by(500, AGENT_CANCELED));
        assert!(!canceled_by(499, "magpie stopped waiting"));
        assert!(!canceled_by(200, ""));
    }

    fn route(agent: &str, tries: Vec<TryInput>, done: bool, status: i32, error: &str) -> RouteInput {
        RouteInput {
            id: 7,
            time: "2026-12-30T00:00:00Z".to_string(),
            agent: agent.to_string(),
            tries,
            order: Vec::new(),
            done,
            status,
            error: error.to_string(),
            off_feed: false,
            millis: 42,
        }
    }

    #[test]
    fn activity_no_try_is_started() {
        let a = activity_of(&route("codex", Vec::new(), false, 0, ""));
        assert_eq!(a.phase, PHASE_STARTED);
        assert_eq!(a.attempt, 0);
        assert!(!a.fallback);
        assert!(!a.failed);
    }

    #[test]
    fn activity_first_try_no_ttft_is_attempt() {
        let tr = TryInput { id: "s1".into(), model: "m".into(), status: 200, ..Default::default() };
        let a = activity_of(&route("codex", vec![tr], false, 0, ""));
        assert_eq!(a.phase, PHASE_ATTEMPT);
        assert_eq!(a.attempt, 1);
    }

    #[test]
    fn activity_ttft_responding() {
        let tr = TryInput {
            id: "s1".into(), model: "m".into(), ttft: 120, first_ms: 120, ..Default::default()
        };
        let a = activity_of(&route("codex", vec![tr], false, 0, ""));
        assert_eq!(a.phase, PHASE_RESPONDING);
        assert_eq!(a.ttft_ms, 120);
    }

    #[test]
    fn activity_try_done_is_attempt_done() {
        let tr = TryInput {
            id: "s1".into(), model: "m".into(), done: true, status: 200, millis: 300, ..Default::default()
        };
        let a = activity_of(&route("codex", vec![tr], false, 0, ""));
        assert_eq!(a.phase, PHASE_TRY_DONE);
    }

    #[test]
    fn activity_second_attempt_sets_fallback() {
        let t1 = TryInput { id: "s1".into(), model: "m".into(), done: true, status: 429, ..Default::default() };
        let t2 = TryInput { id: "s2".into(), model: "m".into(), done: true, ..Default::default() };
        let a = activity_of(&route("codex", vec![t1, t2], false, 0, ""));
        assert!(a.fallback);
        assert_eq!(a.attempt, 2);
    }

    #[test]
    fn activity_failed_on_502() {
        let tr = TryInput { id: "s1".into(), model: "m".into(), status: 502, done: true, ..Default::default() };
        let a = activity_of(&route("codex", vec![tr], false, 0, ""));
        assert!(a.failed);
    }

    #[test]
    fn activity_canceled_is_not_failed() {
        let tr = TryInput {
            id: "s1".into(), model: "m".into(), status: 499, error: AGENT_CANCELED.into(), done: true, ..Default::default()
        };
        let a = activity_of(&route("codex", vec![tr], false, 0, ""));
        assert!(!a.failed);
    }

    #[test]
    fn activity_error_string_marks_failure_but_leaks_nothing() {
        let tr = TryInput {
            id: "s1".into(), model: "m".into(), status: 200, error: "boom-secret".into(), done: true, ..Default::default()
        };
        let a = activity_of(&route("codex", vec![tr], false, 0, ""));
        assert!(a.failed);
        let json = serde_json::to_string(&a).unwrap();
        assert!(!json.contains("boom-secret"));
        assert!(!json.contains("error"));
    }

    #[test]
    fn activity_model_prefers_served() {
        let tr = TryInput {
            id: "s1".into(), model: "m-req".into(), served: "m-served".into(), ..Default::default()
        };
        let a = activity_of(&route("codex", vec![tr], false, 0, ""));
        assert_eq!(a.model, "m-served");
    }

    #[test]
    fn activity_provider_from_matching_seat_only() {
        let seat = SeatInput { id: "acct-1".into(), provider: "p".into(), model: "m".into() };
        let tr = TryInput { id: "acct-1".into(), model: "m".into(), ..Default::default() };
        let mut r = route("codex", vec![tr], false, 0, "");
        r.order = vec![seat];
        let a = activity_of(&r);
        assert_eq!(a.provider, "p");
        let json = serde_json::to_string(&a).unwrap();
        assert!(!json.contains("acct-1"));
    }

    #[test]
    fn activity_done_uses_overall_status_and_failed() {
        let tr = TryInput { id: "s1".into(), model: "m".into(), done: true, status: 200, ..Default::default() };
        let mut r = route("codex", vec![tr], true, 500, "private-error");
        r.millis = 900;
        let a = activity_of(&r);
        assert_eq!(a.phase, PHASE_DONE);
        assert_eq!(a.status, 500);
        assert_eq!(a.ms, 900);
        assert!(a.failed);
        let json = serde_json::to_string(&a).unwrap();
        assert!(!json.contains("private-error"));
    }

    #[test]
    fn activity_done_canceled_not_failed() {
        let tr = TryInput { id: "s1".into(), model: "m".into(), done: true, status: 499, ..Default::default() };
        let r = route("codex", vec![tr], true, 499, AGENT_CANCELED);
        let a = activity_of(&r);
        assert_eq!(a.phase, PHASE_DONE);
        assert!(!a.failed);
    }

    #[test]
    fn activity_change_request_finished() {
        let before = RouteActivity { phase: PHASE_RESPONDING.into(), attempt: 1, ttft_ms: 10, ..Default::default() };
        let after = RouteActivity { phase: PHASE_DONE.into(), attempt: 1, ttft_ms: 10, ..Default::default() };
        assert_eq!(activity_change(&before, &after), "request_finished");
    }

    #[test]
    fn activity_change_attempt_started() {
        let before = RouteActivity { phase: PHASE_TRY_DONE.into(), attempt: 1, ..Default::default() };
        let after = RouteActivity { phase: PHASE_ATTEMPT.into(), attempt: 2, ..Default::default() };
        assert_eq!(activity_change(&before, &after), "attempt_started");
    }

    #[test]
    fn activity_change_attempt_finished() {
        let before = RouteActivity { phase: PHASE_ATTEMPT.into(), attempt: 1, ..Default::default() };
        let after = RouteActivity { phase: PHASE_TRY_DONE.into(), attempt: 1, ..Default::default() };
        assert_eq!(activity_change(&before, &after), "attempt_finished");
    }

    #[test]
    fn activity_change_first_content() {
        let before = RouteActivity { phase: PHASE_ATTEMPT.into(), attempt: 1, ttft_ms: 0, ..Default::default() };
        let after = RouteActivity { phase: PHASE_RESPONDING.into(), attempt: 1, ttft_ms: 55, ..Default::default() };
        assert_eq!(activity_change(&before, &after), "first_content");
    }

    #[test]
    fn activity_change_default_route_changed() {
        let before = RouteActivity { phase: PHASE_ATTEMPT.into(), attempt: 1, ttft_ms: 55, ..Default::default() };
        let after = RouteActivity { phase: PHASE_RESPONDING.into(), attempt: 1, ttft_ms: 60, ..Default::default() };
        assert_eq!(activity_change(&before, &after), "route_changed");
    }
}
