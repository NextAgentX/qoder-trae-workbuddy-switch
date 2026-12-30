//! `fusion_route_events`：COMP-16 `route-events` 512 环形游标重放、权限门闸与
//! SSE 流生命周期内核（纯函数 / 纯内存状态机，自包含，不依赖其它 fusion 模块）。
//!
//! 规则忠实移植自 Magpie 固定 SHA
//! `1161d7fa77716470b9113980abd2404f0cfa0b2b` 的 `internal/gateway/route_events.go`
//! 与 `internal/usage/ledger.go`：
//! - [`activity`]：`routeActivity` 字段白名单、`activityOf` 阶段/失败判定、
//!   `activityChange` 变更类型、base36 路由 ID；
//! - [`ringlog`]：512 条环形缓冲、`epoch:seq` 游标、`after` 重放边界、snapshot；
//! - [`access`]：本机 / LAN 共享 / Key 启用状态 / held（预算·模型·账号受限）门闸；
//! - [`stream`]：SSE 帧编码、心跳（15s）、Key 复查（1s）、游标重置与关停收尾。
//!
//! 本模块只提供内核与预览接口；HTTP 路由、Tauri 接线、真实定时器由宿主层挂载。

pub mod access;
pub mod activity;
pub mod ringlog;
pub mod stream;

use serde::Deserialize;
use serde_json::Value;

pub use access::{route_events_access, AccessDecision, AccessParams, HELD_REFUSED, KEY_HELD_CODE, ROUTE_EVENTS_REFUSED};
pub use activity::{
    activity_change, activity_of, canceled_by, format_base36, RouteActivity, RouteInput, SeatInput,
    TryInput, AGENT_CANCELED, PHASE_ATTEMPT, PHASE_DONE, PHASE_DROPPED, PHASE_RESPONDING,
    PHASE_STARTED, PHASE_TRY_DONE, STATUS_CANCELED,
};
pub use ringlog::{AfterError, RouteActivityEvent, RouteActivityLog, Snapshot, ROUTE_EVENTS_KEEP};
pub use stream::{
    encode_frame, reset_frame, StreamOutput, StreamSession, ROUTE_EVENTS_BEAT_MS,
    ROUTE_EVENTS_PATH, ROUTE_EVENTS_RECHECK_MS, ROUTE_SNAPSHOT_PATH,
};

/// 预览接口使用的单条历史事件：变更类型 + 路由输入。
#[derive(Debug, Clone, Default, Deserialize)]
struct PreviewEvent {
    #[serde(default)]
    kind: String,
    route: RouteInput,
}

/// 跨层纯函数预览：把一条路由 JSON 折算成对外活动快照（供 Tauri / HTTP 接线预览）。
pub fn route_activity_preview(route_json: String) -> Result<Value, String> {
    let route: RouteInput = serde_json::from_str(&route_json).map_err(|e| e.to_string())?;
    let activity = activity_of(&route);
    serde_json::to_value(&activity).map_err(|e| e.to_string())
}

/// 跨层纯函数预览：访问门闸裁决，返回 `{allowed, status, code, message}`。
pub fn route_events_access_preview(params_json: String) -> Value {
    let params: AccessParams =
        serde_json::from_str(&params_json).unwrap_or_else(|_| AccessParams {
            peer_is_loopback: false,
            shared_on_lan: false,
            key_present: false,
            key_enabled: false,
            key_read_only: false,
            key_held_budget: false,
            key_restricted_models: false,
            key_restricted_accounts: false,
        });
    let d = route_events_access(&params);
    serde_json::json!({
        "allowed": d.allowed,
        "status": d.status,
        "code": d.code,
        "message": d.message,
    })
}

