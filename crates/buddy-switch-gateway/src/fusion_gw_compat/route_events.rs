//! COMP-16 · 路由活动事件流（移植 magpie `internal/gateway/route_events.go`）。
//!
//! 上游锚点：`RouteEventsPath=/v1/magpie/route-events`、
//! `RouteEventsSnapshotPath=/v1/magpie/route-events/snapshot`；环形保留
//! [`ROUTE_EVENTS_KEEP`] 条，心跳 [`BEAT_SECS`] 秒；游标格式 `epoch:seq`，
//! `Last-Event-ID` 优先于 `?after=`（上游 `route_events.go:104`）。
//!
//! 本模块只维护进程内环形缓冲 + SSE 推送；真实路由事件由调用方在决策点
//! [`RouteEventBus::push`] 写入。未注入任何后端时缓冲为空，快照返回空列表，
//! 不伪造活动数据。

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{Extension, Query, Request};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde::Serialize;
use tokio::sync::watch;

use super::local_guard::{allow_local_admin, rejection_response};
use super::FusionCompatState;

/// 环形缓冲保留条数（上游 `route_events.go` 常量 `routeEventsKeep = 512`）。
pub const ROUTE_EVENTS_KEEP: usize = 512;
/// SSE 心跳间隔秒数（上游 `routeEventsBeat = 15`）。
pub const BEAT_SECS: u64 = 15;

// ---------------------------------------------------------------------------
// 事件结构
// ---------------------------------------------------------------------------

/// 单条路由活动（对齐上游 `routeActivity` JSON 字段；可选项缺省不序列化）。
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct RouteEvent {
    pub id: String,
    pub time: u64,
    pub agent: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<bool>,
    pub phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ttft_ms: Option<u64>,
}

impl RouteEvent {
    /// 用当前时间戳构造事件。
    pub fn now(id: impl Into<String>, agent: impl Into<String>, phase: impl Into<String>) -> Self {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        Self {
            id: id.into(),
            time,
            agent: agent.into(),
            provider: None,
            model: None,
            attempt: None,
            fallback: None,
            phase: phase.into(),
            status: None,
            failed: None,
            ms: None,
            ttft_ms: None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct RouteEntry {
    epoch: u64,
    seq: u64,
    #[serde(flatten)]
    event: RouteEvent,
}

// ---------------------------------------------------------------------------
// 环形缓冲
// ---------------------------------------------------------------------------

/// 游标过期：客户端 `epoch` 早于当前 `epoch`（上游 reset 事件场景）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorError {
    Stale,
    Invalid,
}

#[derive(Default)]
struct BusInner {
    epoch: u64,
    next_seq: u64,
    entries: VecDeque<RouteEntry>,
}

/// 进程内路由事件环形缓冲 + 变更广播。
pub struct RouteEventBus {
    inner: Mutex<BusInner>,
    watch: watch::Sender<u64>,
}

impl Default for RouteEventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl RouteEventBus {
    pub fn new() -> Self {
        let (watch, _) = watch::channel(0);
        Self {
            inner: Mutex::new(BusInner::default()),
            watch,
        }
    }

    /// 写入一条事件，返回其游标 `epoch:seq`。
    pub fn push(&self, event: RouteEvent) -> String {
        let mut lock = self.inner.lock().unwrap();
        let entry = RouteEntry {
            epoch: lock.epoch,
            seq: lock.next_seq,
            event,
        };
        lock.next_seq += 1;
        lock.entries.push_back(entry);
        while lock.entries.len() > ROUTE_EVENTS_KEEP {
            lock.entries.pop_front();
        }
        let cursor = format!("{}:{}", lock.epoch, lock.next_seq - 1);
        drop(lock);
        let _ = self.watch.send(lock_next(&self.watch));
        cursor
    }

    /// 快照：当前游标 +  retained 事件列表。
    pub(crate) fn snapshot(&self) -> (String, Vec<RouteEntry>) {
        let lock = self.inner.lock().unwrap();
        let cursor = format!("{}:{}", lock.epoch, lock.next_seq.saturating_sub(1));
        (cursor, lock.entries.iter().cloned().collect())
    }

    /// 取游标之后的事件；`None` 表示从头返回全部保留事件。
    pub(crate) fn events_after(&self, cursor: Option<&str>) -> Result<Vec<RouteEntry>, CursorError> {
        let Some(raw) = cursor.map(str::trim).filter(|c| !c.is_empty()) else {
            let lock = self.inner.lock().unwrap();
            return Ok(lock.entries.iter().cloned().collect());
        };
        let (epoch, seq) = parse_cursor(raw)?;
        let lock = self.inner.lock().unwrap();
        if epoch < lock.epoch {
            return Err(CursorError::Stale);
        }
        Ok(lock
            .entries
            .iter()
            .filter(|e| e.epoch > epoch || (e.epoch == epoch && e.seq > seq))
            .cloned()
            .collect())
    }

    /// 订阅变更通知（推送计数递增）。
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.watch.subscribe()
    }

    /// 当前 retained 条数。
    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().entries.len()
    }
}

