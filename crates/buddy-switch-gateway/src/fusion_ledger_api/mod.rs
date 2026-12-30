//! 双上游融合 COMP-23 网关 HTTP 端面（主 Agent 集成模块）：
//! 把 `buddy_switch_core::modules::fusion_ledger_honesty` 的账本诚实性能力挂到真实 axum 路由上。
//!
//! 挂载路由（严格对齐上游 Magpie `gateway.go:1564-1568`，不与其他融合模块冲突）：
//! - `GET  /v1/magpie/usage`          → 汇总（held Key 403 `gateway_key_held`，指向 requests 路由）
//! - `GET  /v1/magpie/usage/requests` → 完整调用明细 / 游标 feed / `limit` 分页
//! - `POST /v1/magpie/usage/requests` → 外部客户端上报调用（24 字段白名单、`rid` 幂等、整批原子写、32 MiB 上限）
//! - `GET  /v1/magpie/quotas/history` → 配额/余额历史曲线与失败缺口 `misses` 区间
//!
//! 中间件位置：位于外层 `browser_guard` / `body_limit_envelope` 之外（与 Key 门户同级）：
//! - 不被 LLM 提示词隐私遮罩改写上报的原始数值/错误文本；
//! - 不被网关默认 `max_body_mb` 抢先用项目信封返回 413，而是按上游精确 32 MiB 契约返回 `request_too_large`；
//! - 自带同源 `Origin` / `Sec-Fetch-Site` 非 GET CSRF 拒绝（跨站非 GET 一律 403，非浏览器脚本不受影响）。

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, Router};
use buddy_switch_core::modules::fusion_ledger_honesty::ingest::INGEST_MAX_BODY;
use buddy_switch_core::modules::fusion_ledger_honesty::{
    write_error_reply, CallerIdentity, HttpReply, LedgerStore,
};

use crate::apikey::{ApiKeyRecord, QuotaMode, ScopeMode};
use crate::fusion_child_key_auth::{portal_root_dir, try_authenticate_child, CHILD_KEY_SECRET_PREFIX};
use crate::state::GatewayState;

#[cfg(test)]
mod tests;

#[derive(Clone)]
struct LedgerApiState {
    gateway: GatewayState,
    store: Arc<LedgerStore>,
}

/// 默认磁盘账本路径（`kept-calls/` 自动落在其父目录 `<store_dir>/usage-ledger/` 下）。
pub fn default_ledger_db_path() -> PathBuf {
    buddy_switch_core::modules::config::store_dir()
        .join("usage-ledger")
        .join("ledger.sqlite")
}

/// 进程级共享账本（懒打开；打开失败不 panic，记一次 `None` 并让路由 503 fail-closed）。
pub fn shared_ledger_store() -> Option<Arc<LedgerStore>> {
    static SHARED: OnceLock<Option<Arc<LedgerStore>>> = OnceLock::new();
    SHARED
        .get_or_init(|| match LedgerStore::open(default_ledger_db_path()) {
            Ok(s) => Some(Arc::new(s)),
            Err(e) => {
                eprintln!("[fusion_ledger_api] open usage ledger failed: {e}");
                None
            }
        })
        .clone()
}

/// 生产挂载入口：返回已完成状态绑定的 `axum::Router`（`Router<()>`）。
pub fn usage_ledger_router(gateway: GatewayState) -> axum::Router {
    match shared_ledger_store() {
        Some(store) => ledger_router_with_store(gateway, store),
        None => unavailable_router("usage ledger store is not available (open failed; see gateway log)"),
    }
}

fn unavailable_router(reason: &str) -> axum::Router {
    let reason = Arc::new(reason.to_string());
    async fn fail_closed(State(reason): State<Arc<String>>) -> Response {
        write_error_reply(503, &reason, None, None).into_http_response()
    }
    Router::new()
        .route("/v1/magpie/usage", get(fail_closed))
        .route("/v1/magpie/usage/requests", get(fail_closed).post(fail_closed))
        .route("/v1/magpie/quotas/history", get(fail_closed))
        .with_state(reason)
}

/// 测试与自定义宿主入口：显式注入 `LedgerStore`。
pub fn ledger_router_with_store(gateway: GatewayState, store: Arc<LedgerStore>) -> axum::Router {
    let api_state = Arc::new(LedgerApiState { gateway, store });
    Router::new()
        .route("/v1/magpie/usage", get(summary_handler))
        .route("/v1/magpie/usage/requests", get(requests_handler).post(ingest_handler))
        .route("/v1/magpie/quotas/history", get(quota_history_handler))
        .with_state(api_state)
}

fn now_unix_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

trait IntoHttpResponse {
    fn into_http_response(self) -> Response;
}

