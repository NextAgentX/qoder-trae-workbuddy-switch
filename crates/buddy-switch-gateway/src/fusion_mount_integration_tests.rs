//! 双上游融合网关路由真实挂载验证（轨道 A `fusion_key_portal` + 轨道 D `fusion_gw_compat` 并入 `lib.rs` `router()` 后）。
//!
//! 全部通过 `tower::ServiceExt::oneshot` 真打请求到正式 `router(state)`，区分：
//! - axum 路由未命中的空体 404 / 405；
//! - 处理器真实执行后返回的业务状态码与 JSON 信封（401 认证门、503 backend_not_injected、join_disabled 业务 404 等）；
//! 并验证浏览器守卫在中间件边界上的位置符合设计（门户不被误拦、LLM/兼容端点仍受保护）。

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use serde_json::Value;
use tower::ServiceExt;

use super::{router, GatewayConfig, GatewayState};

fn isolated_home(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("wbs-fusion-gw-mount-{}-{}", tag, uuid::Uuid::new_v4().simple()));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

async fn send(
    app: &axum::Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    extra_headers: &[(&str, &str)],
) -> (StatusCode, String) {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "127.0.0.1:57892");
    for (k, v) in extra_headers {
        b = b.header(*k, *v);
    }
    let req = match body {
        Some(v) => b
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(v.to_string()))
            .unwrap(),
        None => b.body(Body::empty()).unwrap(),
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn fusion_mount_key_portal_routes_answer_and_bypass_browser_guard_safely() {
    let _guard = crate::test_env::HomeEnvGuard::set(isolated_home("portal"));
    let state = GatewayState::new(GatewayConfig::default());
    let app = router(state);

    // 1. `/api/hello` 必须 200 且返回 JSON（默认 buddy-switch 或 magpie 兼容两字段，绝不 404）
    let (s_hello, b_hello) = send(&app, Method::GET, "/api/hello", None, &[]).await;
    assert_eq!(s_hello, StatusCode::OK, "/api/hello 未正确挂载：{s_hello} {b_hello}");
    let v_hello: Value = serde_json::from_str(&b_hello).unwrap();
    assert!(v_hello.get("name").and_then(Value::as_str).is_some(), "hello 响应缺少 name：{b_hello}");

    // 2. 认证保护端点未带 Key 时必须返回 401（证明路由命中处理器且鉴权门生效，而非空体 404）
    for path in ["/me", "/v1/magpie/me", "/v1/magpie/keys"] {
        let (st, body) = send(&app, Method::GET, path, None, &[]).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "{path} 未命中处理器鉴权门（status={st}, body={body}）");
        assert!(!body.is_empty(), "{path} 返回空体，疑似未命中路由");
    }

    // 3. 子 Key 吊销路径（含 axum 0.7 `:id` 参数路径）必须真正匹配
    let (s_del, b_del) = send(&app, Method::DELETE, "/v1/magpie/keys/child-nonexistent-id", None, &[]).await;
    assert!(
        s_del == StatusCode::UNAUTHORIZED || s_del == StatusCode::FORBIDDEN || s_del == StatusCode::NOT_FOUND && b_del.contains("child"),
        "DELETE /v1/magpie/keys/:id 未命中（status={s_del} body={b_del}）"
    );
    let (s_rev, b_rev) = send(
        &app,
        Method::POST,
        "/v1/magpie/keys/revoke",
        Some(serde_json::json!({"key_id": "nonexistent"})),
        &[],
    )
    .await;
    assert_ne!(s_rev, StatusCode::NOT_FOUND, "POST /v1/magpie/keys/revoke 未挂载：{b_rev}");

    // 4. `/join` 与 `/v1/magpie/join`：模拟真实浏览器导航头（Sec-Fetch-Site / Sec-Fetch-Mode），
    //    不能被外层 `browser_guard` 以 403 `err.browser_origin.blocked` 拦截。
    let browser_nav_headers: &[(&str, &str)] = &[
        ("Sec-Fetch-Site", "none"),
        ("Sec-Fetch-Mode", "navigate"),
        ("Sec-Fetch-Dest", "document"),
    ];
    let (s_join, b_join) = send(&app, Method::GET, "/join", None, browser_nav_headers).await;
    assert!(!b_join.contains("browser_origin.blocked"), "`/join` 被 browser_guard 误拦了：{b_join}");
    assert!(!b_join.contains("err.browser_origin.blocked"), "`/join` 被 browser_guard 误拦：{b_join}");
    // 默认 lan_share_enabled=false 时处理器返回 join_disabled 业务 404 JSON（证明命中了 join_page_handler，而不是空体 router-404）；
    // 若宿主开启 LAN 则返回 200 HTML。两种情况均合法，但绝不返回空体 404。
    assert!(
        s_join == StatusCode::OK || (s_join == StatusCode::NOT_FOUND && b_join.contains("join_disabled")),
        "意外的 `/join` 响应：status={s_join} body={b_join}"
    );

    let (s_jprobe, b_jprobe) = send(&app, Method::GET, "/v1/magpie/join", None, &[]).await;
    assert_ne!(s_jprobe, StatusCode::NOT_FOUND, "`/v1/magpie/join` GET 探针未命中路由");
    assert!(!b_jprobe.is_empty(), "`/v1/magpie/join` GET 返回空体");

    // 5. 现有 LLM 路由仍然受 browser_guard 保护（验证没有为了放开门户而误伤全局安全层）
    let (s_llm, b_llm) = send(
        &app,
        Method::POST,
        "/v1/messages",
        Some(serde_json::json!({"model":"m","messages":[]})),
        &[("Origin", "http://evil.example")],
    )
    .await;
    assert_eq!(s_llm, StatusCode::FORBIDDEN, "现有 LLM 路由的 browser_guard 被破坏：{b_llm}");
    assert!(b_llm.contains("browser_origin"), "拒绝码不符合预期：{b_llm}");
}

