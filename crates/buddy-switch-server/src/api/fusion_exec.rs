//! 双上游融合 Wave 8 · B4 执行型五层命令 HTTP handler（10 个写/状态/执行命令）。
//!
//! 与 Tauri `src-tauri/src/commands/fusion_exec.rs`、前端 `src/lib/api/fusion-exec.ts`
//! 三方同契约：参数 camelCase 优先，snake_case 兜底读取。真实编排统一在
//! `fusion_exec_logic`（harness 经 `#[path]` 挂载；正式 server crate 由 `api/mod.rs`
//! 以同一路径挂载）。写/状态命令强制 `confirm=true` 门，路径落在 store 目录内，
//! secret 不回显。

use axum::extract::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// 参数提取与错误出口
// ---------------------------------------------------------------------------

fn opt_str(body: &Value, camel: &str, snake: &str) -> Option<String> {
    body.get(camel)
        .and_then(Value::as_str)
        .map(|s| s.to_string())
        .or_else(|| body.get(snake).and_then(Value::as_str).map(|s| s.to_string()))
}

fn opt_bool(body: &Value, camel: &str, snake: &str) -> Option<bool> {
    body.get(camel)
        .and_then(Value::as_bool)
        .or_else(|| body.get(snake).and_then(Value::as_bool))
}

