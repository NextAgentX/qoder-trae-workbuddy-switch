//! 双上游融合 Wave 5/6 跨层闭环 HTTP handler（P5 轨道，15 个纯只读预览/自检）。
//!
//! 与 Tauri `src-tauri/src/commands/fusion_wave56.rs` 同契约：参数键统一 camelCase
//! （前端 `call()` 原样发送 camelCase），多词 snake 键同时兼容 snake_case 兜底读取。
//! 本文件**自包含**：不 `use super::*`，仅依赖 axum / serde_json / tokio / core 预览内核。
//! 全部端点只读；迁移预览强制 `dry_run=true`，传入 `false` 返回 400。

use axum::extract::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use serde_json::{json, Value};

use buddy_switch_core::modules::{
    fusion_aggregate_catalog, fusion_backup_restore, fusion_mig_undo, fusion_route_events,
    fusion_skills_pull, fusion_txn_recovery, fusion_wire_compression,
};

// ---------------------------------------------------------------------------
// 参数提取与错误出口
// ---------------------------------------------------------------------------

/// 字符串参数：先读 camelCase 键，再兜底 snake_case 键。
fn opt_str(body: &Value, camel: &str, snake: &str) -> Option<String> {
    body.get(camel)
        .and_then(Value::as_str)
        .map(|s| s.to_string())
        .or_else(|| body.get(snake).and_then(Value::as_str).map(|s| s.to_string()))
}

/// 整数参数（camelCase 优先，snake_case 兜底）。
fn opt_i64(body: &Value, camel: &str, snake: &str) -> Option<i64> {
    body.get(camel)
        .and_then(Value::as_i64)
        .or_else(|| body.get(snake).and_then(Value::as_i64))
}

/// 布尔参数（camelCase 优先，snake_case 兜底）。
fn opt_bool(body: &Value, camel: &str, snake: &str) -> Option<bool> {
    body.get(camel)
        .and_then(Value::as_bool)
        .or_else(|| body.get(snake).and_then(Value::as_bool))
}

fn json_ok(v: Value) -> Response {
    Json(v).into_response()
}

fn json_err(e: String, code: StatusCode) -> Response {
    let suffix = match code {
        StatusCode::BAD_REQUEST => "bad_request",
        StatusCode::NOT_FOUND => "not_found",
        StatusCode::INTERNAL_SERVER_ERROR => "internal_error",
        _ => "request_failed",
    };
    (
        code,
        Json(json!({
            "ok": false,
            "error": e,
            "code": format!("fusion-wave56.{suffix}"),
        })),
    )
        .into_response()
}

fn respond(r: Result<Value, String>) -> Response {
    match r {
        Ok(v) => json_ok(v),
        Err(e) => json_err(e, StatusCode::BAD_REQUEST),
    }
}

/// i64 → u64，负数拒绝。
fn nonneg_u64(v: Option<i64>, field: &str) -> Result<Option<u64>, Response> {
    match v {
        None => Ok(None),
        Some(n) if n < 0 => Err(json_err(format!("{field} must be >= 0, got {n}"), StatusCode::BAD_REQUEST)),
        Some(n) => Ok(Some(n as u64)),
    }
}

/// i64 → u16（HTTP 状态码范围），越界拒绝。
fn status_u16(v: Option<i64>) -> Result<Option<u16>, Response> {
    match v {
        None => Ok(None),
        Some(n) if n < 0 || n > 65535 => Err(json_err(
            format!("simulate_status out of u16 range: {n}"),
            StatusCode::BAD_REQUEST,
        )),
        Some(n) => Ok(Some(n as u16)),
    }
}

// ---------------------------------------------------------------------------
// 1. wire-decode-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_wire_decode_preview(Json(body): Json<Value>) -> Response {
    let content_encoding = opt_str(&body, "contentEncoding", "content_encoding");
    let body_b64 = opt_str(&body, "bodyB64", "body_b64").unwrap_or_default();
    json_ok(fusion_wire_compression::decode_body_preview(content_encoding, body_b64))
}

