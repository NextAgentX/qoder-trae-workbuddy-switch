//! route-events v2 SSE 升级流与快照端面。
//!
//! 门闸复用 core `fusion_route_events::access`：本机免 Key；远端须 LAN 共享且携带启用
//! Key；held（预算 / 账号受限）Key 整条拒绝。游标重放 / 心跳 / Key 复查复用
//! `StreamSession` 状态机，本层只做异步轮询与 HTTP 帧下发。

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{Query, Request, State};
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde::Deserialize;
use serde_json::json;

use buddy_switch_core::modules::fusion_route_events::{
    activity_of, route_events_access, AccessParams, RouteInput, StreamOutput, StreamSession,
};

use crate::apikey::ScopeMode;

use super::guard::{effective_peer, extract_token, key_is_held, sanitize, success};
use super::BridgeState;

/// v2 路由表（独立于既有 compat `/v1/magpie/route-events`）。
pub fn route_events_v2_router(state: crate::state::GatewayState) -> Router<()> {
    let st = Arc::new(BridgeState::new(state));
    events_router(st)
}

/// 测试 / 内部接线：复用同一个 `BridgeState` 句柄构造 v2 路由。
#[cfg(test)]
pub(crate) fn test_v2(state: crate::state::GatewayState) -> (Arc<BridgeState>, Router<()>) {
    let st = Arc::new(BridgeState::new(state));
    let router = events_router(st.clone());
    (st, router)
}

fn events_router(st: Arc<BridgeState>) -> Router<()> {
    Router::new()
        .route("/v1/magpie/route-events/v2", get(stream_events))
        .route(
            "/v1/magpie/route-events/v2/snapshot",
            get(snapshot_events),
        )
        .with_state(st)
}

#[derive(Debug, Deserialize, Default)]
struct EventsQuery {
    after: Option<String>,
}

/// 门闸裁决：把宿主请求折算成 core `AccessParams` 并裁决。
fn gate(
    st: &BridgeState,
    req: &Request,
) -> Result<(), Response> {
    let peer = effective_peer(req);
    let headers = req.headers();
    let local = match peer {
        Some(p) => p.ip().is_loopback(),
        None => {
            let (bind_loop, allow_non_loop) = match st.gateway.config.try_read() {
                Ok(cfg) => (
                    cfg.bind_addr.eq_ignore_ascii_case("localhost")
                        || cfg
                            .bind_addr
                            .parse::<std::net::IpAddr>()
                            .map(|ip| ip.is_loopback())
                            .unwrap_or(false),
                    cfg.allow_non_loopback,
                ),
                Err(_) => (false, true),
            };
            bind_loop && !allow_non_loop
        }
    };
    let allow_non_loop = match st.gateway.config.try_read() {
        Ok(cfg) => cfg.allow_non_loopback,
        Err(_) => true,
    };

    let token = extract_token(headers);
    let record = token.as_ref().and_then(|t| st.gateway.keys.verify(t));
    let held = record.as_ref().map(key_is_held).unwrap_or(false);

    let params = AccessParams {
        peer_is_loopback: local,
        shared_on_lan: allow_non_loop,
        key_present: token.is_some(),
        key_enabled: record.is_some(),
        key_read_only: false,
        key_held_budget: held,
        key_restricted_models: false,
        key_restricted_accounts: record
            .as_ref()
            .map(|r| matches!(r.scope_mode, ScopeMode::Selected))
            .unwrap_or(false),
    };
    let decision = route_events_access(&params);
    if decision.allowed {
        Ok(())
    } else {
        let status = StatusCode::from_u16(decision.status).unwrap_or(StatusCode::FORBIDDEN);
        let code = decision.code.as_deref().unwrap_or("route_events_refused");
        Err((
            status,
            [
                (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
            json!({ "ok": false, "error": { "code": code, "message": sanitize(&decision.message) } })
                .to_string(),
        )
            .into_response())
    }
}

/// `GET /v1/magpie/route-events/v2`：SSE 升级流。
async fn stream_events(
    State(st): State<Arc<BridgeState>>,
    Query(q): Query<EventsQuery>,
    req: Request,
) -> Response {
    if let Err(resp) = gate(&st, &req) {
        return resp;
    }

    let last_event_id = req
        .headers()
        .get(HeaderName::from_static("last-event-id"))
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let cursor = last_event_id.or(q.after);

    let log = st.events.clone();
    let initial = match cursor.clone() {
        Some(c) => log.lock().await.after(c.as_str()),
        // 无游标：从 epoch:0 重放全部 retained 事件（与既有 compat 端面口径一致）。
        None => {
            let g = log.lock().await;
            let seed = format!("{}:0", g.epoch());
            g.after(seed.as_str())
        }
    };

    // 游标失效且尚无在途事件：上游口径回 409（需要先拉 snapshot）。
    if let Err(_) = initial {
        if log.lock().await.active() == 0 {
            return (
                StatusCode::CONFLICT,
                [
                    (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
                    (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
                ],
                json!({
                    "ok": false,
                    "error": {
                        "code": "snapshot_required",
                        "message": "流尚未开始，先拉 /v1/magpie/route-events/v2/snapshot",
                    },
                })
                .to_string(),
            )
                .into_response();
        }
    }

    let token = extract_token(req.headers());
    let cursor_seed = match cursor {
        Some(c) => c,
        None => {
            let g = log.lock().await;
            format!("{}:0", g.epoch())
        }
    };

    let body = Body::from_stream(async_stream::stream! {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let mut session = StreamSession::new(cursor_seed.clone(), now_ms);
        loop {
            let now_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let key_enabled = token
                .as_ref()
                .map(|t| st.gateway.keys.verify(t).is_some())
                .unwrap_or(true);
            let out = {
                let guard = log.lock().await;
                session.poll(now_ms, &guard, key_enabled, false)
            };
            let mut ended = false;
            for item in out {
                match item {
                    StreamOutput::Head => {}
                    StreamOutput::EventFrame(frame) => {
                        yield Ok::<_, std::io::Error>(axum::body::Bytes::from(frame));
                    }
                    StreamOutput::ResetRequired { .. } | StreamOutput::Close { .. } => {
                        ended = true;
                    }
                }
            }
            if ended || session.ended() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });

    sse_response(body)
}

/// `GET /v1/magpie/route-events/v2/snapshot`：当前在途路由快照。
async fn snapshot_events(
    State(st): State<Arc<BridgeState>>,
    req: Request,
) -> Response {
    if let Err(resp) = gate(&st, &req) {
        return resp;
    }
    let log = st.events.lock().await;
    let snap = log.snapshot();
    success(json!({
        "cursor": snap.cursor,
        "active": snap.active,
        "routes": snap.routes,
    }))
}

fn sse_response(body: Body) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (header::CONNECTION, HeaderValue::from_static("keep-alive")),
        ],
        body,
    )
        .into_response()
}

/// 记录钩子：供中继层 / 测试把一条在途路由写入 v2 环形日志并同步进快照表。
#[allow(dead_code)]
pub(crate) async fn record_input(st: &BridgeState, input: &RouteInput, kind: &str) {
    let mut log = st.events.lock().await;
    log.push_activity(input, kind);
    log.upsert(activity_of(input));
}
