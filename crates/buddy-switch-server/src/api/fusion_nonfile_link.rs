//! COMP-04 导入链接通道 Added 三态只读预览 HTTP handler（调 `super::fusion_nonfile_link_logic`）。
//! 参数 camelCase 优先、snake_case 兜底；纯只读零落盘、零外部进程唤起、apiKey 不回显明文。

use axum::extract::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};

fn opt_str(body: &Value, camel: &str, snake: &str) -> Option<String> {
    body.get(camel)
        .and_then(Value::as_str)
        .map(|s| s.to_string())
        .or_else(|| body.get(snake).and_then(Value::as_str).map(|s| s.to_string()))
}

pub async fn api_fusion_nonfile_link_verify_preview(Json(body): Json<Value>) -> Response {
    match super::fusion_nonfile_link_logic::run_fusion_nonfile_link_verify_preview(
        opt_str(&body, "probeMode", "probe_mode"),
        opt_str(&body, "gatewayBaseUrl", "gateway_base_url"),
        opt_str(&body, "apiKey", "api_key"),
        opt_str(&body, "probeDbPath", "probe_db_path"),
    ) {
        Ok(v) => Json(v).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e, "code": "fusion-nonfile.bad_request" })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use axum::body::{to_bytes, Body};
    use axum::http::{Request, StatusCode};
    use serde_json::{json, Value};
    use tower::ServiceExt;

    async fn post_json(body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method("POST")
            .uri("/api/fusion-nonfile/link-verify-preview")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = super::super::api_routes().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 4 * 1024 * 1024).await.unwrap();
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(json!({"raw": String::from_utf8_lossy(&bytes)}));
        (status, v)
    }

    #[tokio::test]
    async fn default_http_returns_confirm_prompt_never_added() {
        let (status, v) = post_json(json!({})).await;
        assert_eq!(status, StatusCode::OK, "body={v}");
        assert_eq!(v["userFacingLabel"], json!("请在目标应用确认"));
        assert_eq!(v["isConfirmedAdded"], json!(false));

        let (status2, v2) = post_json(json!({ "probeMode": "read_failed" })).await;
        assert_eq!(status2, StatusCode::OK);
        assert_eq!(v2["userFacingLabel"], json!("请在目标应用确认"));
        assert_ne!(v2["userFacingLabel"], json!("未接入"));
    }

    #[tokio::test]
    async fn http_added_and_secret_masking_and_bad_mode() {
        let secret = "sk-http-secret-ABCDEFG123456789";
        let (status, v) = post_json(json!({ "probeMode": "added", "apiKey": secret })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(v["userFacingLabel"], json!("已接入"));
        assert!(!v.to_string().contains(secret));

        let (bad_status, bad_body) = post_json(json!({ "probeMode": "not-a-mode" })).await;
        assert_eq!(bad_status, StatusCode::BAD_REQUEST);
        assert_eq!(bad_body["ok"], json!(false));
    }
}