// ---------------------------------------------------------------------------
// 2. outbound-compression-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_outbound_compression_preview(Json(body): Json<Value>) -> Response {
    let url = opt_str(&body, "url", "url").unwrap_or_else(|| "https://api.openai.com/v1/responses".to_string());
    let method = opt_str(&body, "method", "method").unwrap_or_else(|| "POST".to_string());
    let body_len = match nonneg_u64(opt_i64(&body, "bodyLen", "body_len"), "body_len") {
        Ok(v) => v.unwrap_or(0),
        Err(r) => return r,
    };
    let has_content_encoding = opt_bool(&body, "hasContentEncoding", "has_content_encoding").unwrap_or(false);
    let session_client_provided = opt_bool(&body, "sessionClientProvided", "session_client_provided").unwrap_or(false);
    let remembered_sessions_json = opt_str(&body, "rememberedSessionsJson", "remembered_sessions_json");
    let simulate_status = match status_u16(opt_i64(&body, "simulateStatus", "simulate_status")) {
        Ok(v) => v,
        Err(r) => return r,
    };
    json_ok(fusion_wire_compression::outbound_compression_decision_preview(
        url,
        method,
        body_len,
        has_content_encoding,
        session_client_provided,
        remembered_sessions_json,
        simulate_status,
    ))
}

// ---------------------------------------------------------------------------
// 3. aggregate-catalog-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_aggregate_catalog_preview(Json(body): Json<Value>) -> Response {
    let members_json = opt_str(&body, "membersJson", "members_json").unwrap_or_else(|| "[]".to_string());
    let opts_json = opt_str(&body, "optsJson", "opts_json");
    respond(fusion_aggregate_catalog::aggregate_catalog_preview(members_json, opts_json))
}

// ---------------------------------------------------------------------------
// 4. codex-catalog-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_codex_catalog_preview(Json(body): Json<Value>) -> Response {
    let input_json = opt_str(&body, "inputJson", "input_json").unwrap_or_else(|| "{}".to_string());
    respond(fusion_aggregate_catalog::codex_catalog_preview(input_json))
}

// ---------------------------------------------------------------------------
// 5. skills-archive-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_skills_archive_preview(Json(body): Json<Value>) -> Response {
    let skills_json = opt_str(&body, "skillsJson", "skills_json").unwrap_or_else(|| "[]".to_string());
    let max_total_bytes = match nonneg_u64(opt_i64(&body, "maxTotalBytes", "max_total_bytes"), "max_total_bytes") {
        Ok(v) => v,
        Err(r) => return r,
    };
    json_ok(fusion_skills_pull::skills_archive_preview(skills_json, max_total_bytes))
}

// ---------------------------------------------------------------------------
// 6. pull-sync-plan-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_pull_sync_plan_preview(Json(body): Json<Value>) -> Response {
    let before_tree_json = opt_str(&body, "beforeTreeJson", "before_tree_json").unwrap_or_else(|| "{}".to_string());
    let incoming_archive_b64 = opt_str(&body, "incomingArchiveB64", "incoming_archive_b64").unwrap_or_default();
    let base = opt_str(&body, "base", "base").unwrap_or_else(|| "https://magpie.local".to_string());
    let dir = opt_str(&body, "dir", "dir").unwrap_or_default();
    json_ok(fusion_skills_pull::pull_sync_plan_preview(
        before_tree_json,
        incoming_archive_b64,
        base,
        dir,
    ))
}

// ---------------------------------------------------------------------------
// 7. restore-args-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_restore_args_preview(Json(body): Json<Value>) -> Response {
    let args_json = opt_str(&body, "argsJson", "args_json").unwrap_or_else(|| "[]".to_string());
    let interactive = opt_bool(&body, "interactive", "interactive").unwrap_or(false);
    let args: Vec<String> = match serde_json::from_str(&args_json) {
        Ok(a) => a,
        Err(e) => return json_err(format!("args_json must be a JSON array of strings: {e}"), StatusCode::BAD_REQUEST),
    };
    json_ok(fusion_backup_restore::parse_restore_args_preview(&args, interactive))
}

