//! COMP-17 · 并发状态 / 解除限制（unrest）/ 读数传话（told）兼容端点。
//!
//! 上游锚点（magpie `internal/gateway/`）：
//! - `GET /v1/magpie/concurrency` → `concurrency.go:683`，响应
//!   `{object:"concurrency", active, waiting, requests, keys, tools, data}`；
//! - `POST /v1/magpie/unrest` → `unrest_owner.go`，请求 `{key, all}`，
//!   响应 `{lifted, count?}`；
//! - `GET/POST /v1/magpie/told` → `told_owner.go:250`。
//!
//! **fail-closed 契约**：后端 Provider 未注入时，这些端点一律返回 503 错误信封，
//! 绝不返回伪造的 200 / 空成功数据。所有端点先过本地管理面守卫（[`local_guard`]）。

use std::sync::Arc;

#[cfg(test)]
use axum::body::Body;
use axum::extract::{Extension, Request};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use serde::Deserialize;
use serde_json::json;

use super::local_guard::{allow_local_admin, rejection_response};
use super::FusionCompatState;

// ---------------------------------------------------------------------------
// 后端注入契约
// ---------------------------------------------------------------------------

/// 单条并发车道（对齐上游 `Lane{busy, waiting, limit}`）。
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct ConcurrencyLane {
    pub who: String,
    pub busy: u64,
    pub waiting: u64,
    pub limit: u64,
}

/// 并发快照（上游 `concurrency` 响应字段子集）。
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct ConcurrencySnapshot {
    pub active: u64,
    pub waiting: u64,
    pub requests: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lanes: Vec<ConcurrencyLane>,
    /// 是否处于上游 `ServedBusy`（满员 / 熔断拒绝态）。
    pub served_busy: bool,
}

/// 并发状态后端：由宿主层接入真实账本/熔断器后注入。
pub trait ConcurrencyProvider: Send + Sync + 'static {
    fn snapshot(&self) -> ConcurrencySnapshot;
}

/// 解除限制后端：把某把 Key（或全部）从休息/熔断拒绝中放行。
pub trait UnrestProvider: Send + Sync + 'static {
    /// 返回 `(lifted, count)`；`count` 仅 `all=true` 时提供。
    fn lift(&self, key: &str, all: bool) -> (bool, Option<usize>);
}

/// 读数传话后端：eased 模型查询 + 各类 word 上报。
pub trait ToldProvider: Send + Sync + 'static {
    fn eased_models(&self, agent: &str, user: &str) -> Vec<String>;
    fn tell(&self, word: &ToldWord) -> Result<(), String>;
}

/// 合法 `told` 取值（上游 `told_owner.go:279` 白名单）。
pub const TOLD_WORDS: [&str; 6] = ["eased", "renewed", "started", "credits", "plan", "moved"];

// ---------------------------------------------------------------------------
// 路由
// ---------------------------------------------------------------------------

/// 构造本模块子路由（`Router<()>`，可直接 merge 进主路由）。
pub fn router(state: Arc<FusionCompatState>) -> Router<()> {
    Router::new()
        .route("/v1/magpie/concurrency", get(concurrency))
        .route("/v1/magpie/unrest", post(unrest))
        .route("/v1/magpie/told", get(told_get).post(told_post))
        .layer(axum::Extension(state))
}

fn peer_from(_req: &Request) -> Option<std::net::SocketAddr> {
    crate::socket_stats::current_peer_addr()
}

fn unavailable_response(message: &str) -> Response {
    let body = json!({
        "error": {
            "message": message,
            "type": "unavailable",
            "code": "err.compat.backend_not_injected",
        }
    });
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
        body.to_string(),
    )
        .into_response()
}

