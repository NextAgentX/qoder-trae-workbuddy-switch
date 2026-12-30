//! COMP-15 · 模型目录目录裁剪 + 搜索请求校验兼容端点。
//!
//! 上游锚点（magpie `internal/gateway/`）：
//! - `codex_catalog.go:34`：目录体上限 [`MAX_MODEL_CATALOG_BYTES`]（1 MiB）；
//!   超出部分从尾部条目起丢弃，丢弃数量写入 `X-Magpie-Left-Out`；
//!   信封形状 `{"models":[…]}\n`（HTML 转义关闭）。
//! - `search_api.go:556` / `search.go`：`query` 必填；`max_results` 1..50；
//!   `snippet_max_length` 默认 [`DEFAULT_SNIPPET_MAX_LENGTH`]（上游 `pageText = 1500`，
//!   `search_api.go:63`）。
//!
//! **fail-closed**：目录 / 搜索后端未注入时返回 503；请求体校验失败先于后端返回 400。

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Extension, Request};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use serde_json::Value;

use super::local_guard::{allow_local_admin, rejection_response};
use super::FusionCompatState;

/// 目录响应体字节硬顶（上游 `codexCatalogMost = 1 << 20`，codex_catalog.go:34）。
pub const MAX_MODEL_CATALOG_BYTES: usize = 1 << 20;

/// `max_results` 下界（上游搜索计数下限 1）。
pub const SEARCH_MIN_RESULTS: u64 = 1;
/// `max_results` 上界（COMP-15 / 主方案 §8.6.3：1..50；keenable 上游 `min(n,50)`）。
pub const SEARCH_MAX_RESULTS: u64 = 50;
/// `max_results` 缺省值（上游 `SearchCountDefault = 6`，settings.go:2436）。
pub const SEARCH_DEFAULT_RESULTS: u64 = 6;
/// `snippet_max_length` 缺省值（上游 `pageText = 1500`，search_api.go:63）。
pub const DEFAULT_SNIPPET_MAX_LENGTH: u64 = 1500;

// ---------------------------------------------------------------------------
// 目录裁剪（纯函数）
// ---------------------------------------------------------------------------

/// 把模型条目组装成上游形状的目录信封；超出 [`MAX_MODEL_CATALOG_BYTES`] 的条目从尾部起丢弃。
///
/// 返回 `(envelope, left_out)`。条目按传入顺序保留在前；丢弃计数与上游
/// `X-Magpie-Left-Out` 语义一致。
pub fn build_catalog_envelope(models: &[Value]) -> (Vec<u8>, usize) {
    const HEAD: &[u8] = b"{\"models\":[";
    const TAIL: &[u8] = b"]}\n";

    let mut out: Vec<u8> = HEAD.to_vec();
    let mut kept = 0usize;
    let mut left_out = 0usize;

    for model in models {
        let raw = match serde_json::to_vec(model) {
            Ok(v) => v,
            Err(_) => {
                left_out += 1;
                continue;
            }
        };
        let separator = if kept > 0 { 1 } else { 0 };
        if out.len() + separator + raw.len() + TAIL.len() > MAX_MODEL_CATALOG_BYTES {
            left_out += 1;
            continue;
        }
        if kept > 0 {
            out.push(b',');
        }
        out.extend_from_slice(&raw);
        kept += 1;
    }
    out.extend_from_slice(TAIL);
    (out, left_out)
}

// ---------------------------------------------------------------------------
// 搜索请求校验（纯函数）
// ---------------------------------------------------------------------------

/// 校验通过的搜索查询规格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuerySpec {
    pub query: String,
    pub max_results: u64,
    pub snippet_max_length: u64,
    /// `max_results` 是否被夹紧到区间内。
    pub results_clamped: bool,
}

/// 校验失败：字段 + 机器码 + 可读文案。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchValidationError {
    pub field: &'static str,
    pub code: &'static str,
    pub message: String,
}