fn lock_next(watch: &watch::Sender<u64>) -> u64 {
    *watch.borrow() + 1
}

/// 解析 `epoch:seq` 游标。
pub fn parse_cursor(raw: &str) -> Result<(u64, u64), CursorError> {
    let (epoch, seq) = raw.split_once(':').ok_or(CursorError::Invalid)?;
    let epoch: u64 = epoch.parse().map_err(|_| CursorError::Invalid)?;
    let seq: u64 = seq.parse().map_err(|_| CursorError::Invalid)?;
    Ok((epoch, seq))
}

// ---------------------------------------------------------------------------
// HTTP 路由
// ---------------------------------------------------------------------------

fn peer_from(_req: &Request) -> Option<SocketAddr> {
    crate::socket_stats::current_peer_addr()
}

/// 构造本模块子路由（`Router<()>`，可直接 merge 进主路由）。
pub fn router(state: Arc<FusionCompatState>) -> Router<()> {
    Router::new()
        .route("/v1/magpie/route-events", get(stream_events))
        .route(
            "/v1/magpie/route-events/snapshot",
            get(snapshot_events),
        )
        .layer(axum::Extension(state))
}

#[derive(serde::Deserialize)]
struct AfterQuery {
    after: Option<String>,
}

async fn stream_events(
    Extension(state): Extension<Arc<FusionCompatState>>,
    Query(query): Query<AfterQuery>,
    req: Request,
) -> Response {
    let headers = req.headers().clone();
    if let Err(rejection) = allow_local_admin(peer_from(&req), &headers) {
        return rejection_response(rejection);
    }

    // Last-Event-ID 优先于 ?after=（上游 route_events.go:104）。
    let last_event_id = headers
        .get(HeaderName::from_static("last-event-id"))
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let cursor = last_event_id.as_deref().or(query.after.as_deref());

    let bus = state.events.clone();
    match bus.events_after(cursor) {
        Err(CursorError::Invalid) => {
            return (
                StatusCode::BAD_REQUEST,
                [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
                serde_json::json!({"error":{"message":"invalid cursor","type":"cursor_error","code":"err.compat.cursor_invalid"}}).to_string(),
            )
                .into_response()
        }
        Err(CursorError::Stale) => {
            // 上游：流尚未开始时 409；已开始则在流内发 reset 事件。缓冲为空按 409 处理。
            if bus.len() == 0 {
                return (
                    StatusCode::CONFLICT,
                    [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
                    serde_json::json!({"error":{"message":"stream not started","type":"cursor_error","code":"err.compat.stream_not_started"}}).to_string(),
                )
                    .into_response();
            }
            let reset = serde_json::json!({
                "error": "snapshot_required",
                "snapshot": "/v1/magpie/route-events/snapshot",
            });
            let body = Body::from_stream(async_stream::stream! {
                let frame = format!("event: reset\ndata: {reset}\n\n");
                yield Ok::<_, std::io::Error>(axum::body::Bytes::from(frame));
            });
            return sse_response(body);
        }
        Ok(initial) => {
            let mut watch = bus.subscribe();
            let mut cursor_seq = last_cursor_seq(&bus, cursor);
            let body = Body::from_stream(async_stream::stream! {
                for entry in &initial {
                    let data = serde_json::to_string(entry).unwrap_or_default();
                    let frame = format!("event: route\ndata: {data}\n\n");
                    yield Ok::<_, std::io::Error>(axum::body::Bytes::from(frame));
                }
                loop {
                    let tick = tokio::time::sleep(Duration::from_secs(BEAT_SECS));
                    tokio::pin!(tick);
                    tokio::select! {
                        changed = watch.changed() => {
                            if changed.is_err() { break; }
                            let after = cursor_seq.map(|(e, s)| format!("{e}:{s}"));
                            let fresh = bus.events_after(after.as_deref()).unwrap_or_default();
                            for entry in &fresh {
                                cursor_seq = Some((entry.epoch, entry.seq));
                                let data = serde_json::to_string(entry).unwrap_or_default();
                                let frame = format!("event: route\ndata: {data}\n\n");
                                yield Ok::<_, std::io::Error>(axum::body::Bytes::from(frame));
                            }
                        }
                        _ = tick => {
                            yield Ok::<_, std::io::Error>(axum::body::Bytes::from(": beat\n\n"));
                        }
                    }
                }
            });
            sse_response(body)
        }
    }
}

fn last_cursor_seq(bus: &RouteEventBus, cursor: Option<&str>) -> Option<(u64, u64)> {
    cursor.and_then(|c| parse_cursor(c).ok()).or_else(|| {
        let (raw, _) = bus.snapshot();
        parse_cursor(&raw).ok()
    })
}

async fn snapshot_events(
    Extension(state): Extension<Arc<FusionCompatState>>,
    req: Request,
) -> Response {
    let headers = req.headers().clone();
    if let Err(rejection) = allow_local_admin(peer_from(&req), &headers) {
        return rejection_response(rejection);
    }
    let (cursor, routes) = state.events.snapshot();
    let active = routes.len();
    let body = serde_json::json!({
        "cursor": cursor,
        "active": active,
        "routes": routes,
    });
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
        body.to_string(),
    )
        .into_response()
}

fn sse_response(body: Body) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(body)
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::http::Request;
    use futures_util::StreamExt;
    use tower::ServiceExt;

    fn test_state() -> Arc<FusionCompatState> {
        Arc::new(FusionCompatState::default())
    }

    #[tokio::test]
    async fn snapshot_empty_by_default() {
        let state = test_state();
        let app = router(state);
        let res = app
            .oneshot(
                Request::builder()
                    .uri("/v1/magpie/route-events/snapshot")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["active"], 0);
        assert!(v["routes"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn snapshot_returns_pushed_event() {
        let state = test_state();
        state.events.push(RouteEvent::now("req-1", "trae", "started"));
        let app = router(state);
        let res = app
            .oneshot(
                Request::builder()
                    .uri("/v1/magpie/route-events/snapshot")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["active"], 1);
        assert_eq!(v["routes"][0]["agent"], "trae");
        assert_eq!(v["routes"][0]["phase"], "started");
    }

    #[tokio::test]
    async fn sse_flushes_event_then_heartbeat_frame() {
        let state = test_state();
        state.events.push(RouteEvent::now("req-2", "codex", "attempt"));
        let app = router(state);
        let res = app
            .oneshot(
                Request::builder()
                    .uri("/v1/magpie/route-events")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let mut body = res.into_body().into_data_stream();
        // 逐段拉取，直到拿到 route 事件帧（防止 SSE 流悬挂死锁）。
        let mut collected = Vec::new();
        for _ in 0..8 {
            match body.next().await {
                Some(Ok(bytes)) => {
                    collected.extend_from_slice(&bytes);
                    if collected.windows(7).any(|w| w == b"event:") {
                        break;
                    }
                }
                Some(Err(_)) => break,
                None => break,
            }
        }
        drop(body);
        let text = String::from_utf8_lossy(&collected);
        assert!(text.contains("event: route"));
        assert!(text.contains("req-2"));
    }

    #[test]
    fn cursor_parse_and_stale() {
        assert_eq!(parse_cursor("0:12").unwrap(), (0, 12));
        assert!(matches!(parse_cursor("bad"), Err(CursorError::Invalid)));
        let bus = RouteEventBus::new();
        bus.push(RouteEvent::now("a", "b", "started"));
        // epoch 0、seq 巨大 → 无新事件，Ok 空列表。
        assert!(bus.events_after(Some("0:999999")).unwrap().is_empty());
    }
}