impl IntoHttpResponse for HttpReply {
    fn into_http_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (
            status,
            [(header::CONTENT_TYPE, HeaderValue::from_static("application/json")), (header::CACHE_CONTROL, HeaderValue::from_static("no-store"))],
            self.to_json_string(),
        )
            .into_response()
    }
}

fn effective_peer(req: &axum::extract::Request) -> Option<SocketAddr> {
    req.extensions()
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0)
        .or_else(crate::socket_stats::current_peer_addr)
}

fn bearer_or_x_api_key(headers: &HeaderMap) -> Option<String> {
    if let Some(v) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        let t = v.trim();
        if t.len() > 7 && t[..7].eq_ignore_ascii_case("bearer ") {
            let token = t[7..].trim();
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
    }
    headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// 从真实连接对端 IP + HTTP 头 + 网关真实 Key 台账解析 `CallerIdentity`。
///
/// - `peer` 取自 `ConnectInfo` 或 socket_stats（**绝不信任可伪造的 X-Forwarded-For**）；
/// - `peer == None`（例如进程内 merge 到宿主 Router 或 `oneshot`）时，仅当网关配置为纯回环监听且未开
///   `allow_non_loopback` 才视为本机，否则保守视为非本机；
/// - 非本机访问必须携带有效的网关 Key（或有效未吊销的子 Key）：
///   无有效 Key → `Err(401 authentication_error)`；有有效 Key → `shared_with_key = true`；
/// - `limited`（预算/额度受限）：`budget_usd_daily/monthly` 非空，或 `quota_mode == Limited` 且 `quota_limit > 0`；
/// - `restricted`（模型/账号受限）：`scope_mode == Selected`，或子 Key 配置了模型白名单；
/// - `from_browser` 复用 `fusion_gw_compat::local_guard::looks_browser_origin`（上游 `lan.go` `fromBrowser` 同口径）。
pub fn caller_from_parts(
    gateway: &GatewayState,
    peer: Option<SocketAddr>,
    headers: &HeaderMap,
) -> Result<CallerIdentity, HttpReply> {
    let local = match peer {
        Some(p) => p.ip().is_loopback(),
        None => {
            let (bind_loop, allow_non_loop) = match gateway.config.try_read() {
                Ok(cfg) => (
                    cfg.bind_addr.eq_ignore_ascii_case("localhost")
                        || cfg
                            .bind_addr
                            .parse::<IpAddr>()
                            .map(|ip| ip.is_loopback())
                            .unwrap_or(false),
                    cfg.allow_non_loopback,
                ),
                Err(_) => (false, true),
            };
            bind_loop && !allow_non_loop
        }
    };

    let presented = bearer_or_x_api_key(headers);
    let record: Option<ApiKeyRecord> = match &presented {
        Some(tok) => {
            if let Some(r) = gateway.keys.verify(tok) {
                Some(r)
            } else if tok.starts_with(CHILD_KEY_SECRET_PREFIX) {
                try_authenticate_child(gateway, tok).ok().flatten()
            } else {
                None
            }
        }
        None => None,
    };

    let mut key_id = String::new();
    let mut limited = false;
    let mut restricted = false;

    if let Some(rec) = &record {
        key_id = rec.id.clone();
        limited = rec.budget_usd_daily.is_some()
            || rec.budget_usd_monthly.is_some()
            || (rec.quota_mode == QuotaMode::Limited && rec.quota_limit > 0);
        restricted = rec.scope_mode == ScopeMode::Selected;

        // 子 Key 若只配了模型白名单（accounts 未限定），仍需识别为受限 Key：
        if let Some(child_id) = rec.id.strip_prefix(crate::fusion_child_key_auth::CHILD_RECORD_ID_PREFIX) {
            let ledger = crate::fusion_key_portal::child_keys::ChildKeyLedger::new(portal_root_dir());
            if let Ok(list) = ledger.load() {
                if let Some(c) = list.iter().find(|c| c.id == child_id) {
                    if c.policy.models.is_some() {
                        restricted = true;
                    }
                }
            }
        }
    }

    if !local {
        if record.is_none() {
            return Err(write_error_reply(
                401,
                "magpie's usage is told to another machine only with an enabled gateway key (Authorization: Bearer <key> or x-api-key: <key>)",
                None,
                None,
            ));
        }
    }

    Ok(CallerIdentity {
        local,
        shared_with_key: !local && !key_id.is_empty(),
        key_id,
        from_browser: crate::fusion_gw_compat::local_guard::looks_browser_origin(headers),
        limited,
        restricted,
    })
}

async fn summary_handler(State(st): State<Arc<LedgerApiState>>, req: axum::extract::Request) -> Response {
    let headers = req.headers().clone();
    let query = req.uri().query().unwrap_or("").to_string();
    let peer = effective_peer(&req);
    let caller = match caller_from_parts(&st.gateway, peer, &headers) {
        Ok(c) => c,
        Err(e) => return e.into_http_response(),
    };
    st.store.get_summary(&query, now_unix_ms(), &caller).into_http_response()
}

async fn requests_handler(State(st): State<Arc<LedgerApiState>>, req: axum::extract::Request) -> Response {
    let headers = req.headers().clone();
    let query = req.uri().query().unwrap_or("").to_string();
    let peer = effective_peer(&req);
    let caller = match caller_from_parts(&st.gateway, peer, &headers) {
        Ok(c) => c,
        Err(e) => return e.into_http_response(),
    };
    st.store.get_requests(&query, now_unix_ms(), &caller).into_http_response()
}

async fn quota_history_handler(State(st): State<Arc<LedgerApiState>>, req: axum::extract::Request) -> Response {
    let headers = req.headers().clone();
    let query = req.uri().query().unwrap_or("").to_string();
    let peer = effective_peer(&req);
    let caller = match caller_from_parts(&st.gateway, peer, &headers) {
        Ok(c) => c,
        Err(e) => return e.into_http_response(),
    };
    st.store.get_quotas_history(&query, now_unix_ms() / 1000, &caller).into_http_response()
}

fn non_get_cross_site_refusal(method: &axum::http::Method, headers: &HeaderMap) -> Option<HttpReply> {
    if method == axum::http::Method::GET || method == axum::http::Method::HEAD || method == axum::http::Method::OPTIONS {
        return None;
    }
    let fetch_site = headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase());
    if fetch_site.as_deref() == Some("cross-site") {
        return Some(write_error_reply(
            403,
            "cross-site browser requests are refused on usage reporting",
            None,
            None,
        ));
    }

    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !origin.eq_ignore_ascii_case("null") {
            if let Ok(uri) = origin.parse::<axum::http::Uri>() {
                if let (Some(ohost), Some(hhost)) = (
                    uri.authority().map(|a| a.as_str().to_ascii_lowercase()),
                    headers.get(header::HOST).and_then(|h| h.to_str().ok()).map(|h| h.trim().to_ascii_lowercase()),
                ) {
                    if ohost != hhost {
                        // 同源 localhost vs 127.0.0.1 视为同源回环，其余 authority 不一致一律拒绝
                        let loop_pair = |a: &str| {
                            a.starts_with("localhost:") || a.starts_with("127.0.0.1:") || a.starts_with("[::1]:") || a == "localhost" || a == "127.0.0.1"
                        };
                        if !(loop_pair(&ohost) && loop_pair(&hhost)) {
                            return Some(write_error_reply(
                                403,
                                "cross-origin browser requests are refused on usage reporting",
                                None,
                                None,
                            ));
                        }
                    }
                }
            }
        }
    }
    None
}