async fn concurrency(
    Extension(state): Extension<Arc<FusionCompatState>>,
    req: Request,
) -> Response {
    let headers = req.headers().clone();
    if let Err(rejection) = allow_local_admin(peer_from(&req), &headers) {
        return rejection_response(rejection);
    }
    let Some(provider) = &state.concurrency else {
        return unavailable_response("并发状态后端未注入");
    };
    let snapshot = provider.snapshot();
    // 上游原生形状补充：`data` 为 `map[string]Lane{busy,waiting,limit}`（上游 `s.Lanes()` 返回 map），
    // `keys` 为按 Key 车道的 map（本仓把 `who` 以 `key:` 前缀标识的车道归入 keys），
    // `tools` 为工具侧在途计数（`tool:` 前缀车道的 busy 合计）。
    // 既有 `active/waiting/requests/lanes/served_busy` 字段保持原样不变，不破坏早期调用方与测试。
    let mut data_map = serde_json::Map::new();
    let mut keys_map = serde_json::Map::new();
    let mut tools_sum: u64 = 0;
    for l in &snapshot.lanes {
        let lane_val = json!({"busy": l.busy, "waiting": l.waiting, "limit": l.limit});
        if let Some(key_id) = l.who.strip_prefix("key:") {
            keys_map.insert(key_id.to_string(), lane_val);
        } else if let Some(_tool) = l.who.strip_prefix("tool:") {
            tools_sum = tools_sum.saturating_add(l.busy);
            data_map.insert(l.who.clone(), lane_val);
        } else {
            data_map.insert(l.who.clone(), lane_val);
        }
    }
    let body = json!({
        "object": "concurrency",
        "active": snapshot.active,
        "waiting": snapshot.waiting,
        "requests": snapshot.requests,
        "lanes": snapshot.lanes,
        "served_busy": snapshot.served_busy,
        "data": serde_json::Value::Object(data_map),
        "keys": serde_json::Value::Object(keys_map),
        "tools": tools_sum,
    });
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
        body.to_string(),
    )
        .into_response()
}

#[derive(Deserialize)]
struct UnrestBody {
    #[serde(default)]
    key: String,
    #[serde(default)]
    all: bool,
}

async fn unrest(
    Extension(state): Extension<Arc<FusionCompatState>>,
    req: Request,
) -> Response {
    let headers = req.headers().clone();
    if let Err(rejection) = allow_local_admin(peer_from(&req), &headers) {
        return rejection_response(rejection);
    }
    // COMP-17 ③ 网页 fetch 调 /unrest 必须 403：即便浏览器在回环地址，带 Origin 或 Sec-Fetch-Site 的请求
    // 也绝不放行解除路由冷却（对齐上游 fromBrowser 防 CSRF 语义）。
    if headers.get(header::ORIGIN).map(|v| !v.is_empty()).unwrap_or(false)
        || headers.get("sec-fetch-site").map(|v| !v.is_empty()).unwrap_or(false)
    {
        return (
            StatusCode::FORBIDDEN,
            [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
            json!({"error":{"message":"browser origin is not allowed to lift cooldowns","type":"permission_error","code":"err.compat.browser_origin"}}).to_string(),
        )
            .into_response();
    }
    let Some(provider) = &state.unrest else {
        return unavailable_response("解除限制后端未注入");
    };
    let bytes = match axum::body::to_bytes(req.into_body(), 64 << 10).await {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
                json!({"error":{"message":e.to_string(),"type":"bad_request","code":"err.compat.bad_body"}}).to_string(),
            )
                .into_response();
        }
    };
    let body: UnrestBody = match serde_json::from_slice(&bytes) {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
                json!({"error":{"message":e.to_string(),"type":"bad_request","code":"err.compat.bad_body"}}).to_string(),
            )
                .into_response();
        }
    };
    if !body.all && body.key.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
            json!({"error":{"message":"需要 key 或 all=true","type":"bad_request","code":"err.compat.missing_key"}}).to_string(),
        )
            .into_response();
    }
    let (lifted, count) = provider.lift(&body.key, body.all);
    let mut out = json!({ "lifted": lifted });
    if let Some(count) = count {
        out["count"] = json!(count);
    }
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
        out.to_string(),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct ToldWord {
    pub told: String,
    #[serde(default)]
    pub agent: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub room: Vec<String>,
    #[serde(default)]
    pub was: Vec<u64>,
}

