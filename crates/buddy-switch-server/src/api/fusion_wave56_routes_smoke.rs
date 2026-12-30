//! Wave 7 P5：验证 15 个只读预览命令确实挂进真实 `api_routes()`（不碰 home/env 的纯内存路由）。
use super::api_routes;
use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn wave56_routes_registered_on_api_routes_and_not_404() {
    let cases: &[(&str, &str)] = &[
        ("/api/fusion-wave56/wire-decode-preview", "fusion_wire_decode_preview"),
        ("/api/fusion-wave56/outbound-compression-preview", "fusion_outbound_compression_preview"),
        ("/api/fusion-wave56/aggregate-catalog-preview", "fusion_aggregate_catalog_preview"),
        ("/api/fusion-wave56/codex-catalog-preview", "fusion_codex_catalog_preview"),
        ("/api/fusion-wave56/skills-archive-preview", "fusion_skills_archive_preview"),
        ("/api/fusion-wave56/pull-sync-plan-preview", "fusion_pull_sync_plan_preview"),
        ("/api/fusion-wave56/restore-args-preview", "fusion_restore_args_preview"),
        ("/api/fusion-wave56/restore-plan-preview", "fusion_restore_plan_preview"),
        ("/api/fusion-wave56/route-activity-preview", "fusion_route_activity_preview"),
        ("/api/fusion-wave56/route-access-preview", "fusion_route_access_preview"),
        ("/api/fusion-wave56/route-replay-preview", "fusion_route_replay_preview"),
        ("/api/fusion-wave56/txn-journal-selftest", "fusion_txn_journal_selftest"),
        ("/api/fusion-wave56/data-move-precheck-preview", "fusion_data_move_precheck_preview"),
        ("/api/fusion-wave56/migration-stats-preview", "fusion_migration_stats_preview"),
        ("/api/fusion-wave56/session-rescan-selftest", "fusion_session_rescan_selftest"),
    ];
    for (path, cmd) in cases {
        let req = Request::builder()
            .method("POST")
            .uri(*path)
            .header("content-type", "application/json")
            .body(Body::from(json!({}).to_string()))
            .unwrap();
        let resp = api_routes().oneshot(req).await.expect("api_routes oneshot failed");
        let status = resp.status();
        assert_ne!(status, StatusCode::NOT_FOUND, "{cmd} route {path} is not mounted (404)");
        assert_ne!(status, StatusCode::METHOD_NOT_ALLOWED, "{cmd} route {path} wrong method (405)");
        assert!(status.as_u16() < 500, "{cmd} route {path} returned server error {status}");
        let bytes = to_bytes(resp.into_body(), 2 * 1024 * 1024).await.expect("read body");
        assert!(!bytes.is_empty() || status != StatusCode::OK, "{cmd} returned 200 with empty body");
    }
}