async fn ingest_handler(State(st): State<Arc<LedgerApiState>>, req: axum::extract::Request) -> Response {
    let (parts, body) = req.into_parts();
    let headers = parts.headers;
    let peer = parts
        .extensions
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0)
        .or_else(crate::socket_stats::current_peer_addr);

    if let Some(refuse) = non_get_cross_site_refusal(&parts.method, &headers) {
        return refuse.into_http_response();
    }
    let caller = match caller_from_parts(&st.gateway, peer, &headers) {
        Ok(c) => c,
        Err(e) => return e.into_http_response(),
    };

    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    // 显式上限 INGEST_MAX_BODY + 1（不依赖 axum 默认 2 MiB body limit，超限由我们返回上游精确 413 JSON）
    let limit_bytes = INGEST_MAX_BODY.saturating_add(1);
    match axum::body::to_bytes(body, limit_bytes).await {
        Ok(bytes) => {
            if bytes.len() > INGEST_MAX_BODY {
                // 与 `ingest.rs` 长度上限报错完全同一文案与 JSON 形状
                let msg = format!(
                    "the body is over {INGEST_MAX_BODY} bytes: send at most {} records a post — This is a request-body byte limit, not the model's context: compact the conversation (/compact in Codex or Claude Code), or start a new one with a short summary; fewer images or smaller tool results also help.",
                    buddy_switch_core::modules::fusion_ledger_honesty::ingest::INGEST_MAX_RECORDS
                );
                write_error_reply(413, &msg, None, None).into_http_response()
            } else {
                st.store
                    .post_usage_ingest(&bytes, &content_type, now_unix_ms(), &caller)
                    .into_http_response()
            }
        }
        Err(_) => {
            let msg = format!(
                "the body is over {INGEST_MAX_BODY} bytes: send at most {} records a post — This is a request-body byte limit, not the model's context",
                buddy_switch_core::modules::fusion_ledger_honesty::ingest::INGEST_MAX_RECORDS
            );
            write_error_reply(413, &msg, None, None).into_http_response()
        }
    }
}
