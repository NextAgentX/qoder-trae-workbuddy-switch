//! 主 Agent Wave 2 宿主链路集成测试（全部真打 `router(state)` 或调 `routes::authenticate`）：
//! - 子 Key 在主 LLM 鉴权链 `/v1/models` / `/v1/chat/completions` / `/v1/messages` / `/v1/responses` 生效；
//! - 配额/预算/账号白名单与 `!` 排除映射到 `KeyPolicy` 可被中继执行；
//! - 吊销子 Key 即时失效、父 Key 吊销级联失效、过期子 Key 拒绝；
//! - 只读子 Key 禁推理、模型白名单外模型 403 拒绝；
//! - 真实 `CatalogProvider` 替换 503、`fusion_auth_diag`/`fusion_deeplink` 工具端点鉴权与零明文泄漏。

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use serde_json::{json, Value};
use tower::ServiceExt;

use super::{router, GatewayConfig, GatewayState};
use crate::apikey::{policy_allows, QuotaMode, ScopeMode};
use crate::fusion_child_key_auth::portal_root_dir;
use crate::fusion_key_portal::child_keys::ChildKeyLedger;
use crate::fusion_key_portal::policy_guard::EffectiveChildPolicy;
use buddy_switch_core::modules::region::Region;

fn make_policy(models: Option<Vec<&str>>, read_only: bool, expires_at_unix: i64, now: i64) -> EffectiveChildPolicy {
    EffectiveChildPolicy {
        models: models.map(|v| v.into_iter().map(str::to_string).collect()),
        scopes: None,
        namespaces: None,
        accounts: Some(vec!["acct-1".to_string()]),
        account_groups: Vec::new(),
        account_exclusions: vec!["acct-2".to_string()],
        quota_limit: Some(500_000),
        budget_usd_daily: Some(2.5),
        budget_usd_monthly: Some(50.0),
        read_only,
        ttl_secs: (expires_at_unix - now).max(60),
        expires_at_unix,
        depth: 1,
    }
}

async fn req(
    app: &axum::Router,
    method: Method,
    uri: &str,
    bearer: Option<&str>,
    body: Option<Value>,
    extra: &[(&str, &str)],
) -> (StatusCode, String) {
    let mut b = Request::builder().method(method).uri(uri).header(header::HOST, "127.0.0.1:57892");
    if let Some(k) = bearer {
        b = b.header(header::AUTHORIZATION, format!("Bearer {k}"));
    }
    for (hk, hv) in extra {
        b = b.header(*hk, *hv);
    }
    let r = match body {
        Some(v) => b.header(header::CONTENT_TYPE, "application/json").body(Body::from(v.to_string())).unwrap(),
        None => b.body(Body::empty()).unwrap(),
    };
    let resp = app.clone().oneshot(r).await.unwrap();
    let st = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 4 * 1024 * 1024).await.unwrap();
    (st, String::from_utf8_lossy(&bytes).into_owned())
}

fn iso(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("wbs-fusion-host-{}-{}", tag, uuid::Uuid::new_v4().simple()))
}

