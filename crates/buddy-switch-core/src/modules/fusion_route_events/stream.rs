//! SSE 帧编码与流会话状态机（上游 `routeEvents` handler 循环 + `eventsOut` /
//! `streamCheck` 的纯时间步进移植）。
//!
//! 不使用真异步定时器：测试按毫秒时间戳推进 [`StreamSession::poll`]，精确复现
//! 心跳节奏（15s）、Key 复查节奏（1s）、游标溢出重置与网关关停收尾。

use super::ringlog::RouteActivityLog;
use serde_json::Value;

/// 上游 `routeEventsBeat`：空闲流心跳间隔，也是 Key 被关后空闲流最长保持打开时间。
pub const ROUTE_EVENTS_BEAT_MS: i64 = 15_000;
/// 上游 `routeEventsRecheck`：有事件可发时多久复查一次 Key 是否还开着。
pub const ROUTE_EVENTS_RECHECK_MS: i64 = 1_000;

/// 上游 `routeSnapshotPath`。
pub const ROUTE_SNAPSHOT_PATH: &str = "/v1/magpie/route-events/snapshot";
/// 上游 `routeEventsPath`。
pub const ROUTE_EVENTS_PATH: &str = "/v1/magpie/route-events";

/// 上游 reset 帧 / 409 响应里的错误标识。
pub const SNAPSHOT_REQUIRED: &str = "snapshot_required";

/// 编码一帧 SSE（上游 `eventsOut.event`）：
/// `id` 非空先写 `id: <id>\n`，再写 `event: <event>\ndata: <json>\n\n`。
/// data 为紧凑单行 JSON。
pub fn encode_frame(event: &str, id: &str, data: &Value) -> String {
    let body = serde_json::to_string(data).unwrap_or_else(|_| "null".to_string());
    let mut out = String::new();
    if !id.is_empty() {
        out.push_str(&format!("id: {}\n", id));
    }
    out.push_str(&format!("event: {}\ndata: {}\n\n", event, body));
    out
}

/// 重置帧：流已经开始后游标失效，发 `reset` 事件让客户端重拉 snapshot。
pub fn reset_frame() -> String {
    let payload = serde_json::json!({
        "error": SNAPSHOT_REQUIRED,
        "snapshot": ROUTE_SNAPSHOT_PATH,
    });
    encode_frame("reset", "", &payload)
}

/// 流产出的一步结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamOutput {
    /// SSE 响应头（上游 `eventsOut.start()`：200 + `text/event-stream` 等头）。
    Head,
    /// 一帧已编码的 SSE 文本（route / heartbeat / reset）。
    EventFrame(String),
    /// 流尚未开始就遇到失效游标：上游回 409 JSON `{error, snapshot}`。
    ResetRequired { snapshot_path: String },
    /// 流结束（Key 被关 / 网关关停 / 客户端断开）。
    Close { reason: String },
}

/// 流会话状态机。
pub struct StreamSession {
    cursor: String,
    last_beat_ms: i64,
    last_recheck_ms: i64,
    started: bool,
    ended: bool,
    beat_ms: i64,
    recheck_ms: i64,
}

impl StreamSession {
    /// 以初始游标（通常来自 snapshot）和起始时间戳构造。
    pub fn new(cursor: String, now_ms: i64) -> Self {
        Self {
            cursor,
            last_beat_ms: now_ms,
            last_recheck_ms: now_ms,
            started: false,
            ended: false,
            beat_ms: ROUTE_EVENTS_BEAT_MS,
            recheck_ms: ROUTE_EVENTS_RECHECK_MS,
        }
    }

    /// 测试可覆盖心跳 / 复查节奏（默认与上游常量一致）。
    pub fn with_timings(mut self, beat_ms: i64, recheck_ms: i64) -> Self {
        self.beat_ms = beat_ms;
        self.recheck_ms = recheck_ms;
        self
    }

    pub fn cursor(&self) -> &str {
        &self.cursor
    }

    pub fn ended(&self) -> bool {
        self.ended
    }