#[tokio::test]
async fn fusion_mount_gw_compat_routes_answer_and_stay_protected_by_browser_guard() {
    let _guard = crate::test_env::HomeEnvGuard::set(isolated_home("compat"));
    let state = GatewayState::new(GatewayConfig::default());
    let app = router(state);

    // 1. 路由事件快照（事件缓冲始终在，无需 Provider）→ 200 且非空 JSON
    let (s_snap, b_snap) = send(&app, Method::GET, "/v1/magpie/route-events/snapshot", None, &[]).await;
    assert_eq!(s_snap, StatusCode::OK, "route-events/snapshot 未正确挂载：{s_snap} {b_snap}");
    let v_snap: Value = serde_json::from_str(&b_snap).unwrap_or(Value::Null);
    assert!(v_snap.is_object() || v_snap.is_array(), "snapshot 响应非 JSON：{b_snap}");

    // 2. 需要后端 Provider 的端点未注入时必须如实返回 503（证明命中处理器且 fail-closed，而非伪造 200 或 404）
    // `/v1/codex/models` 已注入真实 GatewayCatalogProvider：应返回 200 与合法 {"models":[...]} 信封
    let (s_cat, b_cat) = send(&app, Method::GET, "/v1/codex/models", None, &[]).await;
    assert_eq!(s_cat, StatusCode::OK, "/v1/codex/models 注入真实目录后应返回 200：{s_cat} {b_cat}");
    let v_cat: Value = serde_json::from_str(&b_cat).unwrap_or(Value::Null);
    assert!(v_cat.get("models").map(|m| m.is_array()).unwrap_or(false), "codex/models 响应应含 models 数组：{b_cat}");

    // `/v1/magpie/concurrency` 自 Wave 3.5 起在生产 lib.rs 注入真实 ConcurrencyGate：返回真实 200 快照（非伪造静态桩）
    let (s_conc, b_conc) = send(&app, Method::GET, "/v1/magpie/concurrency", None, &[]).await;
    assert_eq!(s_conc, StatusCode::OK, "注入真实 ConcurrencyGate 后 /v1/magpie/concurrency 应返回 200：{s_conc} {b_conc}");
    let v_conc: Value = serde_json::from_str(&b_conc).unwrap_or(Value::Null);
    assert_eq!(v_conc.get("object").and_then(|x| x.as_str()), Some("concurrency"), "{b_conc}");
    assert!(v_conc.get("data").map(|m| m.is_object()).unwrap_or(false), "上游原生 data map 字段应在：{b_conc}");
    assert!(v_conc.get("keys").map(|m| m.is_object()).unwrap_or(false), "上游原生 keys map 字段应在：{b_conc}");
    // 并发闸位于 browser_guard 内侧：网页 Origin 读取并发状态必须被 403 拦截
    let (s_conc_b, b_conc_b) = send(&app, Method::GET, "/v1/magpie/concurrency", None, &[("Origin", "https://malicious-page.example")]).await;
    assert_eq!(s_conc_b, StatusCode::FORBIDDEN, "concurrency 未受 browser_guard 保护：{b_conc_b}");
    assert!(b_conc_b.contains("browser_origin"), "concurrency 应返回 browser_origin 拒绝码：{b_conc_b}");

    // told / unrest 已注入真实 RestLedger：told 无 agent/user 参数返回 400 missing_account（校验先于空数据）；
    // unrest 无 key 且 all=false 返回 400 missing_key；unrest 不存在的 key 如实返回 200 {"lifted":false} 不假报 true。
    let (st_told, body_told) = send(&app, Method::GET, "/v1/magpie/told", None, &[]).await;
    assert_eq!(st_told, StatusCode::BAD_REQUEST, "已注入 told 后无参应 400 missing_account：{body_told}");
    assert!(body_told.contains("err.compat.missing_account"), "{body_told}");
    let (st_un, body_un) = send(&app, Method::POST, "/v1/magpie/unrest", Some(serde_json::json!({})), &[]).await;
    assert_eq!(st_un, StatusCode::BAD_REQUEST, "unrest 空 key 非 all 应 400：{body_un}");
    let (st_un2, body_un2) = send(&app, Method::POST, "/v1/magpie/unrest", Some(serde_json::json!({"key":"definitely-nonexistent-rest-key"})), &[]).await;
    assert_eq!(st_un2, StatusCode::OK, "unrest 不存在的 key 返回 200 且 lifted=false：{body_un2}");
    assert!(body_un2.contains("\"lifted\":false") || body_un2.contains("\"lifted\": false"), "{body_un2}");

    // 3. POST /v1/search 与 POST /v1/search/public 必须命中（非 404/405）
    for path in ["/v1/search", "/v1/search/public"] {
        let (st, body) = send(&app, Method::POST, path, Some(serde_json::json!({"query":"test","max_results":5})), &[]).await;
        assert!(
            st != StatusCode::NOT_FOUND && st != StatusCode::METHOD_NOT_ALLOWED,
            "POST {path} 未命中路由：status={st} body={body}"
        );
    }

    // 4. `/v1/codex/models` 位于 browser_guard 内侧：浏览器带 Origin 访问必须被 403 拦截（防网页读模型列表/消耗额度）
    let (s_browser, b_browser) = send(
        &app,
        Method::GET,
        "/v1/codex/models",
        None,
        &[("Origin", "https://malicious-page.example")],
    )
    .await;
    assert_eq!(s_browser, StatusCode::FORBIDDEN, "兼容端点未受 browser_guard 保护：{b_browser}");
    assert!(b_browser.contains("browser_origin"), "应返回 browser_origin 拒绝码：{b_browser}");

    // 5. 现有健康检查与原模型路由仍正常
    let (s_health, _) = send(&app, Method::GET, "/health", None, &[]).await;
    assert_eq!(s_health, StatusCode::OK, "/health 必须保持 200");
}