#[tokio::test]
async fn fusion_host_child_key_authenticates_models_and_enforces_inference_policy() {
    let _guard = crate::test_env::HomeEnvGuard::set(iso("policy"));
    let state = GatewayState::new(GatewayConfig::default());
    let (p_rec, p_plain) = state.keys.create("parent-main".to_string(), Region::Cn);
    assert_eq!(state.keys.verify(&p_plain).map(|r| r.id), Some(p_rec.id.clone()), "主 Key 台账自检");

    let now = chrono::Utc::now().timestamp();
    let ledger = ChildKeyLedger::new(portal_root_dir());
    let (c_rec, c_plain) = ledger
        .mint(&p_rec.id, "child-code", make_policy(Some(vec!["allowed-model-x"]), false, now + 3600, now), now)
        .unwrap();

    // 1. 直接调 routes::authenticate 验证 KeyPolicy 映射（配额/预算/账号白名单与 ! 排除）
    let mut hm = axum::http::HeaderMap::new();
    hm.insert(header::AUTHORIZATION, format!("Bearer {c_plain}").parse().unwrap());
    let auth_rec = crate::routes::authenticate(&state, &hm).expect("有效子 Key 必须通过主 authenticate");
    assert_eq!(auth_rec.id, format!("child-key:{}", c_rec.id));
    assert_eq!(auth_rec.region, Region::Cn);
    let kp = auth_rec.policy();
    assert_eq!(kp.quota_mode, QuotaMode::Limited);
    assert_eq!(kp.quota_limit, 500_000);
    assert_eq!(kp.budget_usd_daily, Some(2.5));
    assert_eq!(kp.budget_usd_monthly, Some(50.0));
    assert_eq!(kp.scope_mode, ScopeMode::Selected);
    assert!(policy_allows(&kp, "acct-1", None), "白名单内账号 acct-1 应允许");
    assert!(!policy_allows(&kp, "acct-2", None), "account_exclusions 中的 acct-2 应被拒绝");

    let app = router(state.clone());

    // 2. `/v1/models` 主 Key 与子 Key 均应 200
    let (s_main, _) = req(&app, Method::GET, "/v1/models", Some(&p_plain), None, &[]).await;
    assert_eq!(s_main, StatusCode::OK);
    let (s_child, b_child) = req(&app, Method::GET, "/v1/models", Some(&c_plain), None, &[]).await;
    assert_eq!(s_child, StatusCode::OK, "子 Key 访问 /v1/models 必须 200：{b_child}");

    // 3. 推理模型白名单外 → 403 child_key_model_forbidden（三个推理端点都测）
    for (path, body) in [
        ("/v1/chat/completions", json!({"model":"evil-model-z","messages":[]})),
        ("/v1/messages", json!({"model":"evil-model-z","messages":[]})),
        ("/v1/responses", json!({"model":"evil-model-z","input":"hi"})),
    ] {
        let (st, b) = req(&app, Method::POST, path, Some(&c_plain), Some(body), &[]).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "{path} 模型白名单外必须 403：{b}");
        assert!(b.contains("child_key_model_forbidden"), "{path} 拒绝码不对：{b}");
    }

    // 4. 模型白名单内推理请求必须**通过子 Key 鉴权门**（区别于“API Key 无效或已吊销”的鉴权 401）
    for (path, body) in [
        ("/v1/chat/completions", json!({"model":"allowed-model-x","messages":[]})),
        ("/v1/messages", json!({"model":"allowed-model-x","messages":[]})),
        ("/v1/responses", json!({"model":"allowed-model-x","input":"hi"})),
    ] {
        let (st, b) = req(&app, Method::POST, path, Some(&c_plain), Some(body), &[]).await;
        assert!(
            !(st == StatusCode::UNAUTHORIZED && b.contains("API Key 无效或已吊销")) && st != StatusCode::FORBIDDEN,
            "{path} 合法子 Key 在允许模型上不应被网关鉴权拒绝：status={st} body={b}"
        );
    }

    // 5. 伪造 sk-bs- 前缀子 Key 仍必须 401
    let (s_fake, b_fake) = req(&app, Method::GET, "/v1/models", Some("sk-bs-0000deadbeef"), None, &[]).await;
    assert_eq!(s_fake, StatusCode::UNAUTHORIZED);
    assert!(b_fake.contains("API Key 无效或已吊销"));
}