    /// 推进一个时间步。
    ///
    /// - `log`：共享的活动环形日志（只读快照）；
    /// - `key_enabled`：当前 Key 是否仍启用（上游 `streamCheck.ok/now`）；
    /// - `gateway_stopping`：网关是否正在关停（上游 `streamsEnding`）。
    pub fn poll(
        &mut self,
        now_ms: i64,
        log: &RouteActivityLog,
        key_enabled: bool,
        gateway_stopping: bool,
    ) -> Vec<StreamOutput> {
        let mut out = Vec::new();
        if self.ended {
            return out;
        }

        // 上游 select：`<-s.streamsEnding()` → 流结束。
        if gateway_stopping {
            self.ended = true;
            out.push(StreamOutput::Close {
                reason: "streams_ending".to_string(),
            });
            return out;
        }

        let events = match log.after(&self.cursor) {
            Ok(ev) => ev,
            Err(_) => {
                // 上游：未开始回 409 JSON；已开始发 reset 事件。
                self.ended = true;
                if self.started {
                    out.push(StreamOutput::EventFrame(reset_frame()));
                } else {
                    out.push(StreamOutput::ResetRequired {
                        snapshot_path: ROUTE_SNAPSHOT_PATH.to_string(),
                    });
                }
                return out;
            }
        };

        // 上游 `eventsOut.start()`：首步发送 SSE 响应头。
        if !self.started {
            self.started = true;
            self.last_recheck_ms = now_ms;
            out.push(StreamOutput::Head);
        }

        if !events.is_empty() {
            // 上游 `still.ok()`：距上次复查不足 recheck 窗口则沿用上次结论；到点再读
            // Key 状态（有事件可发时按 1s 节奏复查）。
            if now_ms - self.last_recheck_ms >= self.recheck_ms {
                self.last_recheck_ms = now_ms;
                if !key_enabled {
                    self.ended = true;
                    out.push(StreamOutput::Close {
                        reason: "key_disabled".to_string(),
                    });
                    return out;
                }
            }
            for event in &events {
                let data = serde_json::to_value(event).unwrap_or(Value::Null);
                out.push(StreamOutput::EventFrame(encode_frame(
                    "route",
                    &event.cursor,
                    &data,
                )));
                self.cursor = event.cursor.clone();
            }
        }

        // 上游 beat.C 到期：强制复查 Key（`now()`），关了就结束，否则发心跳。
        if now_ms - self.last_beat_ms >= self.beat_ms {
            self.last_beat_ms = now_ms;
            if !key_enabled {
                self.ended = true;
                out.push(StreamOutput::Close {
                    reason: "key_disabled".to_string(),
                });
                return out;
            }
            let heartbeat = encode_frame("heartbeat", "", &serde_json::json!({}));
            out.push(StreamOutput::EventFrame(heartbeat));
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::activity::{RouteInput, TryInput};
    use super::super::ringlog::RouteActivityLog;

    fn log_with(events: usize) -> RouteActivityLog {
        let mut log = RouteActivityLog::new("ep");
        for i in 1..=events {
            let r = RouteInput {
                id: i as i64,
                time: "2026-12-30T00:00:00Z".into(),
                agent: "codex".into(),
                tries: vec![TryInput {
                    id: format!("seat-{i}"),
                    model: "m".into(),
                    status: 200,
                    done: true,
                    ..Default::default()
                }],
                order: Vec::new(),
                done: false,
                status: 200,
                error: String::new(),
                off_feed: false,
                millis: 100,
            };
            log.push_activity(&r, "route_changed");
        }
        log
    }

    #[test]
    fn frame_with_id_and_data() {
        let data = serde_json::json!({"cursor":"ep:1","kind":"route_changed"});
        let frame = encode_frame("route", "ep:1", &data);
        assert!(frame.starts_with("id: ep:1\n"));
        assert!(frame.contains("event: route\n"));
        assert!(frame.contains("data: {\"cursor\":\"ep:1\""));
        assert!(frame.ends_with("\n\n"));
    }

    #[test]
    fn heartbeat_frame_data_is_empty_object() {
        let frame = encode_frame("heartbeat", "", &serde_json::json!({}));
        assert!(!frame.contains("id:"));
        assert!(frame.contains("event: heartbeat\n"));
        assert!(frame.contains("data: {}\n\n"));
    }

    #[test]
    fn reset_frame_names_snapshot_path() {
        let frame = reset_frame();
        assert!(frame.contains("event: reset\n"));
        assert!(frame.contains(SNAPSHOT_REQUIRED));
        assert!(frame.contains(ROUTE_SNAPSHOT_PATH));
    }

    #[test]
    fn first_poll_sends_head_then_events() {
        let log = log_with(3);
        let mut sess = StreamSession::new("ep:0".into(), 0);
        let out = sess.poll(0, &log, true, false);
        assert!(matches!(out[0], StreamOutput::Head));
        let frames: Vec<_> = out.iter().filter(|o| matches!(o, StreamOutput::EventFrame(_))).collect();
        assert_eq!(frames.len(), 3);
        assert_eq!(sess.cursor(), "ep:3");
    }

    #[test]
    fn heartbeat_not_before_beat_window() {
        let log = log_with(0);
        let mut sess = StreamSession::new("ep:0".into(), 0);
        let out = sess.poll(ROUTE_EVENTS_BEAT_MS - 1, &log, true, false);
        assert!(out.iter().all(|o| !matches!(o, StreamOutput::EventFrame(_))));
        let out = sess.poll(ROUTE_EVENTS_BEAT_MS, &log, true, false);
        assert!(out.iter().any(|o| match o {
            StreamOutput::EventFrame(f) => f.contains("heartbeat"),
            _ => false,
        }));
    }

    #[test]
    fn recheck_window_defers_key_check() {
        let log = log_with(2);
        // Key 已关，但 1s 复查窗口内仍把已有事件发完。
        let mut sess = StreamSession::new("ep:0".into(), 0);
        let out = sess.poll(500, &log, false, false);
        let frames = out.iter().filter(|o| matches!(o, StreamOutput::EventFrame(_))).count();
        assert_eq!(frames, 2);
        assert!(!sess.ended());
    }

    #[test]
    fn key_disabled_closes_after_recheck() {
        let mut log = log_with(2);
        let mut sess = StreamSession::new("ep:0".into(), 0);
        sess.poll(0, &log, true, false);
        // 断开期间再到两条新事件，1s 复查窗口到期时 Key 已关 → 关闭。
        for i in 3..=4 {
            let r = RouteInput {
                id: i,
                time: "2026-12-30T00:00:00Z".into(),
                agent: "codex".into(),
                tries: vec![TryInput {
                    id: format!("seat-{i}"),
                    model: "m".into(),
                    status: 200,
                    done: true,
                    ..Default::default()
                }],
                order: Vec::new(),
                done: false,
                status: 200,
                error: String::new(),
                off_feed: false,
                millis: 100,
            };
            log.push_activity(&r, "route_changed");
        }
        let out = sess.poll(ROUTE_EVENTS_RECHECK_MS, &log, false, false);
        assert!(out.iter().any(|o| match o {
            StreamOutput::Close { reason } => reason == "key_disabled",
            _ => false,
        }));
        assert!(sess.ended());
    }

    #[test]
    fn idle_key_disabled_closes_at_heartbeat() {
        let log = log_with(0);
        let mut sess = StreamSession::new("ep:0".into(), 0);
        // 空闲流：Key 关闭后最长保持到 15s 心跳。
        let out = sess.poll(ROUTE_EVENTS_BEAT_MS, &log, false, false);
        assert!(out.iter().any(|o| match o {
            StreamOutput::Close { reason } => reason == "key_disabled",
            _ => false,
        }));
    }

    #[test]
    fn gateway_stopping_closes_stream() {
        let log = log_with(3);
        let mut sess = StreamSession::new("ep:0".into(), 0);
        let out = sess.poll(1000, &log, true, true);
        assert!(out.iter().any(|o| match o {
            StreamOutput::Close { reason } => reason == "streams_ending",
            _ => false,
        }));
        assert!(sess.ended());
    }

    #[test]
    fn stale_cursor_after_start_sends_reset() {
        let mut log = log_with(600);
        let mut sess = StreamSession::new(log.cursor(), 0);
        sess.poll(0, &log, true, false);
        // 再推 700 条超出窗口，旧游标失效。
        for i in 601..=1300 {
            let r = RouteInput {
                id: i as i64,
                time: "2026-12-30T00:00:00Z".into(),
                agent: "codex".into(),
                tries: vec![TryInput { id: format!("seat-{i}"), model: "m".into(), status: 200, done: true, ..Default::default() }],
                order: Vec::new(),
                done: false,
                status: 200,
                error: String::new(),
                off_feed: false,
                millis: 100,
            };
            log.push_activity(&r, "route_changed");
        }
        let out = sess.poll(1000, &log, true, false);
        assert!(out.iter().any(|o| match o {
            StreamOutput::EventFrame(f) => f.contains("event: reset"),
            _ => false,
        }));
        assert!(sess.ended());
    }

    #[test]
    fn stale_cursor_before_start_is_reset_required() {
        let log = log_with(600);
        let mut sess = StreamSession::new("ep:10".into(), 0);
        let out = sess.poll(0, &log, true, false);
        assert!(out.iter().any(|o| match o {
            StreamOutput::ResetRequired { snapshot_path } => snapshot_path == ROUTE_SNAPSHOT_PATH,
            _ => false,
        }));
        assert!(sess.ended());
    }

    #[test]
    fn replay_after_reconnect_no_dup_no_gap() {
        let mut log = log_with(100);
        let mut sess = StreamSession::new(log.cursor(), 0);
        for i in 101..=400 {
            let r = RouteInput {
                id: i as i64,
                time: "2026-12-30T00:00:00Z".into(),
                agent: "codex".into(),
                tries: vec![TryInput { id: format!("seat-{i}"), model: "m".into(), status: 200, done: true, ..Default::default() }],
                order: Vec::new(),
                done: false,
                status: 200,
                error: String::new(),
                off_feed: false,
                millis: 100,
            };
            log.push_activity(&r, "route_changed");
        }
        let out = sess.poll(1000, &log, true, false);
        let frames: Vec<&str> = out.iter().filter_map(|o| match o {
            StreamOutput::EventFrame(f) => Some(f.as_str()),
            _ => None,
        }).collect();
        assert_eq!(frames.len(), 300);
        assert_eq!(sess.cursor(), "ep:400");
    }
}