fn opt_u32(body: &Value, camel: &str, snake: &str) -> Option<u32> {
    body.get(camel)
        .and_then(Value::as_i64)
        .and_then(|n| u32::try_from(n).ok())
        .or_else(|| body.get(snake).and_then(Value::as_i64).and_then(|n| u32::try_from(n).ok()))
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
            "code": format!("fusion-exec.{suffix}"),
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

// ---------------------------------------------------------------------------
// 1. config-apply —— 配置事务写入
// ---------------------------------------------------------------------------

pub async fn api_fusion_exec_config_apply(Json(body): Json<Value>) -> Response {
    let files_json = opt_str(&body, "filesJson", "files_json");
    let target_root = opt_str(&body, "targetRoot", "target_root");
    let plan_id = opt_str(&body, "planId", "plan_id");
    let confirm = opt_bool(&body, "confirm", "confirm");
    respond(
        super::fusion_exec_logic::run_fusion_exec_config_apply(files_json, target_root, confirm, plan_id)
            .await,
    )
}

// ---------------------------------------------------------------------------
// 2. mode-switch —— 直连 / 代理模式切换
// ---------------------------------------------------------------------------

pub async fn api_fusion_exec_mode_switch(Json(body): Json<Value>) -> Response {
    let app = opt_str(&body, "app", "app");
    let mode = opt_str(&body, "mode", "mode");
    let proxy_route = opt_str(&body, "proxyRoute", "proxy_route");
    let confirm = opt_bool(&body, "confirm", "confirm");
    respond(
        super::fusion_exec_logic::run_fusion_exec_mode_switch(app, mode, proxy_route, confirm)
            .await,
    )
}

// ---------------------------------------------------------------------------
// 3. migration-apply —— SQLite 迁移落盘 + 台账
// ---------------------------------------------------------------------------

pub async fn api_fusion_exec_migration_apply(Json(body): Json<Value>) -> Response {
    let db_path = opt_str(&body, "dbPath", "db_path");
    let source_tables_json = opt_str(&body, "sourceTablesJson", "source_tables_json");
    let target_tables_json = opt_str(&body, "targetTablesJson", "target_tables_json");
    let confirm = opt_bool(&body, "confirm", "confirm");
    respond(
        super::fusion_exec_logic::run_fusion_exec_migration_apply(
            db_path,
            source_tables_json,
            target_tables_json,
            confirm,
        )
        .await,
    )
}

// ---------------------------------------------------------------------------
// 4. migration-undo —— 台账逆向 Undo
// ---------------------------------------------------------------------------

pub async fn api_fusion_exec_migration_undo(Json(body): Json<Value>) -> Response {
    let db_path = opt_str(&body, "dbPath", "db_path");
    let journal_path = opt_str(&body, "journalPath", "journal_path");
    let confirm = opt_bool(&body, "confirm", "confirm");
    respond(
        super::fusion_exec_logic::run_fusion_exec_migration_undo(db_path, journal_path, confirm)
            .await,
    )
}

// ---------------------------------------------------------------------------
// 5. delta-tree-apply —— Tree 差分沙箱应用
// ---------------------------------------------------------------------------

pub async fn api_fusion_exec_delta_tree_apply(Json(body): Json<Value>) -> Response {
    let base_dir = opt_str(&body, "baseDir", "base_dir");
    let patch_b64 = opt_str(&body, "patchB64", "patch_b64");
    let expected = opt_str(&body, "expectedTreeSha256", "expected_tree_sha256");
    let out_dir = opt_str(&body, "outDir", "out_dir");
    let confirm = opt_bool(&body, "confirm", "confirm");
    respond(
        super::fusion_exec_logic::run_fusion_exec_delta_tree_apply(
            base_dir,
            patch_b64,
            expected,
            out_dir,
            confirm,
        )
        .await,
    )
}

// ---------------------------------------------------------------------------
// 6. backup-seal —— 加密备份落盘
// ---------------------------------------------------------------------------

pub async fn api_fusion_exec_backup_seal(Json(body): Json<Value>) -> Response {
    let source_dir = opt_str(&body, "sourceDir", "source_dir");
    let password = opt_str(&body, "password", "password");
    let out_file = opt_str(&body, "outFile", "out_file");
    let confirm = opt_bool(&body, "confirm", "confirm");
    respond(
        super::fusion_exec_logic::run_fusion_exec_backup_seal(source_dir, password, out_file, confirm)
            .await,
    )
}

// ---------------------------------------------------------------------------
// 7. backup-open —— 解密备份恢复
// ---------------------------------------------------------------------------

pub async fn api_fusion_exec_backup_open(Json(body): Json<Value>) -> Response {
    let envelope_file = opt_str(&body, "envelopeFile", "envelope_file");
    let password = opt_str(&body, "password", "password");
    let out_dir = opt_str(&body, "outDir", "out_dir");
    let confirm = opt_bool(&body, "confirm", "confirm");
    respond(
        super::fusion_exec_logic::run_fusion_exec_backup_open(envelope_file, password, out_dir, confirm)
            .await,
    )
}

// ---------------------------------------------------------------------------
// 8. library-skill-approve —— 一次性审批状态机
// ---------------------------------------------------------------------------

pub async fn api_fusion_exec_library_skill_approve(Json(body): Json<Value>) -> Response {
    let request_id = opt_str(&body, "requestId", "request_id");
    let source = opt_str(&body, "source", "source");
    let target = opt_str(&body, "target", "target");
    let action = opt_str(&body, "action", "action");
    let confirm = opt_bool(&body, "confirm", "confirm");
    respond(
        super::fusion_exec_logic::run_fusion_exec_library_skill_approve(
            request_id,
            source,
            target,
            action,
            confirm,
        )
        .await,
    )
}

// ---------------------------------------------------------------------------
// 9. models-fetch —— 分页拉取模型目录
// ---------------------------------------------------------------------------

pub async fn api_fusion_exec_models_fetch(Json(body): Json<Value>) -> Response {
    let base_url = opt_str(&body, "baseUrl", "base_url");
    let api_key = opt_str(&body, "apiKey", "api_key");
    let max_pages = opt_u32(&body, "maxPages", "max_pages");
    respond(
        super::fusion_exec_logic::run_fusion_exec_models_fetch(base_url, api_key, max_pages)
            .await,
    )
}

// ---------------------------------------------------------------------------
// 10. provider-import —— 深链确认导入
// ---------------------------------------------------------------------------

pub async fn api_fusion_exec_provider_import(Json(body): Json<Value>) -> Response {
    let deeplink = opt_str(&body, "deeplink", "deeplink");
    let overwrite = opt_bool(&body, "overwrite", "overwrite");
    let confirm = opt_bool(&body, "confirm", "confirm");
    respond(
        super::fusion_exec_logic::run_fusion_exec_provider_import(deeplink, overwrite, confirm)
            .await,
    )
}

/// Wave 8 B4 路由表（10 条显式 `.route`，不使用 `.merge`）。
pub fn fusion_exec_routes() -> Router {
    Router::new()
        .route("/api/fusion-exec/config-apply", post(api_fusion_exec_config_apply))
        .route("/api/fusion-exec/mode-switch", post(api_fusion_exec_mode_switch))
        .route("/api/fusion-exec/migration-apply", post(api_fusion_exec_migration_apply))
        .route("/api/fusion-exec/migration-undo", post(api_fusion_exec_migration_undo))
        .route("/api/fusion-exec/delta-tree-apply", post(api_fusion_exec_delta_tree_apply))
        .route("/api/fusion-exec/backup-seal", post(api_fusion_exec_backup_seal))
        .route("/api/fusion-exec/backup-open", post(api_fusion_exec_backup_open))
        .route("/api/fusion-exec/library-skill-approve", post(api_fusion_exec_library_skill_approve))
        .route("/api/fusion-exec/models-fetch", post(api_fusion_exec_models_fetch))
        .route("/api/fusion-exec/provider-import", post(api_fusion_exec_provider_import))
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

    fn store_root() -> std::path::PathBuf {
        buddy_switch_core::modules::config::store_dir()
    }

    /// `BUDDY_SWITCH_HOME` 是进程级全局变量，测试间用互斥锁串行，避免互相串 home。
    static TEST_HOME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct HomeGuard {
        _lock: std::sync::MutexGuard<'static, ()>,
        previous: Option<std::ffi::OsString>,
    }

    impl HomeGuard {
        fn new(dir: &std::path::Path) -> Self {
            let lock = TEST_HOME_LOCK.lock().unwrap_or_else(|p| p.into_inner());
            let previous = std::env::var_os("BUDDY_SWITCH_HOME");
            std::env::set_var("BUDDY_SWITCH_HOME", dir);
            Self { _lock: lock, previous }
        }
    }

    impl Drop for HomeGuard {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(v) => std::env::set_var("BUDDY_SWITCH_HOME", v),
                None => std::env::remove_var("BUDDY_SWITCH_HOME"),
            }
        }
    }

    async fn post_json(router: &Router, uri: &str, body: Value) -> Response {
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap()))
            .unwrap();
        router.clone().oneshot(req).await.unwrap()
    }

    async fn body_value(resp: Response) -> Value {
        let bytes = to_bytes(resp.into_body(), 8 * 1024 * 1024).await.unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn config_apply_preview_returns_unconfirmed() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();
        let resp = post_json(
            &router,
            "/api/fusion-exec/config-apply",
            json!({
                "targetRoot": "fusion-sandbox/configs",
                "filesJson": "[{\"path\":\"a.json\",\"content\":\"{\\\"k\\\":1}\"}]",
                "confirm": false
            }),
        )
        .await;
        assert!(resp.status().is_success());
        let v = body_value(resp).await;
        assert_eq!(v["confirmed"], json!(false));
        assert!(!store_root().exists());
    }

    #[tokio::test]
    async fn config_apply_confirmed_writes() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();
        let route = "/api/fusion-exec/config-apply";
        let mut body = json!({"targetRoot":"fusion-sandbox/configs",
            "filesJson":r#"[{"path":"a.json","content":"{}"}]"#,"confirm":true});
        assert_eq!(post_json(&router, route, body.clone()).await.status(), StatusCode::BAD_REQUEST);
        body["confirm"] = json!(false);
        let preview = body_value(post_json(&router, route, body.clone()).await).await;
        body["planId"] = preview["preview"]["planId"].clone();
        body["confirm"] = json!(true);
        let resp = post_json(&router, route, body).await;
        assert!(resp.status().is_success(), "{:?}", resp.status());
        let v = body_value(resp).await;
        assert_eq!(v["writtenCount"], json!(1));
        assert_eq!(v["files"][0]["readbackSha256"], preview["preview"]["files"][0]["afterSha256"]);
        assert_eq!(std::fs::read(store_root().join("fusion-sandbox/configs/a.json")).unwrap(), b"{}");
    }

    #[tokio::test]
    async fn mode_switch_confirmed_writes_live_state() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();
        let resp = post_json(
            &router,
            "/api/fusion-exec/mode-switch",
            json!({"app": "claude", "mode": "proxy", "proxyRoute": "http://127.0.0.1:9000", "confirm": true}),
        )
        .await;
        assert!(resp.status().is_success());
        let v = body_value(resp).await;
        assert_eq!(v["mode"], json!("proxy"));
    }

    #[tokio::test]
    async fn migration_apply_and_undo_are_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();
        let source = json!({"tables": {"providers": [
            {"id":"p1","app_type":"claude","name":"A","settings_config":"{\"apiKey\":\"sk-x\"}"}
        ]}});
        let apply = post_json(
            &router,
            "/api/fusion-exec/migration-apply",
            json!({"dbPath": "data/m.db", "sourceTablesJson": serde_json::to_string(&source).unwrap(), "confirm": true}),
        )
        .await;
        assert_eq!(apply.status(), StatusCode::BAD_REQUEST);

        let undo = post_json(
            &router,
            "/api/fusion-exec/migration-undo",
            json!({"dbPath": "data/m.db", "journalPath": "data/m.journal.json", "confirm": true}),
        )
        .await;
        assert_eq!(undo.status(), StatusCode::BAD_REQUEST);
        assert!(!store_root().join("data").exists());
    }

    #[tokio::test]
    async fn backup_seal_open_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let store = store_root();
        std::fs::create_dir_all(store.join("src")).unwrap();
        std::fs::write(store.join("src/note.txt"), "http-body").unwrap();
        let router = fusion_exec_routes();

        let seal = post_json(
            &router,
            "/api/fusion-exec/backup-seal",
            json!({"sourceDir": "src", "password": "password12345", "outFile": "b.bin", "confirm": true}),
        )
        .await;
        assert!(seal.status().is_success());
        let seal_v = body_value(seal).await;
        assert_eq!(seal_v["memberCount"], json!(1));

        let open = post_json(
            &router,
            "/api/fusion-exec/backup-open",
            json!({"envelopeFile": "b.bin", "password": "password12345", "outDir": "restore", "confirm": true}),
        )
        .await;
        assert!(open.status().is_success());
        let open_v = body_value(open).await;
        assert_eq!(open_v["restored"], json!(true));
    }

    #[tokio::test]
    async fn approval_register_approve_consume_over_http() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();

        let reg = post_json(
            &router,
            "/api/fusion-exec/library-skill-approve",
            json!({"action": "register", "requestId": "h1", "source": "m://x", "target": "skills/x", "confirm": true}),
        )
        .await;
        assert_eq!(body_value(reg).await["state"], json!("Pending"));

        let appr = post_json(
            &router,
            "/api/fusion-exec/library-skill-approve",
            json!({"action": "approve", "requestId": "h1", "confirm": true}),
        )
        .await;
        assert_eq!(body_value(appr).await["state"], json!("Approved"));

        let consume = post_json(
            &router,
            "/api/fusion-exec/library-skill-approve",
            json!({"action": "consume_once", "requestId": "h1", "confirm": true}),
        )
        .await;
        assert_eq!(body_value(consume).await["state"], json!("Consumed"));

        let again = post_json(
            &router,
            "/api/fusion-exec/library-skill-approve",
            json!({"action": "consume_once", "requestId": "h1", "confirm": true}),
        )
        .await;
        let again_v = body_value(again).await;
        assert_eq!(again_v["ok"], json!(false));
    }

    #[tokio::test]
    async fn provider_import_confirmed_seals_provider() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();
        let resp = post_json(
            &router,
            "/api/fusion-exec/provider-import",
            json!({"deeplink": "magpie://provider?name=http-provider&responses=https://api.example.com/v1&key=sk-http-123", "overwrite": true, "confirm": true}),
        )
        .await;
        assert!(resp.status().is_success());
        let v = body_value(resp).await;
        assert_eq!(v["imported"], json!(true));
        assert!(!v.to_string().contains("sk-http-123"));
    }

    #[tokio::test]
    async fn provider_import_preview_masks_key() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();
        let resp = post_json(
            &router,
            "/api/fusion-exec/provider-import",
            json!({"deeplink": "magpie://provider?name=p&key=sk-mask-999", "confirm": false}),
        )
        .await;
        assert!(resp.status().is_success());
        let v = body_value(resp).await;
        assert_eq!(v["preview"]["apiKey"], json!("***"));
        assert!(!v.to_string().contains("sk-mask-999"));
    }

    #[tokio::test]
    async fn models_fetch_rejects_loopback_in_production() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();
        let resp = post_json(
            &router,
            "/api/fusion-exec/models-fetch",
            json!({"baseUrl": "http://127.0.0.1:1/models"}),
        )
        .await;
        // 生产守卫拒绝回环：不发真实网络，走错误出口 400。
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn non_object_body_does_not_panic() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/fusion-exec/config-apply")
            .header("content-type", "application/json")
            .body(Body::from("[]"))
            .unwrap();
        let resp = router.oneshot(req).await.unwrap();
        // axum Json extractor 拒绝非对象 JSON 时返回 400。
        assert!(matches!(
            resp.status(),
            StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY
        ));
    }

    #[tokio::test]
    async fn missing_required_field_returns_400() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();
        let resp = post_json(
            &router,
            "/api/fusion-exec/mode-switch",
            json!({"mode": "direct"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn models_fetch_missing_base_url_is_400() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();
        let resp = post_json(&router, "/api/fusion-exec/models-fetch", json!({})).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let v = body_value(resp).await;
        assert!(v["error"].as_str().unwrap().contains("baseUrl"));
    }

    #[tokio::test]
    async fn migration_apply_missing_db_path_is_400() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();
        let resp = post_json(
            &router,
            "/api/fusion-exec/migration-apply",
            json!({"sourceTablesJson": r#"{"tables":{}}"#, "confirm": true}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn approval_unsupported_action_is_400() {
        let dir = tempfile::tempdir().unwrap();
        let _g = HomeGuard::new(dir.path());
        let router = fusion_exec_routes();
        let resp = post_json(
            &router,
            "/api/fusion-exec/library-skill-approve",
            json!({"action": "purge", "requestId": "x", "confirm": true}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }
}