/// 跨层纯函数预览：给定历史事件、`after` 游标与追加事件，返回重放结果
/// `{ok, needsSnapshot, eventsCount, frames}`。
///
/// - 游标过期 / 属于旧进程 / 超出 512 窗口：`ok=false, needsSnapshot=true`；
/// - 否则返回对齐游标后的事件数与对应 SSE route 帧。
pub fn route_replay_preview(
    history_json: String,
    after_cursor: String,
    append_json: String,
) -> Value {
    let mut log = RouteActivityLog::new("preview");

    let history: Vec<PreviewEvent> = serde_json::from_str(&history_json).unwrap_or_default();
    for ev in history {
        log.push_activity(&ev.route, &ev.kind);
    }

    if log.after(&after_cursor).is_err() {
        return serde_json::json!({
            "ok": false,
            "needsSnapshot": true,
            "eventsCount": 0,
            "frames": Vec::<String>::new(),
        });
    }

    let append: Vec<PreviewEvent> = serde_json::from_str(&append_json).unwrap_or_default();
    for ev in append {
        log.push_activity(&ev.route, &ev.kind);
    }

    let events = log.after(&after_cursor).unwrap_or_default();
    let frames: Vec<String> = events
        .iter()
        .map(|e| {
            let data = serde_json::to_value(e).unwrap_or(Value::Null);
            encode_frame("route", &e.cursor, &data)
        })
        .collect();

    serde_json::json!({
        "ok": true,
        "needsSnapshot": false,
        "eventsCount": frames.len(),
        "frames": frames,
    })
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    fn route_json(id: i64, agent: &str) -> String {
        serde_json::json!({
            "id": id,
            "time": "2026-12-30T00:00:00Z",
            "agent": agent,
            "tries": [{
                "id": "seat-1",
                "model": "m",
                "status": 200,
                "done": true
            }],
            "order": [{"id": "seat-1", "provider": "p", "model": "m"}]
        })
        .to_string()
    }

    #[test]
    fn activity_preview_returns_activity_json() {
        let v = route_activity_preview(route_json(1, "codex")).unwrap();
        assert_eq!(v["id"], "1");
        assert_eq!(v["agent"], "codex");
        assert_eq!(v["provider"], "p");
        assert!(!v.to_string().contains("seat-1"));
    }

    #[test]
    fn activity_preview_bad_json_errors() {
        assert!(route_activity_preview("{not json".to_string()).is_err());
    }

    #[test]
    fn access_preview_allow() {
        let v = route_events_access_preview(
            r#"{"peer_is_loopback": true, "shared_on_lan": false, "key_present": false, "key_enabled": false}"#.to_string(),
        );
        assert_eq!(v["allowed"], true);
        assert_eq!(v["status"], 200);
    }

    #[test]
    fn access_preview_refused_held() {
        let v = route_events_access_preview(
            r#"{"peer_is_loopback": false, "shared_on_lan": true, "key_present": true, "key_enabled": true, "key_restricted_models": true}"#.to_string(),
        );
        assert_eq!(v["allowed"], false);
        assert_eq!(v["status"], 403);
        assert_eq!(v["code"], "gateway_key_held");
    }

    #[test]
    fn replay_preview_ok_with_frames() {
        let history = serde_json::json!([
            {"kind": "request_started", "route": serde_json::from_str::<Value>(&route_json(1, "a")).unwrap()},
            {"kind": "route_changed", "route": serde_json::from_str::<Value>(&route_json(2, "b")).unwrap()}
        ])
        .to_string();
        let append = serde_json::json!([
            {"kind": "route_changed", "route": serde_json::from_str::<Value>(&route_json(3, "c")).unwrap()}
        ])
        .to_string();
        let v = route_replay_preview(history, "preview:0".to_string(), append);
        assert_eq!(v["ok"], true);
        assert_eq!(v["needsSnapshot"], false);
        assert_eq!(v["eventsCount"], 3);
        assert!(v["frames"][0].as_str().unwrap().contains("event: route"));
    }

    #[test]
    fn replay_preview_stale_cursor_needs_snapshot() {
        let history = serde_json::json!([]).to_string();
        let v = route_replay_preview(history, "other:5".to_string(), "[]".to_string());
        assert_eq!(v["ok"], false);
        assert_eq!(v["needsSnapshot"], true);
        assert_eq!(v["eventsCount"], 0);
    }
}