async fn told_get(
    Extension(state): Extension<Arc<FusionCompatState>>,
    axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>,
    req: Request,
) -> Response {
    let headers = req.headers().clone();
    if let Err(rejection) = allow_local_admin(peer_from(&req), &headers) {
        return rejection_response(rejection);
    }
    let Some(provider) = &state.told else {
        return unavailable_response("读数传话后端未注入");
    };
    let agent = query.get("agent").cloned().unwrap_or_default();
    let user = query.get("user").cloned().unwrap_or_default();
    if agent.is_empty() && user.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
            json!({"error":{"message":"name the account: ?agent=…&user=…","type":"bad_request","code":"err.compat.missing_account"}}).to_string(),
        )
            .into_response();
    }
    let models = provider.eased_models(&agent, &user);
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
        json!({ "models": models }).to_string(),
    )
        .into_response()
}

async fn told_post(
    Extension(state): Extension<Arc<FusionCompatState>>,
    req: Request,
) -> Response {
    let headers = req.headers().clone();
    if let Err(rejection) = allow_local_admin(peer_from(&req), &headers) {
        return rejection_response(rejection);
    }
    // 校验先于后端注入检查：非法 body / 白名单外 told / 缺账号一律 400，
    // 不触达未注入的后端。
    let bytes = match axum::body::to_bytes(req.into_body(), 64 << 10).await {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
                json!({"error":{"message":e.to_string(),"type":"bad_request","code":"err.compat.bad_body"}}).to_string(),
            )
                .into_response();
        }
    };
    let word: ToldWord = match serde_json::from_slice(&bytes) {
        Ok(w) => w,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
                json!({"error":{"message":e.to_string(),"type":"bad_request","code":"err.compat.bad_body"}}).to_string(),
            )
                .into_response();
        }
    };
    if !TOLD_WORDS.contains(&word.told.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
            json!({"error":{"message":format!("told must be one of {}", TOLD_WORDS.join(", ")),"type":"bad_request","code":"err.compat.bad_told"}}).to_string(),
        )
            .into_response();
    }
    if word.agent.is_empty() && word.user.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
            json!({"error":{"message":"name the word and the account","type":"bad_request","code":"err.compat.missing_account"}}).to_string(),
        )
            .into_response();
    }
    let Some(provider) = &state.told else {
        return unavailable_response("读数传话后端未注入");
    };
    match provider.tell(&word) {
        Ok(()) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
            json!({ "told": word.told }).to_string(),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
            json!({"error":{"message":e,"type":"tell_failed","code":"err.compat.tell_failed"}}).to_string(),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::http::Request;
    use tower::ServiceExt;

    struct FakeConcurrency;
    impl ConcurrencyProvider for FakeConcurrency {
        fn snapshot(&self) -> ConcurrencySnapshot {
            ConcurrencySnapshot {
                active: 3,
                waiting: 1,
                requests: 12,
                lanes: vec![ConcurrencyLane {
                    who: "trae#key-1".into(),
                    busy: 2,
                    waiting: 1,
                    limit: 4,
                }],
                served_busy: false,
            }
        }
    }

    #[tokio::test]
    async fn concurrency_fails_closed_without_provider() {
        let state = Arc::new(FusionCompatState::default());
        let app = router(state);
        let res = app
            .oneshot(
                Request::builder()
                    .uri("/v1/magpie/concurrency")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn concurrency_returns_snapshot_when_injected() {
        let mut state = FusionCompatState::default();
        state.concurrency = Some(Arc::new(FakeConcurrency));
        let app = router(Arc::new(state));
        let res = app
            .oneshot(
                Request::builder()
                    .uri("/v1/magpie/concurrency")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["object"], "concurrency");
        assert_eq!(v["active"], 3);
        assert_eq!(v["waiting"], 1);
        assert_eq!(v["lanes"][0]["who"], "trae#key-1");
    }

    #[tokio::test]
    async fn unrest_fails_closed_without_provider() {
        let state = Arc::new(FusionCompatState::default());
        let app = router(state);
        let res = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/magpie/unrest")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"key":"k1"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn told_post_rejects_unknown_word_without_provider_call() {
        let state = Arc::new(FusionCompatState::default());
        let app = router(state);
        let res = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/magpie/told")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"told":"bogus","agent":"a","user":"u"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        // 校验先于后端注入检查：400，而不是 503。
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }
}