#[tokio::test]
async fn fusion_host_child_key_revocation_expiry_and_parent_cascade_live() {
    let _guard = crate::test_env::HomeEnvGuard::set(iso("revoke"));
    let state = GatewayState::new(GatewayConfig::default());
    let (p_rec, _p_plain) = state.keys.create("p1".to_string(), Region::Cn);
    let (_p2, p2_plain) = state.keys.create("p2".to_string(), Region::Cn);
    let now = chrono::Utc::now().timestamp();
    let ledger = ChildKeyLedger::new(portal_root_dir());

    let (c_a, a_plain) = ledger.mint(&p_rec.id, "ca", make_policy(None, false, now + 3600, now), now).unwrap();
    let (_c_b, b_plain) = ledger.mint(&p_rec.id, "cb", make_policy(None, false, now + 3600, now), now).unwrap();
    let app = router(state.clone());

    assert_eq!(req(&app, Method::GET, "/v1/models", Some(&a_plain), None, &[]).await.0, StatusCode::OK);
    assert_eq!(req(&app, Method::GET, "/v1/models", Some(&b_plain), None, &[]).await.0, StatusCode::OK);

    // 子 Key 吊销即刻对主 `/v1/models` 生效
    ledger.revoke(&c_a.id, &p_rec.id, now).unwrap();
    assert_eq!(
        req(&app, Method::GET, "/v1/models", Some(&a_plain), None, &[]).await.0,
        StatusCode::UNAUTHORIZED,
        "吊销子 Key 后必须立即 401"
    );
    assert_eq!(req(&app, Method::GET, "/v1/models", Some(&b_plain), None, &[]).await.0, StatusCode::OK);

    // 父 Key 吊销 → 未吊销的子 Key B 也必须立即 401（级联双保险），而不相关的 p2 主 Key 不受影响
    state.keys.revoke(&p_rec.id).unwrap();
    assert_eq!(
        req(&app, Method::GET, "/v1/models", Some(&b_plain), None, &[]).await.0,
        StatusCode::UNAUTHORIZED,
        "父 Key 吊销后子 Key 必须同步失效"
    );
    assert_eq!(req(&app, Method::GET, "/v1/models", Some(&p2_plain), None, &[]).await.0, StatusCode::OK);

    // 过期子 Key（mint 时以过去时钟 mint 避免 mint 参数拒绝，但相对当前真实时间已过期）
    let (p3, _p3_plain) = state.keys.create("p3".to_string(), Region::Cn);
    let past = now - 7200;
    let (_c_exp, exp_plain) = ledger.mint(&p3.id, "exp", make_policy(None, false, past + 1800, past), past).unwrap();
    assert_eq!(
        req(&app, Method::GET, "/v1/models", Some(&exp_plain), None, &[]).await.0,
        StatusCode::UNAUTHORIZED,
        "已过期子 Key 必须 401"
    );
}

#[tokio::test]
async fn fusion_host_read_only_child_key_cannot_call_inference() {
    let _guard = crate::test_env::HomeEnvGuard::set(iso("ro"));
    let state = GatewayState::new(GatewayConfig::default());
    let (p_rec, _p_plain) = state.keys.create("pro".to_string(), Region::Cn);
    let now = chrono::Utc::now().timestamp();
    let ledger = ChildKeyLedger::new(portal_root_dir());
    let (_c, ro_plain) = ledger.mint(&p_rec.id, "ro", make_policy(None, true, now + 3600, now), now).unwrap();
    let app = router(state.clone());

    assert_eq!(req(&app, Method::GET, "/v1/models", Some(&ro_plain), None, &[]).await.0, StatusCode::OK);
    for (path, body) in [
        ("/v1/chat/completions", json!({"model":"m","messages":[]})),
        ("/v1/messages", json!({"model":"m","messages":[]})),
        ("/v1/responses", json!({"model":"m","input":"x"})),
    ] {
        let (st, b) = req(&app, Method::POST, path, Some(&ro_plain), Some(body), &[]).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "只读子 Key 禁止 {path}：{b}");
        assert!(b.contains("child_key_read_only"), "错误码不符：{b}");
    }
}

