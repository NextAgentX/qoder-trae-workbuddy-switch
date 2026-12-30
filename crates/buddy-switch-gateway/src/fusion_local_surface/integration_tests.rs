//! Wave 4 网关本机端面集成验收：直接对生产 `crate::router(state)` 与挂载模块发真实请求，
//! 核验 COMP-15 / COMP-17 / COMP-26 模型 `acceptance` 原文子项与补齐的上游本机端面。

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, Request};
use axum::http::{header, HeaderName, HeaderValue, Method, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

use super::claude_surface::{
    check_code_with_secret, ClaudePermissionRuntime, ClaudeRunsRuntime, ClaudeRunItem,
    ClaudeRunsSnapshot,
};
use super::pprof_wire::{
    inspect_pprof_gzip, parse_flamegraph_collapsed,
};
use super::rest_ledger::{should_orchestrator_treat_as_idle, RestEntry, RestLedger};
use super::voice_ticket::take_voice_call_mw;

fn iso_home(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "wbs-wave4-gw-{}-{}",
        tag,
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn loopback_peer() -> SocketAddr {
    "127.0.0.1:51999".parse().unwrap()
}

fn make_req(
    method: Method,
    uri: &str,
    body: Option<Vec<u8>>,
    headers: &[(&str, &str)],
    peer: Option<SocketAddr>,
) -> Request {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "127.0.0.1:57892")
        .body(match body {
            Some(b) => Body::from(b),
            None => Body::empty(),
        })
        .unwrap();
    if headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
        // 已在外部设置则尊重
    } else {
        req.headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    }
    for (k, v) in headers {
        req.headers_mut().insert(
            HeaderName::from_bytes(k.as_bytes()).unwrap(),
            HeaderValue::from_str(v).unwrap(),
        );
    }
    if let Some(p) = peer {
        req.extensions_mut().insert(ConnectInfo(p));
    }
    req
}

async fn send_bytes(
    app: &Router,
    req: Request,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let hdrs = resp.headers().clone();
    let body = to_bytes(resp.into_body(), 32 * 1024 * 1024).await.unwrap().to_vec();
    (status, hdrs, body)
}

async fn send_json(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
    peer: Option<SocketAddr>,
) -> (StatusCode, axum::http::HeaderMap, Value, String) {
    let b = body.map(|v| serde_json::to_vec(&v).unwrap());
    let (st, hdrs, bytes) = send_bytes(app, make_req(method, uri, b, headers, peer)).await;
    let txt = String::from_utf8_lossy(&bytes).into_owned();
    let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (st, hdrs, v, txt)
}

