//! `/v1/magpie/route` 与 `/v1/magpie/plan` 本地聚合端面。
//!
//! 无远程上游配置时返回本地聚合空态：route 未命中返回 `route: null`；plan 返回空
//! `members`。数据来自进程内 route-events v2 环形日志与账号池快照，不做远程转发。

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::Response;
use serde::Deserialize;
use serde_json::{json, Value};

use super::guard::{authenticate, success};
use super::BridgeState;

#[derive(Debug, Deserialize, Default)]
pub(crate) struct RouteQuery {
    session: Option<String>,
    id: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct PlanQuery {
    model: Option<String>,
}

/// `GET /v1/magpie/route`：按 session / id 取当前在途路由。
pub(crate) async fn route_handler(
    State(st): State<Arc<BridgeState>>,
    Query(q): Query<RouteQuery>,
    req: axum::extract::Request,
) -> Response {
    let peer = super::guard::effective_peer(&req);
    let headers = req.headers().clone();
    if let Err(resp) = authenticate(&st.gateway, peer, &headers) {
        return resp;
    }

    let log = st.events.lock().await;
    let snap = log.snapshot();
    let route = snap.routes.into_iter().find(|a| {
        if let Some(id) = q.id.as_deref() {
            return a.id == id;
        }
        if let Some(session) = q.session.as_deref() {
            return a.agent == session;
        }
        false
    });

    success(json!({
        "session": q.session,
        "seq": snap.active,
        "route": route,
    }))
}

/// `GET /v1/magpie/plan`：按 model 取路由计划（池内账号本地聚合）。
pub(crate) async fn plan_handler(
    State(st): State<Arc<BridgeState>>,
    Query(q): Query<PlanQuery>,
    req: axum::extract::Request,
) -> Response {
    let peer = super::guard::effective_peer(&req);
    let headers = req.headers().clone();
    if let Err(resp) = authenticate(&st.gateway, peer, &headers) {
        return resp;
    }

    let model = q.model.unwrap_or_default();
    let pool = st.gateway.pool.read().await;
    let members: Vec<Value> = pool
        .entries()
        .map(|e| {
            let model_available = if model.is_empty() {
                false
            } else {
                e.model_ema(&model).is_some()
            };
            json!({
                "id": e.uid,
                "nickname": e.nickname,
                "present": e.present_in_store,
                "needs_relogin": e.needs_relogin,
                "model_available": model_available,
            })
        })
        .collect();

    success(json!({
        "id": model,
        "name": model,
        "rests": false,
        "members": members,
        "subs": [],
    }))
}