#[tokio::test]
async fn fusion_host_real_catalog_and_admin_tools_auth_and_zero_secret_leak() {
    let _guard = crate::test_env::HomeEnvGuard::set(iso("tools"));
    let state = GatewayState::new(GatewayConfig::default());
    let (p_rec, p_plain) = state.keys.create("admin".to_string(), Region::Cn);
    let now = chrono::Utc::now().timestamp();
    let ledger = ChildKeyLedger::new(portal_root_dir());
    let (_c, child_plain) = ledger.mint(&p_rec.id, "ck", make_policy(None, false, now + 3600, now), now).unwrap();
    let app = router(state.clone());

    // 1. 真实 CatalogProvider：无 Origin 本地请求返回 200 + models 数组；恶意 Origin 仍 403
    let (s_cat, b_cat) = req(&app, Method::GET, "/v1/codex/models", None, None, &[]).await;
    assert_eq!(s_cat, StatusCode::OK, "codex/models 应 200：{b_cat}");
    let vc: Value = serde_json::from_str(&b_cat).unwrap();
    assert!(vc.get("models").unwrap().is_array());
    let (s_evil, _) = req(&app, Method::GET, "/v1/codex/models", None, None, &[("Origin", "https://evil.example")]).await;
    assert_eq!(s_evil, StatusCode::FORBIDDEN);

    // 2. 本地管理工具：无 Key 401、子 Key 401（只有主 Key 可用）
    assert_eq!(
        req(&app, Method::POST, "/v1/magpie/tools/secret-scan", None, Some(json!({"text":"x"})), &[]).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        req(&app, Method::POST, "/v1/magpie/tools/secret-scan", Some(&child_plain), Some(json!({"text":"x"})), &[]).await.0,
        StatusCode::UNAUTHORIZED,
        "子 Key 不得调用安全工具管理端点"
    );

    // 3. 深链解析预览：返回脱敏 masked_secret，原始密钥在响应里零出现
    let raw_key = "sk-ant-api03-TESTSECRET1234567890ABCDEFGHIJKLMNOPQRSTUVWXYZ99";
    let link = format!("magpie://provider?preset=deepseek&name=TestProvider&key={raw_key}");
    let (s_dl, b_dl) = req(
        &app,
        Method::POST,
        "/v1/magpie/tools/parse-deeplink",
        Some(&p_plain),
        Some(json!({"url": link})),
        &[],
    )
    .await;
    assert_eq!(s_dl, StatusCode::OK, "合法 magpie 深链解析应 200：{b_dl}");
    assert!(!b_dl.contains(raw_key), "深链预览响应泄露了明文密钥：{b_dl}");
    let v_dl: Value = serde_json::from_str(&b_dl).unwrap();
    assert_eq!(v_dl.get("ok").and_then(Value::as_bool), Some(true));

    let (s_bad_dl, _) = req(
        &app,
        Method::POST,
        "/v1/magpie/tools/parse-deeplink",
        Some(&p_plain),
        Some(json!({"url": "javascript:alert(1)"})),
        &[],
    )
    .await;
    assert_eq!(s_bad_dl, StatusCode::BAD_REQUEST, "非法 scheme 深链必须 400");

    // 4. 密钥扫描端点：真实扫描出密钥，响应与脱敏文本中零明文残留
    let text_in = format!("Authorization: Bearer {raw_key}\nconfig.api_key = \"{raw_key}\"\nnormal_text = 123\n");
    let (s_sc, b_sc) = req(
        &app,
        Method::POST,
        "/v1/magpie/tools/secret-scan",
        Some(&p_plain),
        Some(json!({"text": text_in})),
        &[],
    )
    .await;
    assert_eq!(s_sc, StatusCode::OK, "密钥扫描应 200：{b_sc}");
    assert!(!b_sc.contains(raw_key), "密钥扫描响应泄露了原始密钥：{b_sc}");
    let v_sc: Value = serde_json::from_str(&b_sc).unwrap();
    assert!(v_sc.get("finding_count").and_then(Value::as_u64).unwrap_or(0) >= 1, "至少应检出 1 处密钥泄漏：{b_sc}");
    let redacted = v_sc.get("redacted_text").and_then(Value::as_str).unwrap_or("");
    assert!(!redacted.contains(raw_key), "redacted_text 中仍残留明文密钥");
}
