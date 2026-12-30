use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use serde_json::{json, Value};
use tower::ServiceExt;

use super::{caller_from_parts, ledger_router_with_store};
use crate::apikey::ScopeMode;
use crate::fusion_child_key_auth::portal_root_dir;
use crate::fusion_key_portal::child_keys::ChildKeyLedger;
use crate::fusion_key_portal::policy_guard::EffectiveChildPolicy;
use crate::state::{GatewayConfig, GatewayState};
use buddy_switch_core::modules::fusion_ledger_honesty::kept::SessionCall;
use buddy_switch_core::modules::fusion_ledger_honesty::{format_rfc3339_ns, LedgerStore, UsageRow, QuotaInput, QuotaWindowInput};
use buddy_switch_core::modules::region::Region;

fn iso(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("wbs-ledger-api-{tag}-{}", uuid::Uuid::new_v4().simple()))
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn gw_row(id: &str, caller_key: &str, cost: f64, minutes_ago: i64) -> UsageRow {
    UsageRow {
        id: id.to_string(),
        origin: "gateway".to_string(),
        t_ns: now_ms() * 1_000_000 - minutes_ago * 60_000_000_000,
        agent: "claude".to_string(),
        provider: "p1".to_string(),
        model: "m1".to_string(),
        caller_key_id: caller_key.to_string(),
        input: 1000,
        output: 200,
        cost_usd: cost,
        priced: true,
        ..UsageRow::default()
    }
}

fn setup(tag: &str) -> (crate::test_env::HomeEnvGuard, GatewayState, Arc<LedgerStore>, axum::Router) {
    let guard = crate::test_env::HomeEnvGuard::set(iso(tag));
    let state = GatewayState::new(GatewayConfig::default());
    let store = Arc::new(LedgerStore::open_in_memory(iso(tag)).unwrap());
    let app = ledger_router_with_store(state.clone(), store.clone());
    (guard, state, store, app)
}

struct CallResp {
    status: StatusCode,
    body: Value,
}

async fn call(
    app: &axum::Router,
    method: Method,
    uri: &str,
    peer: Option<SocketAddr>,
    bearer: Option<&str>,
    content_type: Option<&str>,
    body: Option<Vec<u8>>,
    extra_headers: &[(&str, &str)],
) -> CallResp {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "127.0.0.1:57891");
    if let Some(k) = bearer {
        b = b.header(header::AUTHORIZATION, format!("Bearer {k}"));
    }
    if let Some(ct) = content_type {
        b = b.header(header::CONTENT_TYPE, ct);
    }
    for (k, v) in extra_headers {
        b = b.header(*k, *v);
    }
    let mut req = b
        .body(match body {
            Some(bytes) => Body::from(bytes),
            None => Body::empty(),
        })
        .unwrap();
    if let Some(p) = peer {
        req.extensions_mut().insert(axum::extract::ConnectInfo(p));
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({"_raw": String::from_utf8_lossy(&bytes).into_owned()}));
    CallResp { status, body }
}

fn loopback_peer() -> Option<SocketAddr> {
    Some("127.0.0.1:50001".parse().unwrap())
}