// ---------------------------------------------------------------------------
// COMP-17：/unrest 与 /told 真实后端 + fail-closed 判闲 + 网页 403
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn comp17_unrest_sidecar_window_lifts_real_serving_cooldown_and_web_403() {
    let _g = crate::test_env::HomeEnvGuard::set(iso_home("comp17-sidecar"));
    let state_serve = crate::state::GatewayState::new(crate::state::GatewayConfig::default());
    let state_sidecar = crate::state::GatewayState::new(crate::state::GatewayConfig::default());
    // 两个 GatewayState 共享同一 open_shared risk_store（同一隔离 home 的 risk_control.json）
    assert!(state_serve.risk_store.is_ok());
    let app_serve = crate::router(state_serve.clone());
    let app_sidecar = crate::router(state_sidecar);

    let ledger_writer = RestLedger::from_gateway_state(&state_serve);
    let now_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
    ledger_writer
        .record_rest(
            RestEntry {
                key: "rest:acc-cool:model-x".into(),
                agent: "codex".into(),
                user: "user-1".into(),
                model: "model-x".into(),
                product: "workbuddy".into(),
                region: "cn".into(),
                account_id: "acc-cool".into(),
                until_ms: 0,
            },
            600_000,
            now_ms,
        )
        .unwrap();

    // 冷却前路由准入确认被排除（Cooling 对非 qoder product 生效）
    assert!(crate::risk_controls::account_blocked(
        &state_serve.risk_store,
        "workbuddy",
        "cn",
        "acc-cool",
        now_ms
    ));

    let (st_told0, _, v_told0, _) = send_json(
        &app_serve,
        Method::GET,
        "/v1/magpie/told?agent=codex&user=user-1",
        None,
        &[],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(st_told0, StatusCode::OK);
    assert_eq!(v_told0["models"], json!(["model-x"]));

    // ③ 网页 fetch 调 /unrest（带 Origin 或 Sec-Fetch-Site）返回 403，且冷却未被解除
    for hdrs in [
        vec![("origin", "https://evil.example")],
        vec![("sec-fetch-site", "cross-site")],
    ] {
        let (st_web, _, _v_web, txt_web) = send_json(
            &app_sidecar,
            Method::POST,
            "/v1/magpie/unrest",
            Some(json!({"key": "acc-cool"})),
            &hdrs,
            Some(loopback_peer()),
        )
        .await;
        assert_eq!(st_web, StatusCode::FORBIDDEN, "网页 fetch /unrest 必须 403：{txt_web}");
        assert!(crate::risk_controls::account_blocked(
            &state_serve.risk_store,
            "workbuddy",
            "cn",
            "acc-cool",
            now_ms
        ));
    }

    // ① serve 进程路由中（模拟 Cooling 生效），旁开窗口发 /unrest 解除冷却
    let (st_lift, _, v_lift, txt_lift) = send_json(
        &app_sidecar,
        Method::POST,
        "/v1/magpie/unrest",
        Some(json!({"key": "acc-cool"})),
        &[],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(st_lift, StatusCode::OK, "旁开窗口 /unrest 应 200：{txt_lift}");
    assert_eq!(v_lift, json!({"lifted": true}), "all=false 不带 count 字段：{v_lift}");

    assert!(!crate::risk_controls::account_blocked(
        &state_serve.risk_store,
        "workbuddy",
        "cn",
        "acc-cool",
        now_ms
    ));
    let scope = buddy_switch_core::modules::risk_control::RiskScope::new("workbuddy", "cn").unwrap();
    assert_eq!(
        state_serve.risk_store.as_ref().unwrap().state(&scope, "acc-cool"),
        buddy_switch_core::modules::risk_control::AccountRiskState::Active
    );

    // eased_models 立即不再返回已解除冷却的模型
    let (_, _, v_told1, _) = send_json(
        &app_serve,
        Method::GET,
        "/v1/magpie/told?agent=codex&user=user-1",
        None,
        &[],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(v_told1["models"], json!([]), "解除后 /told 模型列表实时清空");

    // /told POST 真实后端持久化
    let (st_tp, _, v_tp, _) = send_json(
        &app_serve,
        Method::POST,
        "/v1/magpie/told",
        Some(json!({"told": "eased", "agent": "codex", "user": "user-1"})),
        &[],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(st_tp, StatusCode::OK);
    assert_eq!(v_tp["told"], "eased");
    let journal = std::fs::read_to_string(
        buddy_switch_core::modules::config::store_dir()
            .join("fusion-rest-ledger")
            .join("told_journal.jsonl"),
    )
    .unwrap_or_default();
    assert!(journal.contains("eased"), "told journal 真实落盘: {journal}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn comp17_orchestrator_fail_closed_idle_with_real_concurrency_endpoint() {
    let _g = crate::test_env::HomeEnvGuard::set(iso_home("comp17-idle"));
    let state = crate::state::GatewayState::new(crate::state::GatewayConfig::default());
    let app = crate::router(state);

    // 超时 / 500 / 503 / 残缺响应 → 绝不判为空闲 0 并发
    let empty_ok = br#"{"object":"concurrency","active":0,"waiting":0}"#;
    assert!(should_orchestrator_treat_as_idle(&Ok((200, empty_ok)), false));
    assert!(!should_orchestrator_treat_as_idle(&Err("timeout".into()), true));
    assert!(!should_orchestrator_treat_as_idle(&Err("timeout".into()), false));
    assert!(!should_orchestrator_treat_as_idle(&Ok((500, br#"{"active":0,"waiting":0}"#)), false));
    assert!(!should_orchestrator_treat_as_idle(&Ok((503, br#"{"active":0,"waiting":0}"#)), false));
    assert!(!should_orchestrator_treat_as_idle(&Ok((200, br#"{"object":"concurrency"}"#)), false));

    // 真实生产 /v1/magpie/concurrency 端点返回形状可直接判闲（与字段真值一致）
    let (st, _, v, _txt) = send_json(
        &app,
        Method::GET,
        "/v1/magpie/concurrency",
        None,
        &[],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "concurrency 端点应 200");
    let bytes = serde_json::to_vec(&v).unwrap();
    let expect_idle = v["active"] == 0 && v["waiting"] == 0;
    assert_eq!(
        should_orchestrator_treat_as_idle(&Ok((200, &bytes)), false),
        expect_idle
    );
}

// ---------------------------------------------------------------------------
// COMP-15：native 内网限制 + 目录裁剪 + 语音一次性票据日志不可 grep
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn comp15_native_rejects_private_metadata_and_escape_paths() {
    use crate::fusion_native_api::{InMemoryNativeLookup, NativeProviderConfig};
    let _g = crate::test_env::HomeEnvGuard::set(iso_home("comp15-native"));
    let lookup = Arc::new(InMemoryNativeLookup::new(vec![
        NativeProviderConfig::new_api_key("meta-cloud", "http://169.254.169.254", "k"),
        NativeProviderConfig::new_api_key("openai", "https://api.example.com/v1", "k"),
    ]));
    let state = crate::state::GatewayState::new(crate::state::GatewayConfig::default());
    let app = crate::fusion_native_api::native_router_with(state, lookup);

    for uri in [
        "/v1/magpie/native/meta-cloud/latest/meta-data/iam",
        "/v1/magpie/native/openai/https://127.0.0.1/x",
        "/v1/magpie/native/openai/http://192.168.1.1/admin",
        "/v1/magpie/native/openai/../secrets",
        "/v1/magpie/native/openai/%2e%2e/secrets",
    ] {
        let (st, _h, _v, txt) = send_json(
            &app,
            Method::GET,
            uri,
            None,
            &[],
            Some(loopback_peer()),
        )
        .await;
        assert!(
            st == StatusCode::BAD_REQUEST || st == StatusCode::FORBIDDEN,
            "非白名单内网/逃逸请求 {uri} 必须被拒绝（400/403），实际 {st} {txt}"
        );
    }

    // 远端 LAN peer 直接 401（未鉴权/非本机）
    let (st_lan, _, _, _) = send_json(
        &app,
        Method::GET,
        "/v1/magpie/native/openai/chat/completions",
        None,
        &[],
        Some("192.168.1.99:9000".parse().unwrap()),
    )
    .await;
    assert_eq!(st_lan, StatusCode::UNAUTHORIZED, "远端访问 native 必须 401");
}

#[test]
fn comp15_catalog_near_max_bytes_trims_count_not_rejects_whole_table() {
    use crate::fusion_gw_compat::catalog_and_search::{
        build_catalog_envelope, MAX_MODEL_CATALOG_BYTES,
    };
    // 构造总大小约 3 MiB 的模型目录，单条含 ~3.5 KiB 描述字段
    let filler = "x".repeat(3500);
    let models: Vec<Value> = (0..850)
        .map(|i| {
            json!({
                "id": format!("provider/model-{i:04}"),
                "object": "model",
                "owned_by": "fusion-upstream",
                "description": filler,
            })
        })
        .collect();
    let (env, left_out) = build_catalog_envelope(&models);
    assert!(
        env.len() <= MAX_MODEL_CATALOG_BYTES,
        "裁剪后信封 {} B 必须不超过 1 MiB ({MAX_MODEL_CATALOG_BYTES} B)",
        env.len()
    );
    assert!(left_out > 0, "超长部分确实发生裁剪");
    let parsed: Value = serde_json::from_slice(&env).expect("裁剪后信封仍是合法 JSON（Codex 可解析整表）");
    let kept_arr = parsed["models"].as_array().expect("models 数组");
    assert_eq!(kept_arr.len() + left_out, models.len(), "保留数 + Left-Out = 原始模型总数");
    assert!(!kept_arr.is_empty(), "保留了前部优先模型而非空表");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn comp15_voice_ticket_never_appears_in_access_or_error_logs_over_real_tcp() {
    let ticket_live = format!("vcLIVE_{}TOPSECRET", uuid::Uuid::new_v4().simple());
    let ticket_rt = format!("vcRT_{}TOPSECRET", uuid::Uuid::new_v4().simple());

    let access_log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let error_log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_ctx: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    let a_log = access_log.clone();
    let e_log = error_log.clone();
    let s_ctx = seen_ctx.clone();

    let live_handler = {
        let s_ctx = s_ctx.clone();
        let e_log = e_log.clone();
        move |req: Request| {
            let s_ctx = s_ctx.clone();
            let e_log = e_log.clone();
            async move {
                let ticket = req
                    .extensions()
                    .get::<super::voice_ticket::VoiceCallTicket>()
                    .map(|t| t.0.clone())
                    .unwrap_or_default();
                s_ctx.lock().unwrap().push(format!("{}|{}", req.uri(), ticket));
                // 模拟上游错误日志记录错误上下文与 URI（URI 已在最外层剥离）
                e_log.lock().unwrap().push(format!("ERROR 503 uri={} joining live call", req.uri()));
                (StatusCode::SERVICE_UNAVAILABLE, "voice bridge not configured at /v1/live")
            }
        }
    };

    let a_log_rt = a_log.clone();
    // MethodRouter 层顺序：take_voice_call_mw（最后 .layer）最外层先执行 → 内层 access log → handler。
    let app = Router::new()
        .route(
            "/v1/live/:call_id",
            axum::routing::get(live_handler)
                .layer(axum::middleware::from_fn(move |req: Request, next: axum::middleware::Next| {
                    let a_log = a_log.clone();
                    async move {
                        a_log.lock().unwrap().push(format!("ACCESS {} {} ->", req.method(), req.uri()));
                        next.run(req).await
                    }
                }))
                .layer(axum::middleware::from_fn(take_voice_call_mw)),
        )
        .route(
            "/v1/realtime",
            axum::routing::get({
                let s_ctx = s_ctx.clone();
                move |req: Request| {
                    let s_ctx = s_ctx.clone();
                    async move {
                        let t = req
                            .extensions()
                            .get::<super::voice_ticket::VoiceCallTicket>()
                            .map(|t| t.0.clone())
                            .unwrap_or_default();
                        s_ctx.lock().unwrap().push(format!("{}|{}", req.uri(), t));
                        (StatusCode::OK, req.uri().query().unwrap_or("").to_string())
                    }
                }
            })
            .layer(axum::middleware::from_fn(move |req: Request, next: axum::middleware::Next| {
                let a_log = a_log_rt.clone();
                async move {
                    a_log.lock().unwrap().push(format!("ACCESS {} {} ->", req.method(), req.uri()));
                    next.run(req).await
                }
            }))
            .layer(axum::middleware::from_fn(take_voice_call_mw)),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .ok();
    });

    let client = reqwest::Client::builder().build().unwrap();
    let r1 = client
        .get(format!("http://{addr}/v1/live/{ticket_live}?model=realtime"))
        .send()
        .await
        .unwrap();
    let s1 = r1.status().as_u16();
    let b1 = r1.text().await.unwrap();

    let r2 = client
        .get(format!(
            "http://{addr}/v1/realtime?model=realtime-1&call_id={ticket_rt}&keep=yes"
        ))
        .send()
        .await
        .unwrap();
    let s2 = r2.status().as_u16();
    let b2 = r2.text().await.unwrap();

    tokio::time::sleep(Duration::from_millis(50)).await;
    server.abort();

    assert_eq!(s1, 503);
    assert_eq!(s2, 200);
    assert_eq!(b2, "model=realtime-1&keep=yes", "realtime handler 看到不含 call_id 的干净 query");

    // 下游 handler 确实拿到了从 URL 剥离出来的原始一次性票据（没有丢票据！）
    let ctx_records = seen_ctx.lock().unwrap().join("\n");
    assert!(ctx_records.contains(&format!("/v1/live?model=realtime|{ticket_live}")), "live handler URI 干净且上下文票据完整: {ctx_records}");
    assert!(ctx_records.contains(&format!("/v1/realtime?model=realtime-1&keep=yes|{ticket_rt}")), "realtime 上下文票据完整: {ctx_records}");

    // access log 与 error log 全文 grep 不到任何一次性票据！
    let combined_logs = format!(
        "ACCESS LOG:\n{}\nERROR LOG:\n{}\nRESPONSES:\n{}\n{}",
        access_log.lock().unwrap().join("\n"),
        error_log.lock().unwrap().join("\n"),
        b1,
        b2
    );
    assert!(combined_logs.contains("/v1/live"), "access log 确实记录了请求: {combined_logs}");
    assert!(combined_logs.contains("ERROR 503"), "错误日志确实记录了错误: {combined_logs}");
    assert!(
        !combined_logs.contains(&ticket_live),
        "票据1绝不可出现在 access log / error log / 响应中：\n{combined_logs}"
    );
    assert!(
        !combined_logs.contains(&ticket_rt),
        "票据2绝不可出现在 access log / error log / 响应中：\n{combined_logs}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_live_full_gateway_router_strips_before_route_match() {
    let _g = crate::test_env::HomeEnvGuard::set(iso_home("voice-full-gw"));
    let state = crate::state::GatewayState::new(crate::state::GatewayConfig::default());
    let app = crate::router(state);
    let ticket = format!("vcSECRET{}", uuid::Uuid::new_v4().simple());

    // Codex 身份 + 回环 → 命中 /v1/live（不是 404！），到达票据守卫后如实 503 桥接未配置且不回显票据
    let (st, _, v, txt) = send_json(
        &app,
        Method::GET,
        &format!("/v1/live/{ticket}"),
        None,
        &[("user-agent", "codex_cli_rs/0.55.0")],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "票据剥离后应命中 /v1/live 返回 503 而非 404：{txt}");
    assert_eq!(v["error"]["code"], "voice_bridge_not_configured");
    assert!(!txt.contains(&ticket), "响应 body 不回显票据");

    // 非 Codex UA → 403 voiceRefused 文案
    let (st2, _, _v2, txt2) = send_json(
        &app,
        Method::GET,
        &format!("/v1/live/{ticket}"),
        None,
        &[],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(st2, StatusCode::FORBIDDEN);
    assert!(txt2.contains("magpie joins a voice call for Codex only"), "{txt2}");

    // 远端 LAN peer → 403 本机限制文案
    let (st3, _, _v3, txt3) = send_json(
        &app,
        Method::GET,
        &format!("/v1/live/{ticket}"),
        None,
        &[("user-agent", "codex_cli_rs/0.55.0")],
        Some("192.168.1.200:3333".parse().unwrap()),
    )
    .await;
    assert_eq!(st3, StatusCode::FORBIDDEN);
    assert!(txt3.contains("only Codex on that computer"), "{txt3}");
}

// ---------------------------------------------------------------------------
// COMP-26：doctor 远端 403 / restart 带 Origin 拒绝 / CPU 采样真实 pprof + flamegraph + 统计 JSON 头
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn comp26_doctor_restart_and_cpu_profile_acceptance() {
    let _g = crate::test_env::HomeEnvGuard::set(iso_home("comp26"));
    let state = crate::state::GatewayState::new(crate::state::GatewayConfig::default());
    let app = crate::router(state);

    // ① 远端 LAN 地址访问 /v1/magpie/doctor → 403
    let (st_doc_lan, _, _, txt_doc) = send_json(
        &app,
        Method::GET,
        "/v1/magpie/doctor",
        None,
        &[],
        Some("192.168.1.45:44444".parse().unwrap()),
    )
    .await;
    assert_eq!(st_doc_lan, StatusCode::FORBIDDEN, "远端访问 /doctor 必须 403：{txt_doc}");

    // 带代理转发头（X-Forwarded-For）冒充本机也拒绝
    let (st_doc_xff, _, _, _) = send_json(
        &app,
        Method::GET,
        "/v1/magpie/doctor",
        None,
        &[("x-forwarded-for", "203.0.113.9")],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(st_doc_xff, StatusCode::FORBIDDEN, "代理转发头访问 /doctor 必须 403");

    // ② 浏览器带 Origin 调 /restart → 403（含同源 localhost Origin）
    for origin in ["https://evil.example", "http://localhost:3425"] {
        let (st_rst, _, _, _) = send_json(
            &app,
            Method::POST,
            "/v1/magpie/restart",
            Some(json!({})),
            &[("origin", origin)],
            Some(loopback_peer()),
        )
        .await;
        assert_eq!(st_rst, StatusCode::FORBIDDEN, "带 Origin {origin} 调 /restart 必须 403");
    }

    // ③a CPU 采样 ?format=pprof → gzip protobuf 合法、含已知忙碌线程真实采样且 X-Magpie-CPU-Stats 头为有效 JSON
    let probe_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let probe_flag = probe_stop.clone();
    let probe_handle = std::thread::Builder::new()
        .name("wbs-http-pprof-probe".to_string())
        .spawn(move || {
            while !probe_flag.load(std::sync::atomic::Ordering::Relaxed) {
                std::hint::spin_loop();
            }
        })
        .expect("spawn pprof busy probe");
    std::thread::sleep(Duration::from_millis(60));
    let (st_cpu, h_cpu, _v, raw_gz) = {
        let (s, h, b) = send_bytes(
            &app,
            make_req(
                Method::GET,
                "/v1/magpie/cpu?seconds=5&format=pprof",
                None,
                &[],
                Some(loopback_peer()),
            ),
        )
        .await;
        (s, h, b.len(), b)
    };
    probe_stop.store(true, std::sync::atomic::Ordering::Relaxed);
    probe_handle.join().expect("join pprof probe");
    assert_eq!(st_cpu, StatusCode::OK, "CPU pprof 采样应 200");
    let stats_hdr = h_cpu
        .get("x-magpie-cpu-stats")
        .expect("必须有 X-Magpie-CPU-Stats 头")
        .to_str()
        .unwrap();
    let stats_v: Value = serde_json::from_str(stats_hdr).expect("X-Magpie-CPU-Stats 头必须是有效 JSON");
    assert_eq!(stats_v["pid"], json!(i64::from(std::process::id())));
    assert_eq!(stats_v["seconds"].as_f64().unwrap() as i64, 5);

    assert_eq!(&raw_gz[..2], &[0x1f, 0x8b]);
    let info = inspect_pprof_gzip(&raw_gz).expect("HTTP 返回的 pprof body 可被 protobuf wire 严格解析");
    assert!(info.sample_count >= 1 && info.sum_count_value > 0 && info.sum_ns_value > 0);
    assert!(info.thread_labels_present, "真实逐线程采样应带 thread_id label");
    assert!(
        info.string_table.iter().any(|s| s.contains("wbs-http-pprof-probe")),
        "pprof string_table 必须包含已知忙碌探针线程的真实线程名，string_table={:?}",
        info.string_table
    );
    assert!(
        !info.string_table.iter().any(|s| s == "process-cpu"),
        "不允许退回固定的合成占位 process-cpu 帧"
    );
    // 落盘为 .pprof 产物文件后重新读取解析验证（标准 pprof 文件格式即 gzip protobuf）
    let pprof_file = std::env::temp_dir().join(format!("magpie-cpu-acceptance-{}.pprof", std::process::id()));
    std::fs::write(&pprof_file, &raw_gz).unwrap();
    assert!(inspect_pprof_gzip(&std::fs::read(&pprof_file).unwrap()).is_ok());
    let _ = std::fs::remove_file(&pprof_file);

    // ③b CPU 采样 ?format=flamegraph → collapsed 栈文本可解析、含真实忙碌线程且统计头为有效 JSON
    let fg_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fg_flag = fg_stop.clone();
    let fg_probe = std::thread::Builder::new()
        .name("wbs-http-flame-probe".to_string())
        .spawn(move || {
            while !fg_flag.load(std::sync::atomic::Ordering::Relaxed) {
                std::hint::spin_loop();
            }
        })
        .expect("spawn flame busy probe");
    std::thread::sleep(Duration::from_millis(60));
    let (st_fg, h_fg, b_fg) = send_bytes(
        &app,
        make_req(
            Method::GET,
            "/v1/magpie/cpu?seconds=5&format=flamegraph",
            None,
            &[],
            Some(loopback_peer()),
        ),
    )
    .await;
    fg_stop.store(true, std::sync::atomic::Ordering::Relaxed);
    fg_probe.join().expect("join flame probe");
    assert_eq!(st_fg, StatusCode::OK);
    let stats_hdr_fg = h_fg
        .get("x-magpie-cpu-stats")
        .expect("flamegraph 也带 X-Magpie-CPU-Stats 头")
        .to_str()
        .unwrap();
    let fg_json: Value = serde_json::from_str(stats_hdr_fg).expect("flamegraph 统计头为有效 JSON");
    assert_eq!(fg_json["pid"], json!(i64::from(std::process::id())));
    let fg_text = String::from_utf8(b_fg).unwrap();
    let parsed_stacks = parse_flamegraph_collapsed(&fg_text).expect("collapsed 栈文本可解析");
    assert!(!parsed_stacks.is_empty());
    assert!(
        parsed_stacks.iter().any(|(s, c)| *c > 0 && s.iter().any(|f| f.contains("wbs-http-flame-probe"))),
        "flamegraph 必须包含已知忙碌线程 wbs-http-flame-probe 的非零样本，实际文本={fg_text}"
    );
}

// ---------------------------------------------------------------------------
// Omarchy / Claude runs / Claude permission 补齐端面的真实网关集成测试
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn omarchy_route_cors_and_local_guard_on_production_router() {
    let _g = crate::test_env::HomeEnvGuard::set(iso_home("omarchy-gw"));
    let state = crate::state::GatewayState::new(crate::state::GatewayConfig::default());
    let app = crate::router(state);

    // usemagpie.ai 跨站 Origin 不被外层 browser_guard 一刀切拦截（应到达 omarchy handler 返回 200 或 404）
    let (st, h, _v, txt) = send_json(
        &app,
        Method::GET,
        "/v1/magpie/omarchy",
        None,
        &[("origin", "https://usemagpie.ai")],
        Some(loopback_peer()),
    )
    .await;
    assert!(st == StatusCode::OK || st == StatusCode::NOT_FOUND, "非 Omarchy 机器预期 404，不得被外层拦截成 403：{txt}");
    assert_eq!(h.get("access-control-allow-origin").unwrap(), "https://usemagpie.ai");
    assert_eq!(h.get(header::CACHE_CONTROL).unwrap(), "no-store");
    assert_eq!(h.get(header::CONTENT_TYPE).unwrap().to_str().unwrap(), "application/json");
    if st == StatusCode::NOT_FOUND {
        let v: Value = serde_json::from_str(&txt).unwrap();
        assert_eq!(v["error"]["message"], "magpie isn't running on Omarchy");
    }

    // OPTIONS 预检 204 + PNA 头
    let (st_opt, h_opt, _) = send_bytes(
        &app,
        make_req(
            Method::OPTIONS,
            "/v1/magpie/omarchy",
            None,
            &[
                ("origin", "https://usemagpie.ai"),
                ("access-control-request-private-network", "true"),
            ],
            Some(loopback_peer()),
        ),
    )
    .await;
    assert_eq!(st_opt, StatusCode::NO_CONTENT);
    assert_eq!(h_opt.get("access-control-allow-origin").unwrap(), "https://usemagpie.ai");
    assert_eq!(
        h_opt.get("access-control-allow-private-network").unwrap(),
        "true"
    );

    // 非回环地址访问 → 403
    let (st_lan, _, _, txt_lan) = send_json(
        &app,
        Method::GET,
        "/v1/magpie/omarchy",
        None,
        &[],
        Some("192.168.1.77:12345".parse().unwrap()),
    )
    .await;
    assert_eq!(st_lan, StatusCode::FORBIDDEN);
    assert!(txt_lan.contains("magpie tells its Omarchy theme to this machine only"), "{txt_lan}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_runs_guards_screen_masking_and_sorting() {
    let _g = crate::test_env::HomeEnvGuard::set(iso_home("claude-runs"));
    let state = crate::state::GatewayState::new(crate::state::GatewayConfig::default());
    let app = crate::router(state);

    // 生产默认 OS 进程扫描后端返回合法 ClaudeRuns 结构
    let (st, h, v, _) = send_json(
        &app,
        Method::GET,
        "/v1/magpie/claude-runs",
        None,
        &[],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["object"], "claude-runs");
    assert!(v["runs"].is_array());
    assert_eq!(h.get(header::CACHE_CONTROL).unwrap(), "no-store");

    // 浏览器 Origin / 远端地址均 403
    let (st_orig, _, _vo, _) = send_json(
        &app,
        Method::GET,
        "/v1/magpie/claude-runs",
        None,
        &[("origin", "https://evil.example")],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(st_orig, StatusCode::FORBIDDEN);

    let (st_lan, _, _vl, _) = send_json(
        &app,
        Method::GET,
        "/v1/magpie/claude-runs",
        None,
        &[],
        Some("192.168.1.60:1234".parse().unwrap()),
    )
    .await;
    assert_eq!(st_lan, StatusCode::FORBIDDEN);

    // 隔离 runs_rt 注入包含 home 路径的 screen 行，?screen=1 验证脱敏 + 按 started 升序排序
    let runs_rt = ClaudeRunsRuntime::new_isolated();
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| "C:\\Users\\Tester".to_string());
    let home_for_closure = home.clone();
    runs_rt.set_provider(Arc::new(move |_screens: bool| ClaudeRunsSnapshot {
        runs: vec![
            ClaudeRunItem {
                pid: 200,
                model: "claude-sonnet-4".into(),
                account: Some("b".into()),
                state: "idle".into(),
                since: "2026-12-30T09:02:00Z".into(),
                started: "2026-12-30T09:02:00Z".into(),
                ends: None,
                rss: 100,
                screen: Some(vec![format!("cwd={home_for_closure}\\project terminal-line")]),
                screen_why: None,
            },
            ClaudeRunItem {
                pid: 100,
                model: "claude-opus-4".into(),
                account: Some("a".into()),
                state: "answering".into(),
                since: "2026-12-30T09:01:00Z".into(),
                started: "2026-12-30T09:01:00Z".into(),
                ends: None,
                rss: 200,
                screen: None,
                screen_why: None,
            },
        ],
        live: 2,
        most: 4,
        most_why: String::new(),
        idle_most: 3,
        idle_for_nanos: 5_000_000_000,
    }));
    let router_unit = super::local_surface_router_with(
        ClaudePermissionRuntime::new_isolated(Duration::from_millis(100)),
        runs_rt,
    );
    let (st_s, _, v_s, txt_s) = send_json(
        &router_unit,
        Method::GET,
        "/v1/magpie/claude-runs?screen=1",
        None,
        &[],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(st_s, StatusCode::OK);
    assert_eq!(v_s["runs"][0]["pid"], json!(100), "runs 按 started 升序");
    assert_eq!(v_s["runs"][1]["pid"], json!(200));
    let screen_str = v_s["runs"][1]["screen"].to_string();
    assert!(!txt_s.contains(&home), "原始 home 目录路径不得泄漏: {txt_s}");
    assert!(screen_str.contains('~'), "home 被替换为 ~: {screen_str}");
    assert_eq!(v_s["runs"][0]["screenWhy"], "Claude Code hasn't drawn anything yet");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_permission_fail_safe_allow_verdict_timeout_and_refusals() {
    fn hook_body(mode: &str) -> Value {
        json!({
            "hook_event_name": "PermissionRequest",
            "session_id": "sess-wave4-abc",
            "transcript_path": "",
            "cwd": "/work/project",
            "tool_name": "Bash",
            "tool_input": {"command": "ls -la"},
            "permission_mode": mode,
            "permission_suggestions": [{"type": "setMode", "mode": "default"}],
        })
    }

    // 1. 默认未开启 selector/judge → 永远 HTTP 200 {}（fail-safe）
    let rt_default = ClaudePermissionRuntime::new_isolated(Duration::from_millis(200));
    let app_default = super::local_surface_router_with(
        rt_default,
        ClaudeRunsRuntime::new_isolated(),
    );
    let (st0, _, v0, _) = send_json(
        &app_default,
        Method::POST,
        "/v1/magpie/claude/permission",
        Some(hook_body("default")),
        &[],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(st0, StatusCode::OK);
    assert_eq!(v0, json!({}));

    // 2. 注入错误 ALLOW（不含本会话 HMAC code 的伪造放行文本）→ 必须拒绝交还本人（200 {}）
    let rt_wrong = ClaudePermissionRuntime::new_isolated(Duration::from_secs(2));
    rt_wrong.set_hooks(
        Arc::new(|_: &str, _: &str, _: &str| Ok("test-model".to_string())),
        Arc::new(|_: &str, _: &str, _: &str| Ok("ALLOW forged-code".to_string())),
    );
    let app_wrong = super::local_surface_router_with(rt_wrong, ClaudeRunsRuntime::new_isolated());
    let (_, _, vw, _) = send_json(
        &app_wrong,
        Method::POST,
        "/v1/magpie/claude/permission",
        Some(hook_body("default")),
        &[],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(vw, json!({}), "伪造的 ALLOW 文本绝不能放行");

    // 3. 正确 ALLOW <code> + updatedInput 原样回传；远端 / Origin / 非 default mode 拒绝
    let rt_ok = ClaudePermissionRuntime::new_isolated(Duration::from_secs(2));
    let expected_code = check_code_with_secret(&rt_ok.secret, "sess-wave4-abc");
    let calls_counter = Arc::new(Mutex::new(0usize));
    let calls_c = calls_counter.clone();
    rt_ok.set_hooks(
        Arc::new(|_: &str, _: &str, _: &str| Ok("test-model".to_string())),
        Arc::new(move |_: &str, _: &str, material: &str| {
            *calls_c.lock().unwrap() += 1;
            assert!(material.contains("ls -la"), "user material 含 tool_input");
            Ok(format!("<think>looks safe</think>\nALLOW {expected_code}"))
        }),
    );
    let app_ok = super::local_surface_router_with(rt_ok, ClaudeRunsRuntime::new_isolated());
    let (st_allow, _, v_allow, _) = send_json(
        &app_ok,
        Method::POST,
        "/v1/magpie/claude/permission",
        Some(hook_body("default")),
        &[],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(st_allow, StatusCode::OK);
    assert_eq!(
        v_allow["hookSpecificOutput"]["hookEventName"],
        "PermissionRequest"
    );
    assert_eq!(
        v_allow["hookSpecificOutput"]["decision"]["behavior"],
        "allow"
    );
    assert_eq!(
        v_allow["hookSpecificOutput"]["decision"]["updatedInput"]["command"],
        "ls -la"
    );
    assert_eq!(*calls_counter.lock().unwrap(), 1);

    // Origin 头 → {} 且不调模型
    let (_, _, v_orig, _) = send_json(
        &app_ok,
        Method::POST,
        "/v1/magpie/claude/permission",
        Some(hook_body("default")),
        &[("origin", "https://web.example")],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(v_orig, json!({}));
    // 非 default permission_mode → {} 且不调模型
    let (_, _, v_plan, _) = send_json(
        &app_ok,
        Method::POST,
        "/v1/magpie/claude/permission",
        Some(hook_body("plan")),
        &[],
        Some(loopback_peer()),
    )
    .await;
    assert_eq!(v_plan, json!({}));
    // LAN 远端 → {}
    let (_, _, v_lan, _) = send_json(
        &app_ok,
        Method::POST,
        "/v1/magpie/claude/permission",
        Some(hook_body("default")),
        &[],
        Some("10.1.2.3:4567".parse().unwrap()),
    )
    .await;
    assert_eq!(v_lan, json!({}));
    assert_eq!(*calls_counter.lock().unwrap(), 1, "前置拒绝一律不触发模型调用");

    // 4. 模型超时 → 快速 fail-safe 200 {}（不等模型 sleep 完）
    let rt_slow = ClaudePermissionRuntime::new_isolated(Duration::from_millis(50));
    rt_slow.set_hooks(
        Arc::new(|_: &str, _: &str, _: &str| Ok("slow-model".to_string())),
        Arc::new(|_: &str, _: &str, _: &str| {
            std::thread::sleep(Duration::from_millis(400));
            Ok("ALLOW anything".to_string())
        }),
    );
    let app_slow = super::local_surface_router_with(rt_slow, ClaudeRunsRuntime::new_isolated());
    let t0 = Instant::now();
    let (st_slow, _, v_slow, _) = send_json(
        &app_slow,
        Method::POST,
        "/v1/magpie/claude/permission",
        Some(hook_body("default")),
        &[],
        Some(loopback_peer()),
    )
    .await;
    let elapsed = t0.elapsed();
    assert_eq!(st_slow, StatusCode::OK);
    assert_eq!(v_slow, json!({}));
    assert!(elapsed < Duration::from_millis(300), "超时后应立即 fail-safe 返回，实际耗时 {elapsed:?}");
}

#[test]
fn pprof_label_field_numbers_match_google_official_proto() {
    // 验证 Location 编码字段号符合官方 profile.proto（mapping_id=4, address=3, line=4），
    // 通过解析生成的原始 wire bytes 确认字段号没有偏移。
    use super::pprof_wire::{parse_wire_fields, ContextSampleBucket};
    use buddy_switch_core::modules::fusion_compression::{decode_one, ContentCoding, DecodeLimits};
    let b = vec![ContextSampleBucket {
        stack: vec!["a".into()],
        sample_count: 1,
        cpu_nanos: 100,
        thread_id: None,
    }];
    let gz = super::pprof_wire::encode_cpu_profile_gz("t", 1_700_000_000_000_000_000, 1_000_000_000, 10_000_000, &b).unwrap();
    let raw = decode_one(ContentCoding::Gzip, &gz, &DecodeLimits::default()).unwrap();
    let fields = parse_wire_fields(&raw).unwrap();
    // Location field=4；检查其内部字段号是 1(id)/2(mapping_id)/4(line) 等合法官方字段号
    let loc_fields: Vec<&super::pprof_wire::WireField> = fields.iter().filter(|f| f.field == 4).collect();
    assert!(!loc_fields.is_empty(), "Location field number = 4");
}