/// 校验搜索请求体。`body` 为解析后的 JSON 对象；非对象 / 缺 query 均报错。
pub fn validate_search_request(body: &Value) -> Result<SearchQuerySpec, SearchValidationError> {
    let obj = body.as_object().ok_or(SearchValidationError {
        field: "body",
        code: "err.compat.search.not_object",
        message: "请求体必须是 JSON 对象".to_string(),
    })?;

    let query = obj
        .get("query")
        .or_else(|| obj.get("q"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(SearchValidationError {
            field: "query",
            code: "err.compat.search.missing_query",
            message: "query 不能为空".to_string(),
        })?
        .to_string();

    let mut results_clamped = false;
    let max_results = match obj.get("max_results").or_else(|| obj.get("limit")) {
        None => SEARCH_DEFAULT_RESULTS,
        Some(Value::Number(n)) => {
            let Some(f) = n.as_f64() else {
                return Err(SearchValidationError {
                    field: "max_results",
                    code: "err.compat.search.not_integer",
                    message: "max_results 必须是整数".to_string(),
                });
            };
            if !f.fract().eq(&0.0) || f < 0.0 {
                return Err(SearchValidationError {
                    field: "max_results",
                    code: "err.compat.search.not_integer",
                    message: "max_results 必须是非负整数（0 按下限 1 夹紧）".to_string(),
                });
            }
            let raw = f as u64;
            let clamped = raw.clamp(SEARCH_MIN_RESULTS, SEARCH_MAX_RESULTS);
            results_clamped = clamped != raw;
            clamped
        }
        Some(_) => {
            return Err(SearchValidationError {
                field: "max_results",
                code: "err.compat.search.not_integer",
                message: "max_results 必须是数字".to_string(),
            })
        }
    };

    let snippet_max_length = match obj.get("snippet_max_length") {
        None => DEFAULT_SNIPPET_MAX_LENGTH,
        Some(Value::Number(n)) => {
            let Some(f) = n.as_f64() else {
                return Err(SearchValidationError {
                    field: "snippet_max_length",
                    code: "err.compat.search.not_integer",
                    message: "snippet_max_length 必须是整数".to_string(),
                });
            };
            if !f.fract().eq(&0.0) || f < 1.0 {
                return Err(SearchValidationError {
                    field: "snippet_max_length",
                    code: "err.compat.search.bad_snippet",
                    message: "snippet_max_length 必须是 >=1 的整数".to_string(),
                });
            }
            (f as u64).min(10_000)
        }
        Some(_) => {
            return Err(SearchValidationError {
                field: "snippet_max_length",
                code: "err.compat.search.not_integer",
                message: "snippet_max_length 必须是数字".to_string(),
            })
        }
    };

    Ok(SearchQuerySpec {
        query,
        max_results,
        snippet_max_length,
        results_clamped,
    })
}

/// 按字符数截断摘要（不按字节切，避免切开多字节字符）。
pub fn truncate_snippet(text: &str, max_chars: u64) -> String {
    let max = max_chars as usize;
    let mut count = 0usize;
    let mut out = String::new();
    for ch in text.chars() {
        if count >= max {
            break;
        }
        out.push(ch);
        count += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// 后端注入契约 + HTTP 路由
// ---------------------------------------------------------------------------

/// 目录后端：返回要进入目录的模型条目（任意 JSON 对象）。
pub trait CatalogProvider: Send + Sync + 'static {
    fn models(&self) -> Vec<Value>;
}

/// 搜索后端：用校验后的规格执行搜索；未注入时端点 503。
pub trait SearchProvider: Send + Sync + 'static {
    fn search(&self, spec: &SearchQuerySpec, public: bool) -> Result<Value, String>;
}

/// 构造本模块子路由（`Router<()>`，可直接 merge 进主路由）。
pub fn router(state: Arc<FusionCompatState>) -> Router<()> {
    Router::new()
        .route("/v1/codex/models", axum::routing::get(catalog))
        .route("/v1/search", post(search))
        .route("/v1/search/public", post(search_public))
        .layer(axum::Extension(state))
}

fn peer_from(_req: &Request) -> Option<std::net::SocketAddr> {
    crate::socket_stats::current_peer_addr()
}

fn unavailable(message: &str) -> Response {
    let body = serde_json::json!({
        "error": { "message": message, "type": "unavailable", "code": "err.compat.backend_not_injected" }
    });
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
        body.to_string(),
    )
        .into_response()
}

async fn catalog(Extension(state): Extension<Arc<FusionCompatState>>, req: Request) -> Response {
    let headers = req.headers().clone();
    if let Err(rejection) = allow_local_admin(peer_from(&req), &headers) {
        return rejection_response(rejection);
    }
    let Some(provider) = &state.catalog else {
        return unavailable("模型目录后端未注入");
    };
    let models = provider.models();
    let (body, left_out) = build_catalog_envelope(&models);
    let mut response = Response::new(Body::from(body));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if left_out > 0 {
        response.headers_mut().insert(
            HeaderName::from_static("x-magpie-left-out"),
            HeaderValue::from_str(&left_out.to_string())
                .unwrap_or_else(|_| HeaderValue::from_static("0")),
        );
    }
    response
}

async fn search(Extension(state): Extension<Arc<FusionCompatState>>, req: Request) -> Response {
    search_handler(state, req, false).await
}

async fn search_public(Extension(state): Extension<Arc<FusionCompatState>>, req: Request) -> Response {
    search_handler(state, req, true).await
}

async fn search_handler(
    state: Arc<FusionCompatState>,
    req: Request,
    public: bool,
) -> Response {
    let headers = req.headers().clone();
    if let Err(rejection) = allow_local_admin(peer_from(&req), &headers) {
        return rejection_response(rejection);
    }
    let bytes = match axum::body::to_bytes(req.into_body(), 1 << 20).await {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
                serde_json::json!({"error":{"message":e.to_string(),"type":"bad_request","code":"err.compat.bad_body"}}).to_string(),
            )
                .into_response();
        }
    };
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let spec = match validate_search_request(&body) {
        Ok(spec) => spec,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
                serde_json::json!({"error":{"message":e.message,"type":"validation_error","code":e.code,"field":e.field}}).to_string(),
            )
                .into_response();
        }
    };
    let Some(provider) = &state.search else {
        return unavailable("搜索后端未注入");
    };
    match provider.search(&spec, public) {
        Ok(result) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
            result.to_string(),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
            serde_json::json!({"error":{"message":e,"type":"search_failed","code":"err.compat.search_failed"}}).to_string(),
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

    fn model(id: &str, size: usize) -> Value {
        Value::String(format!("{id}{}", "x".repeat(size)))
    }

    #[test]
    fn envelope_fits_within_cap_and_reports_left_out() {
        // 每个条目约 40 字节；构造足量条目使尾部被裁剪。
        let models: Vec<Value> = (0..40_000).map(|i| model(&format!("m{i}"), 30)).collect();
        let (body, left_out) = build_catalog_envelope(&models);
        assert!(body.len() <= MAX_MODEL_CATALOG_BYTES);
        assert!(left_out > 0);
        let parsed: Value = serde_json::from_slice(&body).unwrap();
        let kept = parsed["models"].as_array().unwrap().len();
        assert_eq!(kept + left_out, models.len());
    }

    #[test]
    fn validate_query_required_and_trimmed() {
        let err = validate_search_request(&serde_json::json!({})).unwrap_err();
        assert_eq!(err.field, "query");
        let err = validate_search_request(&serde_json::json!({"query": "   "})).unwrap_err();
        assert_eq!(err.field, "query");
        let ok = validate_search_request(&serde_json::json!({"q": "今天上海天气"})).unwrap();
        assert_eq!(ok.query, "今天上海天气");
        assert_eq!(ok.max_results, SEARCH_DEFAULT_RESULTS);
    }

    #[test]
    fn validate_max_results_boundaries() {
        let ok = validate_search_request(&serde_json::json!({"query": "x", "max_results": 1})).unwrap();
        assert_eq!(ok.max_results, 1);
        let ok = validate_search_request(&serde_json::json!({"query": "x", "max_results": 50})).unwrap();
        assert_eq!(ok.max_results, 50);
        // 越界整数夹紧。
        let ok = validate_search_request(&serde_json::json!({"query": "x", "max_results": 51})).unwrap();
        assert_eq!(ok.max_results, 50);
        assert!(ok.results_clamped);
        let ok = validate_search_request(&serde_json::json!({"query": "x", "max_results": 0})).unwrap();
        assert_eq!(ok.max_results, 1);
        // 负数 / 小数 / 字符串拒绝。
        assert!(validate_search_request(&serde_json::json!({"query": "x", "max_results": -3})).is_err());
        assert!(validate_search_request(&serde_json::json!({"query": "x", "max_results": 1.5})).is_err());
        assert!(validate_search_request(&serde_json::json!({"query": "x", "max_results": "5"})).is_err());
    }

    #[test]
    fn snippet_truncates_by_char() {
        let s = "你好世界hello";
        assert_eq!(truncate_snippet(s, 2), "你好");
        assert_eq!(truncate_snippet(s, 100), s);
    }

    #[tokio::test]
    async fn search_fails_closed_without_provider() {
        let state = Arc::new(FusionCompatState::default());
        let app = router(state);
        let res = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/search")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"query":"x"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn search_rejects_bad_query_before_backend() {
        let state = Arc::new(FusionCompatState::default());
        let app = router(state);
        let res = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/search/public")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"max_results":5}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let body = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["error"]["field"], "query");
    }

    #[tokio::test]
    async fn catalog_fails_closed_without_provider() {
        let state = Arc::new(FusionCompatState::default());
        let app = router(state);
        let res = app
            .oneshot(
                Request::builder()
                    .uri("/v1/codex/models")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
}