// ---------------------------------------------------------------------------
// 8. restore-plan-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_restore_plan_preview(Json(body): Json<Value>) -> Response {
    let bundle_json = opt_str(&body, "bundleJson", "bundle_json").unwrap_or_else(|| "{}".to_string());
    let local_json = opt_str(&body, "localJson", "local_json").unwrap_or_else(|| r#"{"providers":[]}"#.to_string());
    let parts_json = opt_str(&body, "partsJson", "parts_json").unwrap_or_else(|| "{}".to_string());
    respond(fusion_backup_restore::restore_plan_preview(&bundle_json, &local_json, &parts_json))
}

// ---------------------------------------------------------------------------
// 9. route-activity-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_route_activity_preview(Json(body): Json<Value>) -> Response {
    let route_json = opt_str(&body, "routeJson", "route_json")
        .unwrap_or_else(|| r#"{"id":0,"time":"","agent":""}"#.to_string());
    respond(fusion_route_events::route_activity_preview(route_json))
}

// ---------------------------------------------------------------------------
// 10. route-access-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_route_access_preview(Json(body): Json<Value>) -> Response {
    let params_json = opt_str(&body, "paramsJson", "params_json").unwrap_or_else(|| "{}".to_string());
    json_ok(fusion_route_events::route_events_access_preview(params_json))
}

// ---------------------------------------------------------------------------
// 11. route-replay-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_route_replay_preview(Json(body): Json<Value>) -> Response {
    let history_json = opt_str(&body, "historyJson", "history_json").unwrap_or_else(|| "[]".to_string());
    let after_cursor = opt_str(&body, "afterCursor", "after_cursor").unwrap_or_default();
    let append_json = opt_str(&body, "appendJson", "append_json").unwrap_or_else(|| "[]".to_string());
    json_ok(fusion_route_events::route_replay_preview(
        history_json,
        after_cursor,
        append_json,
    ))
}

// ---------------------------------------------------------------------------
// 12. txn-journal-selftest
// ---------------------------------------------------------------------------

pub async fn api_fusion_txn_journal_selftest(Json(body): Json<Value>) -> Response {
    // `note` 仅作通道占位参数，自检内核不使用。
    let _ = opt_str(&body, "note", "note");
    json_ok(fusion_txn_recovery::txn_journal_selftest_report())
}

// ---------------------------------------------------------------------------
// 13. data-move-precheck-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_data_move_precheck_preview(Json(body): Json<Value>) -> Response {
    let source = opt_str(&body, "source", "source").unwrap_or_else(|| "/nonexistent/source".to_string());
    let dest = opt_str(&body, "dest", "dest").unwrap_or_else(|| "/nonexistent/dest".to_string());
    json_ok(fusion_txn_recovery::data_move_precheck_preview(source, dest))
}

// ---------------------------------------------------------------------------
// 14. migration-stats-preview
// ---------------------------------------------------------------------------