#[tokio::test]
async fn summary_and_requests_endpoints_real_http_with_limit1_and_validation() {
    let (_g, _s, store, app) = setup("basic");
    store.record_gateway_row(&gw_row("g1", "k1", 2.0, 10), now_ms()).unwrap();
    store.record_gateway_row(&gw_row("g2", "k2", 3.0, 11), now_ms()).unwrap();
    let sc = SessionCall {
        t: format_rfc3339_ns((now_ms() - 5 * 60_000) * 1_000_000),
        agent: "codex".to_string(),
        session: "s1".to_string(),
        model: "m2".to_string(),
        msg: "sm1".to_string(),
        request_id: "sreq1".to_string(),
        input: 50,
        output: 20,
        cost_usd: 4.0,
        ..SessionCall::default()
    };
    store.record_session_scan("s1.jsonl", &[sc], now_ms()).unwrap();

    let r = call(&app, Method::GET, "/v1/magpie/usage?period=all", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(r.status, StatusCode::OK, "body={}", r.body);
    assert_eq!(r.body["calls"], 2, "summary only counts gateway/reported, not session files");
    assert!((r.body["cost"].as_f64().unwrap() - 5.0).abs() < 1e-9);

    // limit 不在 summary 参数白名单：400 invalid_parameter
    let r_lim_sum = call(&app, Method::GET, "/v1/magpie/usage?limit=1", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(r_lim_sum.status, StatusCode::BAD_REQUEST);
    assert_eq!(r_lim_sum.body["error"]["param"], "limit");

    // requests 的 limit=1：rows 只有 1 条，total/through/direct 覆盖全部
    let r_lim_req = call(&app, Method::GET, "/v1/magpie/usage/requests?period=all&limit=1", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(r_lim_req.status, StatusCode::OK);
    assert_eq!(r_lim_req.body["rows"].as_array().unwrap().len(), 1);
    assert_eq!(r_lim_req.body["total"], 3);
    assert_eq!(r_lim_req.body["through"]["calls"], 2);
    assert_eq!(r_lim_req.body["direct"]["calls"], 1);

    // 精确参数校验不被外层吞掉
    for (q, want_param) in [
        ("period=1d", "period"),
        ("via=gateway", "via"),
        ("failed=True", "failed"),
        ("day=2026-02-30", "day"),
        ("route=0", "route"),
    ] {
        let r = call(&app, Method::GET, &format!("/v1/magpie/usage/requests?{q}"), loopback_peer(), None, None, None, &[]).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "q={q} body={}", r.body);
        assert_eq!(r.body["error"]["param"], want_param, "q={q}");
    }
}

#[tokio::test]
async fn cursor_feed_http_start_now_and_error_codes() {
    let (_g, _s, store, app) = setup("cursor");
    store.record_gateway_row(&gw_row("r-1", "k1", 1.0, 10), now_ms()).unwrap();

    let r_start = call(&app, Method::GET, "/v1/magpie/usage/requests?cursor=start", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(r_start.status, StatusCode::OK);
    assert_eq!(r_start.body["rows"].as_array().unwrap().len(), 1);
    assert!(r_start.body["deleted"].as_array().unwrap().is_empty());

    let r_now = call(&app, Method::GET, "/v1/magpie/usage/requests?cursor=now", loopback_peer(), None, None, None, &[]).await;
    let cur = r_now.body["next_cursor"].as_str().unwrap().to_string();
    assert_eq!(r_now.body["has_more"], false);

    store.record_gateway_row(&gw_row("r-2", "k1", 1.0, 2), now_ms()).unwrap();
    let inc = call(&app, Method::GET, &format!("/v1/magpie/usage/requests?cursor={cur}"), loopback_peer(), None, None, None, &[]).await;
    assert_eq!(inc.status, StatusCode::OK);
    assert_eq!(inc.body["rows"].as_array().unwrap().len(), 1);
    assert_eq!(inc.body["rows"][0]["id"], "r-2");

    for bad_cur in ["", "garbage"] {
        let r = call(&app, Method::GET, &format!("/v1/magpie/usage/requests?cursor={bad_cur}"), loopback_peer(), None, None, None, &[]).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
        assert_eq!(r.body["error"]["code"], "cursor_invalid");
        assert!(r.body["error"].get("param").is_none(), "feed error envelope has no param key");
    }

    let c0 = r_start.body["next_cursor"].as_str().unwrap();
    let chg = call(&app, Method::GET, &format!("/v1/magpie/usage/requests?cursor={c0}&agent=other"), loopback_peer(), None, None, None, &[]).await;
    assert_eq!(chg.status, StatusCode::BAD_REQUEST);
    assert_eq!(chg.body["error"]["code"], "cursor_filter_changed");
}

#[tokio::test]
async fn quota_history_http_live_points_and_failure_cache_misses() {
    let (_g, _s, store, app) = setup("quotahist");
    let base = now_ms() / 1000 - 3600;
    let q_live = QuotaInput {
        provider: "openai".to_string(),
        user: "u1".to_string(),
        read_at: Some(base),
        windows: vec![QuotaWindowInput {
            name: "5h".to_string(),
            line_name: "5h".to_string(),
            used: 25.0,
            resets_at: Some(base + 3600),
            reset_secs: 0,
            limit: 100.0,
            unlimited: false,
            text: false,
        }],
        ..QuotaInput::default()
    };
    store.record_quota_observation(&q_live, base).unwrap();
    // 15m 后断网失败 2 次
    let q_fail = QuotaInput {
        provider: "openai".to_string(),
        user: "u1".to_string(),
        error: "connection refused: proxy offline".to_string(),
        ..QuotaInput::default()
    };
    store.record_quota_observation(&q_fail, base + 900).unwrap();
    store.record_quota_observation(&q_fail, base + 1200).unwrap();

    // 上游原生参数契约 days/provider/user（单窗口 step/since 查询仍由 core get_quota_history 提供并测试）
    let r = call(&app, Method::GET, "/v1/magpie/quotas/history?provider=openai&user=U1&days=1", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(r.status, StatusCode::OK, "body={}", r.body);
    assert_eq!(r.body["object"], "list");
    let data_arr = r.body["data"].as_array().unwrap();
    assert_eq!(data_arr.len(), 1);
    assert_eq!(data_arr[0]["user"], "u1", "user lowercased case-insensitively matched U1");
    assert_eq!(data_arr[0]["misses"].as_array().unwrap().len(), 1);
    assert_eq!(data_arr[0]["lines"][0]["points"].as_array().unwrap().len(), 1, "only 1 real live point in points");
    let series = data_arr[0]["lines"][0]["series"].as_array().unwrap();
    let cache_cnt = series.iter().filter(|s| s["source"] == "cache").count();
    assert!(cache_cnt > 0, "offline gap must emit cache samples");
    for s in series.iter().filter(|s| s["source"] == "cache") {
        assert!(s["reason"].as_str().unwrap().contains("proxy offline"));
    }

    // 上游空参数返回 200 object=list（days 缺省为 45d，provider/user 为可选过滤），未匹配 provider 返回空 data
    let r_empty = call(&app, Method::GET, "/v1/magpie/quotas/history", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(r_empty.status, StatusCode::OK);
    assert_eq!(r_empty.body["object"], "list");
    let r_none = call(&app, Method::GET, "/v1/magpie/quotas/history?provider=no-such-provider-xyz&days=1", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(r_none.status, StatusCode::OK);
    assert_eq!(r_none.body["data"].as_array().unwrap().len(), 0);
}

fn valid_rec(rid: &str) -> Value {
    json!({
        "t": chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        "agent": "external-client",
        "provider": "openai",
        "model": "gpt-5",
        "status": 200,
        "rid": rid,
        "in": 1200,
        "out": 300,
        "cost": 0.05
    })
}

#[tokio::test]
async fn post_ingest_http_accept_dedup_atomicity_415_and_3mib_body() {
    let (_g, _s, _store, app) = setup("ingest");
    let rid1 = format!("rid-{}", uuid::Uuid::new_v4().simple());

    let r1 = call(&app, Method::POST, "/v1/magpie/usage/requests", loopback_peer(), None, Some("application/json"), Some(valid_rec(&rid1).to_string().into_bytes()), &[]).await;
    assert_eq!(r1.status, StatusCode::OK, "body={}", r1.body);
    assert_eq!(r1.body["accepted"], 1);
    assert_eq!(r1.body["records"][0]["status"], "accepted");

    // 再读 via=reported 能看到该行
    let q = call(&app, Method::GET, "/v1/magpie/usage/requests?via=reported&period=all", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(q.status, StatusCode::OK);
    assert_eq!(q.body["total"], 1);
    assert_eq!(q.body["rows"][0]["original_ids"]["request_id"], rid1);

    // 重发同 rid → skipped 幂等
    let r_dup = call(&app, Method::POST, "/v1/magpie/usage/requests", loopback_peer(), None, Some("application/json"), Some(valid_rec(&rid1).to_string().into_bytes()), &[]).await;
    assert_eq!(r_dup.body["accepted"], 0);
    assert_eq!(r_dup.body["skipped"], 1);

    // 批次里第 1 个好、第 2 个坏 → 整批 400，第 1 个也不落库
    let rid_good = format!("rid-good-{}", uuid::Uuid::new_v4().simple());
    let mut bad = valid_rec("bad-one");
    bad["status"] = json!(99);
    let batch = json!([valid_rec(&rid_good), bad]).to_string().into_bytes();
    let r_bad = call(&app, Method::POST, "/v1/magpie/usage/requests", loopback_peer(), None, Some("application/json"), Some(batch), &[]).await;
    assert_eq!(r_bad.status, StatusCode::BAD_REQUEST);
    assert_eq!(r_bad.body["error"]["index"], 1);
    assert_eq!(r_bad.body["error"]["param"], "status");

    // 415 非 JSON Content-Type
    let r_415 = call(&app, Method::POST, "/v1/magpie/usage/requests", loopback_peer(), None, Some("text/plain"), Some(b"{}".to_vec()), &[]).await;
    assert_eq!(r_415.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(r_415.body["error"]["type"], "api_error");

    // 3 MiB 有效 JSON body（超过 axum 默认 2 MiB body limit，但低于上游 32 MiB）必须被正常读入并返回 200（err 截断到 4096 字节）
    let mut big_rec = valid_rec(&format!("big-{}", uuid::Uuid::new_v4().simple()));
    big_rec["err"] = json!("x".repeat(3 * 1024 * 1024));
    let big_bytes = big_rec.to_string().into_bytes();
    assert!(big_bytes.len() > 3 * 1024 * 1024);
    let r_big = call(&app, Method::POST, "/v1/magpie/usage/requests", loopback_peer(), None, Some("application/json"), Some(big_bytes), &[]).await;
    assert_eq!(r_big.status, StatusCode::OK, "3 MiB body must not hit axum's default 2 MiB limit: {}", r_big.body);
    assert_eq!(r_big.body["accepted"], 1);
}

#[tokio::test]
async fn post_ingest_csrf_origin_and_browser_without_key_guards() {
    let (_g, _s, _store, app) = setup("csrf");
    let body = valid_rec(&format!("csrf-{}", uuid::Uuid::new_v4().simple())).to_string().into_bytes();

    // 1. Sec-Fetch-Site: cross-site → 403（在 core 之前就被跨站守卫拦下，返回明确 CSRF 文案）
    let r_cross = call(&app, Method::POST, "/v1/magpie/usage/requests", loopback_peer(), None, Some("application/json"), Some(body.clone()), &[("sec-fetch-site", "cross-site")]).await;
    assert_eq!(r_cross.status, StatusCode::FORBIDDEN);
    assert!(r_cross.body["error"]["message"].as_str().unwrap().contains("cross-site"));

    // 2. Origin 与 Host authority 不一致 → 403 cross-origin
    let r_origin = call(&app, Method::POST, "/v1/magpie/usage/requests", loopback_peer(), None, Some("application/json"), Some(body.clone()), &[("origin", "http://evil.example.com")]).await;
    assert_eq!(r_origin.status, StatusCode::FORBIDDEN);
    assert!(r_origin.body["error"]["message"].as_str().unwrap().contains("cross-origin"));

    // 3. 同源浏览器（无网关 Key）→ 被上游 from_browser 规则拒绝（403 浏览器须带网关 Key 文案）
    let r_b_only = call(&app, Method::POST, "/v1/magpie/usage/requests", loopback_peer(), None, Some("application/json"), Some(body.clone()), &[("origin", "http://127.0.0.1:57891")]).await;
    assert_eq!(r_b_only.status, StatusCode::FORBIDDEN, "body={}", r_b_only.body);

    // 4. 同源浏览器但携带有效网关 Key → 200 放行（上游显式允许带 Key 的浏览器上报）
    // 注意：绝不能在本函数内二次调用 setup()——HomeEnvGuard 生命周期内持有非重入 ENV_LOCK，嵌套会自死锁！
    let (_g2, state2, store2, app2) = (_g, _s, _store, app);
    let (_rec, plain) = state2.keys.create("web-key".to_string(), Region::Cn);
    let r_b_key = call(&app2, Method::POST, "/v1/magpie/usage/requests", loopback_peer(), Some(&plain), Some("application/json"), Some(body), &[("origin", "http://127.0.0.1:57891")]).await;
    assert_eq!(r_b_key.status, StatusCode::OK, "body={}", r_b_key.body);
    assert_eq!(r_b_key.body["accepted"], 1);
    assert!(store2.ledger_row_count().unwrap() == 1);
}

#[tokio::test]
async fn real_gateway_held_keys_get_403_on_summary_and_own_rows_only_on_requests() {
    let (_g, state, store, app) = setup("held-key");
    // key A：不限预算普通 Key（非受限）；之后改为带预算 Key
    let (rec_a, plain_a) = state.keys.create("key-a".to_string(), Region::Cn);
    // key B：Selected 账号范围受限 Key
    let (rec_b, plain_b) = state.keys.create("key-b".to_string(), Region::Cn);
    let mut pb = rec_b.policy();
    pb.scope_mode = ScopeMode::Selected;
    pb.scope_accounts = vec!["acct-only-1".to_string()];
    state.keys.update_policy(&rec_b.id, pb).unwrap();

    // 未受限普通主 Key 可读 summary
    let r_free = call(&app, Method::GET, "/v1/magpie/usage?period=all", loopback_peer(), Some(&plain_a), None, None, &[]).await;
    assert_eq!(r_free.status, StatusCode::OK);

    // 把 A 改成带日美元预算 → summary 403 gateway_key_held（错误体无 param 键）
    let mut pa = rec_a.policy();
    pa.budget_usd_daily = Some(10.0);
    state.keys.update_policy(&rec_a.id, pa).unwrap();

    store.record_gateway_row(&gw_row("row-a1", &rec_a.id, 2.0, 5), now_ms()).unwrap();
    store.record_gateway_row(&gw_row("row-b1", &rec_b.id, 9.0, 5), now_ms()).unwrap();

    for bearer in [&plain_a, &plain_b] {
        let s = call(&app, Method::GET, "/v1/magpie/usage?period=all", loopback_peer(), Some(bearer), None, None, &[]).await;
        assert_eq!(s.status, StatusCode::FORBIDDEN);
        assert_eq!(s.body["error"]["code"], "gateway_key_held");
        assert_eq!(s.body["error"]["type"], "permission_error");
        assert!(s.body["error"].get("param").is_none());
    }

    // requests 对受限 Key 只给自身行（A 传 callerKey=B 也无效）
    let qa = call(&app, Method::GET, &format!("/v1/magpie/usage/requests?period=all&callerKey={}", rec_b.id), loopback_peer(), Some(&plain_a), None, None, &[]).await;
    assert_eq!(qa.status, StatusCode::OK);
    assert_eq!(qa.body["total"], 1);
    assert_eq!(qa.body["rows"][0]["id"], "row-a1");
    assert_eq!(qa.body["rows"][0]["callerKeyId"], rec_a.id);

    let qb = call(&app, Method::GET, "/v1/magpie/usage/requests?period=all", loopback_peer(), Some(&plain_b), None, None, &[]).await;
    assert_eq!(qb.body["total"], 1);
    assert_eq!(qb.body["rows"][0]["id"], "row-b1");
}

#[tokio::test]
async fn non_loopback_peer_401_without_key_and_200_with_valid_key_over_http() {
    let (_g, state, _store, app) = setup("non-local");
    let lan_peer: Option<SocketAddr> = Some("192.168.1.50:50001".parse().unwrap());
    let (_rec, plain) = state.keys.create("lan-key".to_string(), Region::Cn);

    // 非本机不带 Key → 401 authentication_error（不是 403）
    for path in ["/v1/magpie/usage?period=all", "/v1/magpie/usage/requests?period=all", "/v1/magpie/quotas/history?provider=x&user=y&window=5h"] {
        let r = call(&app, Method::GET, path, lan_peer, None, None, None, &[]).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{path} body={}", r.body);
        assert_eq!(r.body["error"]["type"], "authentication_error");
    }

    // 非本机带有效 Key（且非受限）→ 200 共享放行
    let r_ok = call(&app, Method::GET, "/v1/magpie/usage?period=all", lan_peer, Some(&plain), None, None, &[]).await;
    assert_eq!(r_ok.status, StatusCode::OK, "body={}", r_ok.body);

    // caller_from_parts：网关绑 0.0.0.0 且开 allow_non_loopback 时，peer=None 不能默认当本机
    let mut cfg = GatewayConfig::default();
    cfg.bind_addr = "0.0.0.0".to_string();
    cfg.allow_non_loopback = true;
    {
        let mut w = state.config.try_write().unwrap();
        *w = cfg;
    }
    let err = caller_from_parts(&state, None, &axum::http::HeaderMap::new()).unwrap_err();
    assert_eq!(err.status, 401, "unknown peer on LAN-bound gateway must fail closed");
}

#[tokio::test]
async fn child_key_with_models_and_budget_policy_is_held_over_http() {
    let (_g, state, store, app) = setup("child-held");
    let (parent_rec, _parent_plain) = state.keys.create("parent".to_string(), Region::Cn);
    let now = chrono::Utc::now().timestamp();
    let policy = EffectiveChildPolicy {
        models: Some(vec!["model-only-a".to_string()]),
        scopes: None,
        namespaces: None,
        accounts: None,
        account_groups: Vec::new(),
        account_exclusions: Vec::new(),
        quota_limit: None,
        budget_usd_daily: None,
        budget_usd_monthly: None,
        read_only: false,
        ttl_secs: 3600,
        expires_at_unix: now + 3600,
        depth: 1,
    };
    let ledger = ChildKeyLedger::new(portal_root_dir());
    let (_child_rec, child_plain) = ledger.mint(&parent_rec.id, "child-only-model", policy, now).unwrap();

    // 子 Key 只有模型白名单（无预算）→ restricted=true → summary 仍拒绝并指向 requests
    let s = call(&app, Method::GET, "/v1/magpie/usage?period=all", loopback_peer(), Some(&child_plain), None, None, &[]).await;
    assert_eq!(s.status, StatusCode::FORBIDDEN, "body={}", s.body);
    assert_eq!(s.body["error"]["code"], "gateway_key_held");

    // 该子 Key 自身的网关行可以经 requests 查到
    let child_key_id = format!("child-key:{}", _child_rec.id);
    store.record_gateway_row(&gw_row("c-row-1", &child_key_id, 1.5, 3), now_ms()).unwrap();
    let r = call(&app, Method::GET, "/v1/magpie/usage/requests?period=all", loopback_peer(), Some(&child_plain), None, None, &[]).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["total"], 1);
    assert_eq!(r.body["rows"][0]["id"], "c-row-1");
}

#[tokio::test]
async fn production_main_router_mounts_all_four_routes_and_keeps_llm_routes_intact() {
    // 直接走 `crate::router(state)` 生产入口（shared_ledger_store OnceLock 全局共享，故用唯一 rid / 结构性断言防测试顺序干扰）
    let _g = crate::test_env::HomeEnvGuard::set(iso("prod-main-router"));
    let state = GatewayState::new(GatewayConfig::default());
    let app = crate::router(state);

    // 参数契约验证（与库里已有多少行无关）
    let s1 = call(&app, Method::GET, "/v1/magpie/usage?limit=1", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(s1.status, StatusCode::BAD_REQUEST, "production mounted /v1/magpie/usage must be reachable (not 404), body={}", s1.body);
    assert_eq!(s1.body["error"]["param"], "limit");

    let s2 = call(&app, Method::GET, "/v1/magpie/usage?period=1d", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(s2.status, StatusCode::BAD_REQUEST);
    assert_eq!(s2.body["error"]["param"], "period");

    // 真实上报一条唯一 rid → 200，再经 GET 查到（验证 GET 与 POST 同路径双方法都挂上且读写同库）
    let uniq = format!("prod-{}", uuid::Uuid::new_v4().simple());
    let mut mrec = valid_rec(&uniq);
    mrec["model"] = json!(uniq.clone());
    let p = call(&app, Method::POST, "/v1/magpie/usage/requests", loopback_peer(), None, Some("application/json; charset=utf-8"), Some(mrec.to_string().into_bytes()), &[]).await;
    assert_eq!(p.status, StatusCode::OK, "body={}", p.body);
    assert_eq!(p.body["accepted"], 1);

    let g = call(&app, Method::GET, &format!("/v1/magpie/usage/requests?via=reported&period=all&model={uniq}"), loopback_peer(), None, None, None, &[]).await;
    assert_eq!(g.status, StatusCode::OK);
    assert_eq!(g.body["total"], 1, "model=<unique> finds the exact row just reported: {}", g.body);
    assert_eq!(g.body["rows"][0]["original_ids"]["request_id"], uniq);

    // 配额历史路由已挂（上游契约：空 query 返回 200 object=list 而非 404）
    let h = call(&app, Method::GET, "/v1/magpie/quotas/history", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(h.status, StatusCode::OK, "body={}", h.body);
    assert_eq!(h.body["object"], "list");

    // 健康检查与主转发路由不受影响
    let health = call(&app, Method::GET, "/health", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(health.status, StatusCode::OK);

    // 未登记路径仍 404（router() 未设置危险 fallback）
    let nf = call(&app, Method::GET, "/v1/magpie/nonexistent-route-xyz", loopback_peer(), None, None, None, &[]).await;
    assert_eq!(nf.status, StatusCode::NOT_FOUND);
}