pub async fn api_fusion_migration_stats_preview(Json(body): Json<Value>) -> Response {
    if opt_bool(&body, "dryRun", "dry_run") == Some(false) {
        return json_err(
            "read-only endpoint requires dry_run=true".to_string(),
            StatusCode::BAD_REQUEST,
        );
    }
    let source_tables_json = opt_str(&body, "sourceTablesJson", "source_tables_json")
        .unwrap_or_else(|| r#"{"tables":{}}"#.to_string());
    let target_tables_json = opt_str(&body, "targetTablesJson", "target_tables_json")
        .unwrap_or_else(|| r#"{"tables":{}}"#.to_string());
    respond(fusion_mig_undo::migration_preview_with_stats(
        source_tables_json,
        target_tables_json,
        true,
    ))
}

// ---------------------------------------------------------------------------
// 15. session-rescan-selftest
// ---------------------------------------------------------------------------

pub async fn api_fusion_session_rescan_selftest(Json(body): Json<Value>) -> Response {
    let seed = match opt_i64(&body, "seed", "seed") {
        None => 42u64,
        Some(n) if n < 0 => {
            return json_err(format!("seed must be >= 0, got {n}"), StatusCode::BAD_REQUEST);
        }
        Some(n) => n as u64,
    };
    json_ok(fusion_mig_undo::session_rescan_zero_drift_selftest(seed))
}

// ---------------------------------------------------------------------------
// 路由装配（供本地 oneshot 测试；主 Agent 在 `api/mod.rs::api_routes()` 显式挂载）
// ---------------------------------------------------------------------------

/// P5 Wave 5/6 只读预览路由树。
pub fn fusion_wave56_routes() -> Router {
    Router::new()
        .route("/api/fusion-wave56/wire-decode-preview", post(api_fusion_wire_decode_preview))
        .route("/api/fusion-wave56/outbound-compression-preview", post(api_fusion_outbound_compression_preview))
        .route("/api/fusion-wave56/aggregate-catalog-preview", post(api_fusion_aggregate_catalog_preview))
        .route("/api/fusion-wave56/codex-catalog-preview", post(api_fusion_codex_catalog_preview))
        .route("/api/fusion-wave56/skills-archive-preview", post(api_fusion_skills_archive_preview))
        .route("/api/fusion-wave56/pull-sync-plan-preview", post(api_fusion_pull_sync_plan_preview))
        .route("/api/fusion-wave56/restore-args-preview", post(api_fusion_restore_args_preview))
        .route("/api/fusion-wave56/restore-plan-preview", post(api_fusion_restore_plan_preview))
        .route("/api/fusion-wave56/route-activity-preview", post(api_fusion_route_activity_preview))
        .route("/api/fusion-wave56/route-access-preview", post(api_fusion_route_access_preview))
        .route("/api/fusion-wave56/route-replay-preview", post(api_fusion_route_replay_preview))
        .route("/api/fusion-wave56/txn-journal-selftest", post(api_fusion_txn_journal_selftest))
        .route("/api/fusion-wave56/data-move-precheck-preview", post(api_fusion_data_move_precheck_preview))
        .route("/api/fusion-wave56/migration-stats-preview", post(api_fusion_migration_stats_preview))
        .route("/api/fusion-wave56/session-rescan-selftest", post(api_fusion_session_rescan_selftest))
}

// ---------------------------------------------------------------------------
// oneshot 自测
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body};
    use axum::http::{Method, Request};
    use tower::ServiceExt;

    /// `{"hello":"wave56"}` 的标准 base64（预计算，避免测试依赖 base64 crate）。
    const WAVE56_B64: &str = "eyJoZWxsbyI6IndhdmU1NiJ9";

    async fn post(path: &str, body: Value) -> (StatusCode, Value, String) {
        let req = Request::builder()
            .method(Method::POST)
            .uri(path)
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap()))
            .unwrap();
        let resp = fusion_wave56_routes().oneshot(req).await.expect("router oneshot");
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 8 * 1024 * 1024).await.unwrap();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, v, text)
    }

    #[tokio::test]
    async fn all_fifteen_endpoints_mounted_and_execute_core_logic() {
        // 1. 解码预览：纯 JSON body 往返。
        let (st, v, _) = post(
            "/api/fusion-wave56/wire-decode-preview",
            json!({"bodyB64": WAVE56_B64}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["jsonEquivalent"]["hello"], json!("wave56"));

        // 2. 出站压缩决策：白名单 URL + POST + 大 body → compress-zstd。
        let (st, v, _) = post(
            "/api/fusion-wave56/outbound-compression-preview",
            json!({
                "url": "https://chatgpt.com/backend-api/codex/responses",
                "method": "POST",
                "bodyLen": 131072,
                "hasContentEncoding": false,
                "sessionClientProvided": true
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["plan"], json!("compress-zstd"));

        // 3. 聚合目录：空成员 → 空条目。
        let (st, v, _) = post(
            "/api/fusion-wave56/aggregate-catalog-preview",
            json!({"membersJson": "[]"}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(v["entries"].as_array().unwrap().is_empty());

        // 4. Codex 目录：空输入 → 空 models。
        let (st, v, _) = post(
            "/api/fusion-wave56/codex-catalog-preview",
            json!({"inputJson": "{}"}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(v["models"].as_array().unwrap().is_empty());

        // 5. 技能归档：空列表 → 空归档。
        let (st, v, _) = post(
            "/api/fusion-wave56/skills-archive-preview",
            json!({"skillsJson": "[]"}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(v.get("error").is_none(), "{v}");

        // 6. 同步计划预览：空归档 → 错误字段（不 panic）。
        let (st, v, _) = post(
            "/api/fusion-wave56/pull-sync-plan-preview",
            json!({"beforeTreeJson": "{}", "incomingArchiveB64": "", "base": "https://magpie.local", "dir": "d"}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(v.get("error").is_some());

        // 7. 恢复参数预览：空数组。
        let (st, v, _) = post(
            "/api/fusion-wave56/restore-args-preview",
            json!({"argsJson": "[]", "interactive": false}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["wantPlugins"], json!(false));

        // 8. 恢复规划预览：空 bundle / 空本地。
        let (st, v, _) = post(
            "/api/fusion-wave56/restore-plan-preview",
            json!({"bundleJson": "{}", "localJson": r#"{"providers":[]}"#, "partsJson": "{}"}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(v.is_object());

        // 9. 路由活动预览：最小合法路由。
        let (st, v, _) = post(
            "/api/fusion-wave56/route-activity-preview",
            json!({"routeJson": r#"{"id":1,"time":"2026-12-30T00:00:00Z","agent":"codex"}"#}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["id"], json!("1"));

        // 10. 路由访问门闸：loopback → allowed。
        let (st, v, _) = post(
            "/api/fusion-wave56/route-access-preview",
            json!({"paramsJson": r#"{"peer_is_loopback":true,"shared_on_lan":false,"key_present":false,"key_enabled":false}"#}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["allowed"], json!(true));

        // 11. 路由重放：陈旧游标 → needsSnapshot。
        let (st, v, _) = post(
            "/api/fusion-wave56/route-replay-preview",
            json!({"historyJson": "[]", "afterCursor": "other:5", "appendJson": "[]"}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["ok"], json!(false));
        assert_eq!(v["needsSnapshot"], json!(true));

        // 12. 事务日志自检。
        let (st, v, _) = post(
            "/api/fusion-wave56/txn-journal-selftest",
            json!({"note": "selftest"}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["leftoverTempFiles"], json!(0));

        // 13. 搬迁预检：不存在路径 → ok=false。
        let (st, v, _) = post(
            "/api/fusion-wave56/data-move-precheck-preview",
            json!({"source": "/nonexistent/src", "dest": "/nonexistent/dest"}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["ok"], json!(false));

        // 14. 迁移统计预览：强制 dryRun=true。
        let (st, v, _) = post(
            "/api/fusion-wave56/migration-stats-preview",
            json!({"sourceTablesJson": r#"{"tables":{}}"#, "targetTablesJson": r#"{"tables":{}}"#}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["dryRun"], json!(true));

        // 15. 会话零漂移自检。
        let (st, v, _) = post(
            "/api/fusion-wave56/session-rescan-selftest",
            json!({"seed": 42}),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["drift"], json!(0));
    }

    #[tokio::test]
    async fn migration_stats_rejects_dry_run_false_with_400() {
        let (st, _, text) = post(
            "/api/fusion-wave56/migration-stats-preview",
            json!({"sourceTablesJson": r#"{"tables":{}}"#, "dryRun": false}),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(text.contains("dry_run"));
    }

    #[tokio::test]
    async fn restore_args_rejects_non_array_json_with_400() {
        let (st, _, _) = post(
            "/api/fusion-wave56/restore-args-preview",
            json!({"argsJson": r#"{"file":"b.json"}"#}),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn route_activity_rejects_bad_json_with_400() {
        let (st, _, _) = post(
            "/api/fusion-wave56/route-activity-preview",
            json!({"routeJson": r#"{not json}"#}),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn non_object_body_does_not_panic_and_falls_back_to_defaults() {
        // 顶层数组：所有可选字段提取为 None，走默认值。
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/fusion-wave56/route-access-preview")
            .header("content-type", "application/json")
            .body(Body::from(json!([1, 2, 3]).to_string()))
            .unwrap();
        let resp = fusion_wave56_routes().oneshot(req).await.expect("router oneshot");
        assert!(resp.status().is_success());
    }
}
