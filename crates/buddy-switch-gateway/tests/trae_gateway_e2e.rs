// 测试串行锁（`guard()` / `ENV_LOCK`）会被**故意**持有到用例结束：它防的是多个用例
// 同时改同一个进程级状态（环境变量 / 全局配置）。`#[tokio::test]` 默认 current-thread，
// 不存在「持锁跨线程唤醒」的风险；clippy::await_holding_lock 在这里是误报。
#![allow(clippy::await_holding_lock)]
//! Trae 网关**端到端**测试：真实 HTTP 出站 + 真实路由 + 真实 SSE 转换。
//!
//! # 为什么必须有这一层
//!
//! 网关里有三块逻辑，单测覆盖不到、编译也不会报：
//!
//! 1. **鉴权中间件是否真的挂在路由上**——`bearer_auth` 单测全绿，但若 `router()`
//!    忘了挂 layer，端口一开就是**任何人可白嫖额度**。这类「零护栏接线」只能端到端发现。
//! 2. **换号重试是否真的换**——`pool.pick` 的单测证明「能给下一个账号」，
//!    但证明不了 `stream_chat` / `aggregate_chat` 的循环真的会在失败后再挑一次。
//! 3. **SOLO SSE → OpenAI SSE 的转换在真实 HTTP 流下是否成立**——解析器单测喂的是
//!    构造好的分片，而真实 `reqwest` 响应体的分片边界不由我们决定。
//!
//! 本机没有真实 Trae 账号（`~/.buddy-switch/trae/checkin_accounts.json` 不存在），
//! 无法联调真实上游。因此这里用**本地 mock 上游**顶替：出站地址经
//! [`buddy_switch_gateway::trae::TraeGatewayState::upstream`] 覆盖到 `127.0.0.1`，
//! 其余链路（选号 / 冷却写回 / 请求体改写 / 响应转换）全部走生产代码。
//!
//! # 环境隔离
//!
//! 与 `body_limit.rs` 同一套路：`BUDDY_SWITCH_HOME` 指向已存在的临时目录，
//! 同进程内用一把互斥锁串行化（env 是进程级全局状态）。

use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::Response;
use axum::routing::post;
use tower::ServiceExt;

use buddy_switch_core::modules::trae::variant::TraeVariant;
use buddy_switch_gateway::trae::apikey::TraeApiKeyStore;
use buddy_switch_gateway::trae::{
    ensure_api_key, router, status_view, TraeGatewayConfig, TraeGatewayState,
};

/// 串行化所有触碰 `BUDDY_SWITCH_HOME` 的用例。
static ENV_LOCK: Mutex<()> = Mutex::new(());

/// 容忍锁中毒：某个用例断言失败并持锁 panic 后，其余用例仍应各自报告真实结果，
/// 而不是在取锁处集体失败（"一处失败、满屏失败"会掩盖真正的缺陷）。
fn guard() -> std::sync::MutexGuard<'static, ()> {
    ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 把 `BUDDY_SWITCH_HOME` 指向一个已存在的临时目录，并写入一份账号库。
///
/// 注意层级：`BUDDY_SWITCH_HOME` 是**主目录**，store 在其下的 `.buddy-switch/`，
/// 因此 Trae 数据落在 `<home>/.buddy-switch/trae/`。少写一层 `.buddy-switch`
/// 会静默地读到空账号库（症状是每个请求都 503「无可用账号」）。
fn isolated_home(tag: &str, accounts: &[(&str, &str)]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "trae-gw-e2e-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let trae_dir = dir.join(".buddy-switch").join("trae");
    std::fs::create_dir_all(&trae_dir).expect("创建隔离目录");
    std::env::set_var("BUDDY_SWITCH_HOME", &dir);
    write_accounts_for(&dir, TraeVariant::default(), accounts);
    dir
}

/// 往隔离 home 写入**指定变体**的账号库（默认变体沿用无后缀的旧文件名）。
///
/// 用于验证「池按变体分家」：Trae CN 的账号写进 `checkin_accounts.trae_cn.json`，
/// 与 Work 的 `checkin_accounts.json` 各自独立。
fn write_accounts_for(home: &std::path::Path, variant: TraeVariant, accounts: &[(&str, &str)]) {
    // ⚠️ 账号库自 2026-09-21 起按**区域**分家：国内两个产品线（`TraeWork`/`Trae`）
    // **共用** `checkin_accounts.json`，国际版用 `checkin_accounts.global.json`。
    //
    // 这里必须写**区域文件**。曾经按变体名拼 `checkin_accounts.trae_cn.json` ——
    // 那是分家前的命名，翻转后已无人读取，于是池读不到账号、请求一律 503
    // （症状看起来像「网关坏了」，实则种子写错了地方）。
    use buddy_switch_core::modules::trae::region::TraeRegion;
    let name = match variant.region() {
        TraeRegion::Cn => "checkin_accounts.json".to_string(),
        TraeRegion::Global => "checkin_accounts.global.json".to_string(),
    };
    let file = home.join(".buddy-switch").join("trae").join(name);
    let list: Vec<serde_json::Value> = accounts
        .iter()
        .map(|(uid, jwt)| {
            serde_json::json!({ "name": format!("账号 {uid}"), "UserID": uid, "jwt": jwt })
        })
        .collect();
    let body = serde_json::json!({ "accounts": list });
    std::fs::write(file, serde_json::to_string_pretty(&body).unwrap()).expect("写入账号库");
}

/// 在隔离 home 里创建一把归属指定变体的 Key，返回一次性明文。
fn create_key(home: &std::path::Path, variant: TraeVariant) -> String {
    let store = TraeApiKeyStore::new(
        home.join(".buddy-switch")
            .join("trae")
            .join("api_gateway_keys.json"),
    );
    let (_record, plaintext) = store.create(format!("e2e {}", variant.as_str()), variant);
    plaintext
}

/// 收集 Trae 网关按天落盘目录下的全部 `.jsonl` 分片（按文件名排序）。
fn trae_daily_log_paths(home: &std::path::Path) -> Vec<std::path::PathBuf> {
    let dir = home
        .join(".buddy-switch")
        .join("trae")
        .join("api_gateway_logs");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut paths: Vec<std::path::PathBuf> = rd
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect();
    paths.sort();
    paths
}

/// 读取 Trae 网关请求日志并合并为 JSON 数组。
///
/// issue #321 P2 起日志按天 JSONL 落盘于 `trae/api_gateway_logs/YYYY-MM-DD[.N].jsonl`；
/// 同时兼容迁移前的旧单文件 `trae/api_gateway_logs.json`（JSON 数组）。
fn trae_gateway_log_entries(home: &std::path::Path) -> Vec<serde_json::Value> {
    let legacy = home
        .join(".buddy-switch")
        .join("trae")
        .join("api_gateway_logs.json");
    if let Ok(text) = std::fs::read_to_string(&legacy) {
        if let Ok(serde_json::Value::Array(entries)) =
            serde_json::from_str::<serde_json::Value>(&text)
        {
            return entries;
        }
    }
    let mut entries = Vec::new();
    for path in trae_daily_log_paths(home) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(line) {
                entries.push(value);
            }
        }
    }
    entries
}

/// 拼接全部 Trae 网关日志文本（供字符串包含断言）；兼容旧单文件。
fn trae_gateway_log_text(home: &std::path::Path) -> String {
    let legacy = home
        .join(".buddy-switch")
        .join("trae")
        .join("api_gateway_logs.json");
    if let Ok(text) = std::fs::read_to_string(&legacy) {
        return text;
    }
    let mut out = String::new();
    for path in trae_daily_log_paths(home) {
        if let Ok(text) = std::fs::read_to_string(&path) {
            out.push_str(&text);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    out
}

/// 读取冷却文件（用于断言错误是否被写回共享状态）。
fn cooldowns(home: &std::path::Path) -> serde_json::Value {
    let text = std::fs::read_to_string(
        home.join(".buddy-switch")
            .join("trae")
            .join("account_cooldowns.json"),
    )
    .unwrap_or_else(|_| "{}".into());
    serde_json::from_str(&text).unwrap_or(serde_json::json!({}))
}

// ---------------------------------------------------------------------------
// mock 上游
// ---------------------------------------------------------------------------

/// mock 上游的行为。
#[derive(Clone)]
enum Behavior {
    /// 正常返回一段 SOLO 事件流，正文回显 `x-ide-token`（便于断言"这次用的是哪个账号"）。
    Normal,
    /// 连接期直接 401，**响应体里没有**会话作废标记 ⇒ 浅冷却（可自愈）。
    Http401,
    /// 连接期直接 403（凭据/权限被拒）⇒ 与裸 401 同族归 AuthRejected（issue #347 回归）。
    Http403,
    /// 连接期直接 401，响应体带 `12153` ⇒ 真·会话作废（永久禁用）。
    Http401SessionDead,
    /// 连接期直接 429（限流）。
    Http429,
    /// 200 + 流内 `event:error`（套餐额度用尽）。
    StreamError,
    /// 200 + 流内 `event:error`（`4027` 工具定义不是 JSON Schema 的 `type: object`）。
    StreamBadRequest,
    /// 只对指定 jwt 返回 401，其余正常——用于验证换号重试。
    FailForJwt(String),
}

/// mock 上游处理器。
async fn mock_upstream(State(behavior): State<Behavior>, headers: HeaderMap) -> Response {
    let jwt = headers
        .get("x-ide-token")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();

    let plain = |status: StatusCode, text: &str| {
        Response::builder()
            .status(status)
            .header("content-type", "text/plain")
            .body(Body::from(text.to_string()))
            .expect("构造 mock 响应")
    };

    match behavior {
        Behavior::Http401 => plain(StatusCode::UNAUTHORIZED, "unauthorized"),
        Behavior::Http403 => plain(StatusCode::FORBIDDEN, "forbidden"),
        Behavior::Http401SessionDead => plain(
            StatusCode::UNAUTHORIZED,
            r#"{"code":12153,"message":"Offline user session not found"}"#,
        ),
        Behavior::Http429 => plain(StatusCode::TOO_MANY_REQUESTS, "rate limited"),
        Behavior::FailForJwt(target) if jwt == target => {
            plain(StatusCode::UNAUTHORIZED, "session dead")
        }
        Behavior::StreamError => {
            let body = "id:1\nevent:error\ndata:{\"code\":1005,\"message\":\"plan limit\"}\n\n";
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "text/event-stream")
                .body(Body::from(body.to_string()))
                .expect("构造 mock 响应")
        }
        Behavior::StreamBadRequest => {
            let body = "id:1\nevent:error\ndata:{\"code\":4027,\"message\":\"tool call failed: tools.0.function.parameters must be a JSON Schema of type object\"}\n\n";
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "text/event-stream")
                .body(Body::from(body.to_string()))
                .expect("构造 mock 响应")
        }
        _ => {
            // 真实上游的报文形状：`id:N` + `event:` + `data:`，事件之间空行分隔。
            // 正文回显 jwt，这样"最终用的是哪个账号"可以从响应内容直接断言。
            let body = format!(
                "id:1\nevent:output\ndata:{{\"response\":\"{jwt}\"}}\n\n\
                 id:2\nevent:token_usage\ndata:{{\"prompt_tokens\":11,\"completion_tokens\":22,\"total_tokens\":33}}\n\n\
                 id:3\nevent:done\ndata:{{\"finish_reason\":\"stop\"}}\n\n"
            );
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "text/event-stream")
                .body(Body::from(body))
                .expect("构造 mock 响应")
        }
    }
}

/// 启动 mock 上游，返回 `http://127.0.0.1:<port>`。
async fn spawn_mock(behavior: Behavior) -> String {
    let app = axum::Router::new()
        .route("/api/agent/v3/llm_utils_chat", post(mock_upstream))
        .with_state(behavior);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定 mock 上游");
    let addr = listener.local_addr().expect("取 mock 地址");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}")
}

/// Collect the actual Trae request bodies for Responses cache regression tests.
#[derive(Clone, Default)]
struct CacheProbe {
    requests: Arc<Mutex<Vec<serde_json::Value>>>,
}

async fn cache_probe_upstream(
    State(probe): State<CacheProbe>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let uid = headers
        .get("x-ide-token")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let payload: serde_json::Value =
        serde_json::from_slice(&body).expect("gateway upstream body should be JSON");
    let call = {
        let mut requests = probe.requests.lock().expect("lock probe records");
        requests.push(serde_json::json!({"uid": uid, "payload": payload}));
        requests.len()
    };
    // Simulate an upstream cache hit on the second identical request.
    let cached = if call == 2 { 180_000 } else { 0 };
    let body = format!(
        "id:0\nevent:metadata\ndata:{{\"prompt_cache_pool_record\":{{\"id\":\"synthetic-pool\"}}}}\n\n\
         id:1\nevent:output\ndata:{{\"response\":\"synthetic-ok\"}}\n\n\
         id:2\nevent:token_usage\ndata:{{\"prompt_tokens\":200000,\"completion_tokens\":2,\"total_tokens\":200002,\"prompt_cache_hit_tokens\":{cached}}}\n\n\
         id:3\nevent:done\ndata:{{\"finish_reason\":\"stop\"}}\n\n"
    );
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "text/event-stream")
        .body(Body::from(body))
        .expect("build cache probe response")
}

async fn spawn_cache_probe() -> (String, CacheProbe) {
    let probe = CacheProbe::default();
    let app = axum::Router::new()
        .route("/api/agent/v3/llm_utils_chat", post(cache_probe_upstream))
        .with_state(probe.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind cache probe mock upstream");
    let addr = listener.local_addr().expect("read mock address");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), probe)
}

/// 记录出站上游请求头（issue #347：对齐参考实现 agent-task 档的凭据/身份头）。
#[derive(Clone, Default)]
struct HeaderProbe {
    headers: Arc<Mutex<Vec<HeaderMap>>>,
}

async fn header_probe_upstream(
    State(probe): State<HeaderProbe>,
    headers: HeaderMap,
    _body: Bytes,
) -> Response {
    probe
        .headers
        .lock()
        .expect("lock probe headers")
        .push(headers);
    let body = "id:1\nevent:output\ndata:{\"response\":\"ok\"}\n\n\
               id:2\nevent:token_usage\ndata:{\"prompt_tokens\":11,\"completion_tokens\":22,\"total_tokens\":33}\n\n\
               id:3\nevent:done\ndata:{\"finish_reason\":\"stop\"}\n\n";
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "text/event-stream")
        .body(Body::from(body))
        .expect("build header probe response")
}

async fn spawn_header_probe() -> (String, HeaderProbe) {
    let probe = HeaderProbe::default();
    let app = axum::Router::new()
        .route("/api/agent/v3/llm_utils_chat", post(header_probe_upstream))
        .with_state(probe.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind header probe mock upstream");
    let addr = listener.local_addr().expect("read mock address");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), probe)
}

/// issue #347 第二轮：`llm_utils_chat` 被端点级拒绝（403 4011 `access_rejected [U002]`），
/// 同账号的 agent v3（`create_agent_task`）仍可用。
#[derive(Clone, Default)]
struct V3Probe {
    chat_hits: Arc<Mutex<usize>>,
    v3_hits: Arc<Mutex<usize>>,
    v3_requests: Arc<Mutex<Vec<(HeaderMap, serde_json::Value)>>>,
}

async fn v3_chat_rejected(State(probe): State<V3Probe>) -> Response {
    *probe.chat_hits.lock().expect("lock chat hits") += 1;
    Response::builder()
        .status(StatusCode::FORBIDDEN)
        .header("content-type", "application/json")
        .body(Body::from(
            r#"{"code":4011,"message":"access_rejected [U002]"}"#,
        ))
        .expect("build rejected response")
}

async fn v3_task_upstream(
    State(probe): State<V3Probe>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let get = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string()
    };
    let pin = get("x-request-pin");
    let at = get("x-requested-at");
    let raw = String::from_utf8_lossy(&body).to_string();
    let plain = buddy_switch_gateway::trae::agent_v3::unseal(&raw, &pin, &at)
        .expect("v3 请求体必须能用 X-Request-Pin / X-Requested-At 解封");
    let payload: serde_json::Value =
        serde_json::from_str(&plain).expect("v3 解封后应是 JSON 请求体");
    *probe.v3_hits.lock().expect("lock v3 hits") += 1;
    probe
        .v3_requests
        .lock()
        .expect("lock v3 requests")
        .push((headers, payload));
    let stream = "event: thought\ndata: {\"thought\":\"想一下\"}\n\n\
                  event: output\ndata: {\"response\":\"v3-hello\",\"reasoning_content\":\"step\"}\n\n\
                  event: token_usage\ndata: {\"usage\":{\"input_tokens\":5,\"output_tokens\":7}}\n\n\
                  event: turn_completion\ndata: {\"finish_reason\":\"end_turn\"}\n\n";
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "text/event-stream")
        .body(Body::from(stream))
        .expect("build v3 task response")
}

fn responses_request(key: &str, body: &serde_json::Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/v1/responses")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {key}"))
        .body(Body::from(body.to_string()))
        .expect("build Responses request")
}

// ---------------------------------------------------------------------------
// 请求构造与驱动
// ---------------------------------------------------------------------------

fn chat_request(key: Option<&str>, body: &str) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json");
    if let Some(key) = key {
        builder = builder.header("authorization", format!("Bearer {key}"));
    }
    builder
        .body(Body::from(body.to_string()))
        .expect("构造请求")
}

/// 组装「已指向 mock 上游」的网关状态，并创建一把默认归属（TraeWork）的 Key。
async fn gateway_for(behavior: Behavior) -> (TraeGatewayState, String) {
    let base = spawn_mock(behavior).await;
    let mut state = TraeGatewayState::new(TraeGatewayConfig::default());
    state.upstream = base;
    let key = ensure_api_key(&state.key_store)
        .expect("隔离 home 无 Key，ensure_api_key 应生成一把并返回明文");
    (state, key)
}

async fn body_text(response: Response) -> String {
    let bytes = axum::body::to_bytes(response.into_body(), 8 * 1024 * 1024)
        .await
        .expect("读取响应体");
    String::from_utf8_lossy(&bytes).to_string()
}

// ---------------------------------------------------------------------------
// 鉴权
// ---------------------------------------------------------------------------

#[tokio::test]
async fn health_paths_need_no_authorization() {
    let _guard = guard();
    let home = isolated_home("health", &[("uid-a", "jwt-a")]);
    let (state, _key) = gateway_for(Behavior::Normal).await;

    // canonical `/health` + 兼容别名 `/healthz`：两者都必须免鉴权且 200。
    for path in buddy_switch_gateway::HEALTH_PATHS {
        let response = router(state.clone())
            .oneshot(
                Request::builder()
                    .uri(path)
                    .body(Body::empty())
                    .expect("构造请求"),
            )
            .await
            .expect("路由调用");
        assert_eq!(response.status(), StatusCode::OK, "{path} 必须免鉴权");
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn missing_authorization_is_rejected() {
    let _guard = guard();
    let home = isolated_home("noauth", &[("uid-a", "jwt-a")]);
    let (state, _key) = gateway_for(Behavior::Normal).await;

    let response = router(state)
        .oneshot(chat_request(None, r#"{"model":"m","messages":[]}"#))
        .await
        .expect("路由调用");

    assert_eq!(
        response.status(),
        StatusCode::UNAUTHORIZED,
        "没有 Authorization 头必须 401。若这里返回 200，说明 bearer_auth 没挂在路由上——\
         端口一开就是任何人可白嫖额度"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn wrong_api_key_is_rejected() {
    let _guard = guard();
    let home = isolated_home("wrongkey", &[("uid-a", "jwt-a")]);
    let (state, _key) = gateway_for(Behavior::Normal).await;

    let response = router(state)
        .oneshot(chat_request(
            Some("sk-trae-not-the-key"),
            r#"{"model":"m","messages":[]}"#,
        ))
        .await
        .expect("路由调用");

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn empty_configured_key_rejects_instead_of_allowing_everyone() {
    let _guard = guard();
    let home = isolated_home("emptykey", &[("uid-a", "jwt-a")]);

    // 多 Key 化后「空 Key 放行」已被彻底移除：**没有创建任何 Key** 时，
    // 任何凭据（含空串）都必须被拒——参考实现「留空即不鉴权」意味着猜到端口就能白嫖。
    let state = TraeGatewayState::new(TraeGatewayConfig::default());
    assert!(
        state.key_store.list().is_empty(),
        "隔离 home 不应有任何 Key（否则本用例验证的不是空配置）"
    );

    let response = router(state)
        .oneshot(chat_request(Some(""), r#"{"model":"m","messages":[]}"#))
        .await
        .expect("路由调用");

    assert_eq!(
        response.status(),
        StatusCode::UNAUTHORIZED,
        "没有任何可用 Key 时必须拒绝，而不是放行所有人"
    );
    let _ = std::fs::remove_dir_all(&home);
}

// ---------------------------------------------------------------------------
// 流式转换
// ---------------------------------------------------------------------------

#[tokio::test]
async fn streaming_request_is_converted_to_openai_sse() {
    let _guard = guard();
    let home = isolated_home("stream", &[("uid-a", "jwt-a")]);
    let (state, key) = gateway_for(Behavior::Normal).await;

    let response = router(state)
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":true}"#,
        ))
        .await
        .expect("路由调用");

    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    assert!(
        content_type.contains("text/event-stream"),
        "流式响应必须是 text/event-stream，实际 {content_type}"
    );

    let text = body_text(response).await;
    // SOLO 事件名绝不能泄漏给客户端。
    for leaked in ["event:output", "event:token_usage", "event:done", "id:1"] {
        assert!(
            !text.contains(leaked),
            "上游私有事件名泄漏到响应里：{leaked}\n{text}"
        );
    }
    // 必须转换成 OpenAI 的 `data: {...}` 分片，并且正文可读。
    assert!(text.contains("data: {"), "缺少 OpenAI data 行\n{text}");
    assert!(
        text.contains("chat.completion.chunk"),
        "缺少 chunk 对象\n{text}"
    );
    assert!(text.contains("jwt-a"), "正文应回显所用账号的 jwt\n{text}");
    // **绝不悬挂连接**：无论上游怎么结束，都必须补发 [DONE]。
    assert!(
        text.trim_end().ends_with("data: [DONE]"),
        "流式响应必须以 data: [DONE] 收尾\n{text}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn non_streaming_request_is_aggregated_locally() {
    let _guard = guard();
    let home = isolated_home("aggregate", &[("uid-a", "jwt-a")]);
    let (state, key) = gateway_for(Behavior::Normal).await;

    let response = router(state)
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":false}"#,
        ))
        .await
        .expect("路由调用");

    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    let parsed: serde_json::Value = serde_json::from_str(&text).expect("非流式必须返回 JSON");
    assert_eq!(
        parsed["object"], "chat.completion",
        "非流式必须是 chat.completion 而不是 chunk 列表\n{text}"
    );
    assert_eq!(parsed["choices"][0]["message"]["content"], "jwt-a");
    assert_eq!(parsed["choices"][0]["finish_reason"], "stop");
    assert_eq!(parsed["usage"]["prompt_tokens"], 11);
    assert_eq!(parsed["usage"]["completion_tokens"], 22);
    assert_eq!(parsed["usage"]["total_tokens"], 33);
    let _ = std::fs::remove_dir_all(&home);
}

// ---------------------------------------------------------------------------
// 冷却写回与换号
// ---------------------------------------------------------------------------

/// ★★ issue #108 §P0-B：**裸 401 不再是「会话作废」**。
///
/// 改造前这里断言 `type == "SessionDead"` / `until == 9_999_999_999` —— 那是旧契约，
/// 而且正是报障的根因：access token 过期（保活刷新一轮就好）被打成**永久终态**，
/// 用户重新登录也救不回来（冷却表没人清）。
///
/// 现在裸 401/403 落 `AuthRejected`：**浅冷却 60 秒、不禁用、不计数**，
/// 与 WorkBuddy 侧 `UpstreamEvent::AuthRejected` 同一口径。
///
/// 真正的会话作废由下一条用例（带 `12153`）钉住 —— 两条必须同批存在，
/// 缺一条就会把修复做反。
#[tokio::test]
async fn plain_401_is_a_shallow_cooldown_not_a_permanent_dead_session() {
    let _guard = guard();
    let home = isolated_home("dead", &[("uid-a", "jwt-a")]);
    let (state, key) = gateway_for(Behavior::Http401).await;
    let before = chrono::Utc::now().timestamp();

    let response = router(state.clone())
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}]}"#,
        ))
        .await
        .expect("路由调用");

    // 唯一账号 + 上游 401 → 没有可换的账号，对客户端仍报 401（最终错误照旧）。
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // 关键断言：错误必须写回**共享的**冷却文件，签到页才会显示同一个状态。
    let file = cooldowns(&home);
    let entry = &file["cooldowns"]["uid-a"];
    assert_eq!(
        entry["type"], "AuthRejected",
        "裸 401 必须归「凭据被拒」而不是「会话作废」\n{file}"
    );
    let until = entry["until"].as_i64().expect("until 应为整数");
    assert_ne!(
        until, 9_999_999_999_i64,
        "裸 401 不得写成永久冷却（否则重登也救不回来）\n{file}"
    );
    assert!(
        until <= before + 120,
        "裸 401 应是浅冷却（≈60s），实际 {until} vs {before}\n{file}"
    );
    // 「不得打成禁用终态」这一面由 `trae_pool_credential_fingerprint.rs` 覆盖
    // （它把冷却文件 → 池 `disabled` 整条链跑通），此处只钉文件语义。
    let _ = std::fs::remove_dir_all(&home);
}

/// ★★ issue #108 §P0-B 的前置条件：**带 `12153` 的 401 必须仍是永久禁用**。
///
/// 这条是「降级裸 401」的安全阀：若识别不出真正的会话作废，降级就等于把死号
/// 反复撞墙。改造前 Trae 侧**完全不识别 `12153`**（只有状态码），本用例在改造前
/// 会因 `classify_http` 拿不到 body 而无法表达 —— 这正是「先补识别、再降级」的顺序要求。
#[tokio::test]
async fn upstream_12153_marks_the_account_session_dead_permanently() {
    let _guard = guard();
    let home = isolated_home("dead-12153", &[("uid-a", "jwt-a")]);
    let (state, key) = gateway_for(Behavior::Http401SessionDead).await;

    let response = router(state)
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}]}"#,
        ))
        .await
        .expect("路由调用");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let file = cooldowns(&home);
    let entry = &file["cooldowns"]["uid-a"];
    assert_eq!(
        entry["type"], "SessionDead",
        "带 12153 的 401 必须判会话作废\n{file}"
    );
    assert_eq!(
        entry["until"], 9_999_999_999_i64,
        "会话作废必须是永久冷却（短冷却只会反复撞墙）\n{file}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn upstream_429_cools_the_account_without_disabling_it() {
    let _guard = guard();
    let home = isolated_home("rate", &[("uid-a", "jwt-a")]);
    let (state, key) = gateway_for(Behavior::Http429).await;

    let response = router(state)
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}]}"#,
        ))
        .await
        .expect("路由调用");

    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    let file = cooldowns(&home);
    let entry = &file["cooldowns"]["uid-a"];
    assert_eq!(entry["type"], "SoftRate", "限流必须记成 SoftRate\n{file}");
    let until = entry["until"].as_i64().unwrap_or(0);
    let now = chrono::Local::now().timestamp();
    // 限流是**临时**冷却，不得像 SessionDead 那样写成永久。
    assert!(
        until > now && until < 9_999_999_999,
        "限流冷却时长不合理: {until}\n{file}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// issue #347：上游连接期直接 403 与裸 401 同族，归 `AuthRejected`；对外保留上游 403
/// 终端态，不换号。风控落盘语义沿用 #343（403 仍由 `pause_account` 记终态暂停），
/// 本用例只钉网关自身冷却文件的类别与浅冷却，不放宽任何风控语义。
#[tokio::test]
async fn upstream_403_is_auth_rejected_and_keeps_forbidden_status() {
    let _guard = guard();
    let home = isolated_home("denied-403", &[("uid-a", "jwt-a")]);
    let (state, key) = gateway_for(Behavior::Http403).await;
    let before = chrono::Utc::now().timestamp();

    let response = router(state.clone())
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}]}"#,
        ))
        .await
        .expect("路由调用");

    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let file = cooldowns(&home);
    let entry = &file["cooldowns"]["uid-a"];
    assert_eq!(
        entry["type"], "AuthRejected",
        "裸 403 必须归 AuthRejected\n{file}"
    );
    let until = entry["until"].as_i64().expect("until 应为整数");
    assert_ne!(
        until, 9_999_999_999_i64,
        "网关档裸 403 为浅冷却，不得写成永久\n{file}"
    );
    assert!(
        until <= before + 120,
        "浅冷却 ≈60s，实际 {until} vs {before}\n{file}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// issue #347：出站对话请求头必须对齐参考实现 agent-task 档的凭据/身份头——
/// 标准 `Authorization: Cloud-IDE-JWT <jwt>` 与 `X-Ide-Token` 双通道，外加
/// `x-uid` / `X-Cloudide-Token` / `x-plugin-channel` / `x-trae-request-id`；
/// 且不再伪造与上游 URL 相同的 `Referer`。
#[tokio::test]
async fn outbound_chat_headers_carry_reference_auth_and_identity_headers() {
    let _guard = guard();
    let home = isolated_home("headers", &[("uid-a", "jwt-a")]);
    let (base, probe) = spawn_header_probe().await;
    let mut state = TraeGatewayState::new(TraeGatewayConfig::default());
    state.upstream = base;
    let key = ensure_api_key(&state.key_store).expect("隔离 home 应生成一把网关 Key");

    let response = router(state)
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":true}"#,
        ))
        .await
        .expect("路由调用");
    assert_eq!(response.status(), StatusCode::OK);

    let headers = probe
        .headers
        .lock()
        .expect("lock probe headers")
        .first()
        .expect("上游应收到一次请求")
        .clone();
    let get = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string()
    };

    assert_eq!(get("authorization"), "Cloud-IDE-JWT jwt-a");
    assert_eq!(get("x-ide-token"), "jwt-a");
    assert_eq!(get("x-cloudide-token"), "jwt-a");
    assert_eq!(get("x-uid"), "uid-a");
    assert_eq!(get("x-plugin-channel"), "icube-ai");
    assert!(!get("x-trae-request-id").is_empty());
    assert_eq!(get("x-request-id"), get("x-trae-request-id"));
    assert!(
        get("user-agent").starts_with("Trae/"),
        "UA 应对齐参考实现 `Trae/<version>`，实际 {}",
        get("user-agent")
    );
    assert!(headers.get("referer").is_none(), "不应伪造 Referer");
    let _ = std::fs::remove_dir_all(&home);
}

/// issue #347 第二轮：`llm_utils_chat` 被端点级拒绝（403 4011 `access_rejected [U002]`）
/// 时自动回退 `create_agent_task`（agent v3）；成功后该账号 1 小时内直接走 v3；
/// 且该 403 **不是账号问题** —— 不冷却、不暂停账号。
#[tokio::test]
async fn cn_llm_chat_access_rejected_falls_back_to_agent_v3_and_prefers_it() {
    let _guard = guard();
    let home = isolated_home("v3-fallback", &[("uid-a", "jwt-a")]);
    let probe = V3Probe::default();
    let app = axum::Router::new()
        .route("/api/agent/v3/llm_utils_chat", post(v3_chat_rejected))
        .route("/api/agent/v3/create_agent_task", post(v3_task_upstream))
        .with_state(probe.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind v3 mock");
    let addr = listener.local_addr().expect("v3 mock addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let mut state = TraeGatewayState::new(TraeGatewayConfig::default());
    state.upstream = format!("http://{addr}");
    let key = ensure_api_key(&state.key_store).expect("隔离 home 应生成一把网关 Key");
    let body = r#"{"model":"m","messages":[{"role":"system","content":"be brief"},{"role":"user","content":"hi"}],"tools":[{"type":"function","function":{"name":"get_weather","parameters":{"type":"object","properties":{}}}}],"stream":true}"#;

    // ① 第一次：先撞 `llm_utils_chat` 的 403 access_rejected → 自动回退 v3，成功。
    let response = router(state.clone())
        .oneshot(chat_request(Some(&key), body))
        .await
        .expect("路由调用");
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "403 access_rejected 必须回退 agent v3"
    );
    let text = body_text(response).await;
    assert!(
        text.contains("v3-hello"),
        "v3 正文必须转成 OpenAI SSE 输出\n{text}"
    );
    assert!(
        text.contains("step"),
        "v3 reasoning_content 必须转成思考输出\n{text}"
    );
    assert!(text.contains("[DONE]"), "{text}");

    // ② 非流式：同一个 v3 事件流经 `sse::aggregate` 聚合成完整 JSON。
    let response = router(state.clone())
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":false}"#,
        ))
        .await
        .expect("路由调用");
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "非流式也应走 v3 回退/优先"
    );
    let text = body_text(response).await;
    let json: serde_json::Value = serde_json::from_str(&text).expect("非流式应返回 JSON");
    assert_eq!(
        json["choices"][0]["message"]["content"], "想一下v3-hello",
        "thought 事件正文 + output 正文都进 content\n{text}"
    );
    assert_eq!(
        json["choices"][0]["message"]["reasoning_content"], "step",
        "reasoning_content 单独进思考通道\n{text}"
    );
    assert_eq!(json["choices"][0]["finish_reason"], "stop", "{text}");
    assert_eq!(json["usage"]["prompt_tokens"], 5, "{text}");
    assert_eq!(json["usage"]["completion_tokens"], 7, "{text}");

    // ③ 再发一次流式：该账号进入 v3 优先窗口 ⇒ 不再打被拒端点。
    let response = router(state.clone())
        .oneshot(chat_request(Some(&key), body))
        .await
        .expect("路由调用");
    assert_eq!(response.status(), StatusCode::OK);
    let _ = body_text(response).await;

    assert_eq!(
        *probe.chat_hits.lock().expect("lock chat hits"),
        1,
        "回退成功后的后续请求应直接走 v3，不再撞被拒端点"
    );
    assert_eq!(*probe.v3_hits.lock().expect("lock v3 hits"), 3);

    // ③ v3 请求体 / 头符合协议（解封校验已在 mock 内完成）。
    let requests = probe.v3_requests.lock().expect("lock v3 requests");
    let (headers, payload) = requests.first().expect("v3 应收到请求");
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string()
    };
    assert_eq!(header("authorization"), "Cloud-IDE-JWT jwt-a");
    assert_eq!(header("x-ide-token"), "jwt-a");
    assert_eq!(header("x-plugin-channel"), "stable_cn");
    assert_eq!(header("user-agent"), "TraeClient/TTNet");
    assert!(!header("x-request-pin").is_empty());
    assert_eq!(payload["agent_version"], "v3");
    // dsh：`function` 保留目录通道原值（CN 合并版默认 `chat_v3`），`agent_type` 统一 solo_agent。
    assert_eq!(payload["agent_type"], "solo_agent");
    assert!(
        payload["function"].as_str().is_some_and(|f| !f.is_empty()),
        "v3 请求体必须带 function 通道名: {payload}"
    );
    assert_eq!(payload["user_id"], "uid-a");
    assert_eq!(payload["extra"]["auth_token"], "jwt-a");
    assert_eq!(
        payload["conversation_id"].as_str().unwrap().len(),
        36,
        "conversation_id 应为 UUID"
    );
    let prompt = payload["query"].as_str().unwrap();
    assert!(prompt.contains("User: hi"), "{prompt}");
    assert!(prompt.contains("Available tools: get_weather."), "{prompt}");
    assert_eq!(
        payload["mcp_tool_list"][0]["tools"][0]["name"],
        "get_weather"
    );

    // ④ 端点级拒绝不是账号问题：不写冷却、不暂停账号。
    let file = cooldowns(&home);
    assert!(
        file["cooldowns"].get("uid-a").is_none(),
        "端点级拒绝不应冷却账号\n{file}"
    );
    let now_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
    assert!(
        !buddy_switch_gateway::risk_controls::account_blocked(
            &state.risk_store,
            "trae",
            "cn",
            "uid-a",
            now_ms
        ),
        "端点级拒绝不应暂停账号"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn auth_rejection_does_not_rotate_to_another_account() {
    let _guard = guard();
    // 账号 A 会被 mock 以裸 401 拒绝，账号 B 正常。原用例断言「换到 B 成功」，
    // 与现行风控规范冲突：认证拒绝是终态，不得由账号 B 接力。
    let home = isolated_home("rotate", &[("uid-a", "jwt-a"), ("uid-b", "jwt-b")]);
    let (state, key) = gateway_for(Behavior::FailForJwt("jwt-a".into())).await;

    let response = router(state)
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":false}"#,
        ))
        .await
        .expect("路由调用");

    assert_eq!(
        response.status(),
        StatusCode::UNAUTHORIZED,
        "首个账号认证被拒后必须直接失败，不得换号重试"
    );
    let text = body_text(response).await;
    assert!(
        text.contains("jwt-a") || text.contains("uid-a"),
        "错误必须指向真正被拒的首个账号，而不是另一个账号\n{text}"
    );
    assert!(
        !text.contains("jwt-b"),
        "第二个账号不得收到此次请求\n{text}"
    );

    // A 被标记为「凭据被拒」（裸 401，无 12153）⇒ 浅冷却；B 不得被牵连。
    let file = cooldowns(&home);
    assert_eq!(file["cooldowns"]["uid-a"]["type"], "AuthRejected", "{file}");
    assert!(
        file["cooldowns"].get("uid-b").is_none(),
        "未收到的账号不得被写入冷却\n{file}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn stream_error_event_is_surfaced_and_cools_the_account() {
    let _guard = guard();
    let home = isolated_home("streamerr", &[("uid-a", "jwt-a")]);
    let (state, key) = gateway_for(Behavior::StreamError).await;

    // 非流式：流内错误在聚合阶段暴露，此时响应头还没发，因此可以整轮重试；
    // 只有一个账号 → 换不动 → 最终返回错误。
    let response = router(state)
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":false}"#,
        ))
        .await
        .expect("路由调用");

    // ★ 对外状态码由 `client_error_of` 决定（不再恒为 502）：
    //   1005 是套餐额度用尽，归 `PlanLimit` ⇒ 429 `rate_limit_error`（客户端可重试）。
    assert_eq!(
        response.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "1005（套餐额度）对外是 429，客户端才会换号重试"
    );

    // `event:error` 的 1005 必须被识别成 PlanLimit，而不是被当成普通业务码。
    let file = cooldowns(&home);
    assert_eq!(
        file["cooldowns"]["uid-a"]["type"], "PlanLimit",
        "1005 必须归类为 PlanLimit（否则额度耗尽的账号会在 10 分钟后被反复重试）\n{file}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// ★ 4027（工具定义不是 `type: object` 的 JSON Schema）是**调用方**的错。
///
/// 回归防线：改造前它落进 `Business` 兜底档 → `client_error_of` 归成 `SoftRate`
/// ⇒ 对外 **429「账号不可用…网关已尝试其它账号」**。客户端把 429 当可重试，于是
/// 拿着同一个坏 schema 无限重试，用户看到的是「发什么都 429」；同时该账号还会被
/// 冷 5 分钟（`cooldown_of(Business)`），把假象放大成「全池不可用」。
///
/// 正确形状：400 `invalid_request_error`（不可重试）+ **不写冷却**。
#[tokio::test]
async fn stream_bad_request_is_a_caller_error_and_never_cools_the_account() {
    let _guard = guard();
    let home = isolated_home("streambad", &[("uid-a", "jwt-a")]);
    let (state, key) = gateway_for(Behavior::StreamBadRequest).await;

    let response = router(state)
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":false}"#,
        ))
        .await
        .expect("路由调用");

    assert_eq!(
        response.status(),
        StatusCode::BAD_REQUEST,
        "工具 schema 非法是调用方的错：必须 400，不得伪装成 429/502"
    );
    let text = body_text(response).await;
    assert!(
        text.contains("4027") || text.contains("BadRequest"),
        "错误码要能定位到这类失败\n{text}"
    );

    // 账号没有错 ⇒ 冷却文件里不得出现它。
    let file = cooldowns(&home);
    assert!(
        file["cooldowns"].get("uid-a").is_none(),
        "调用方参数错不得冷却账号\n{file}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn request_is_rejected_when_no_account_is_available() {
    let _guard = guard();
    // 账号库为空：这是新装用户的真实状态。
    let home = isolated_home("noaccount", &[]);
    let (state, key) = gateway_for(Behavior::Normal).await;

    let response = router(state)
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}]}"#,
        ))
        .await
        .expect("路由调用");

    assert_eq!(
        response.status(),
        StatusCode::SERVICE_UNAVAILABLE,
        "没有可用账号时应报 503（服务暂时不可用），而不是 500 或挂起"
    );
    let text = body_text(response).await;
    assert!(
        text.contains("no_healthy_account"),
        "错误码必须是 no_healthy_account，客户端才能区分「没账号」与「上游挂了」\n{text}"
    );
    assert!(
        text.contains("账号"),
        "错误文案必须能指导用户去加账号\n{text}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

// ---------------------------------------------------------------------------
// T02：池按变体分家（修既有洞）+ 日志变体维度 + 归属选池
// ---------------------------------------------------------------------------

/// 既有洞的**回归护栏**：只装 Trae CN 账号的用户，用**归属 Trae CN** 的 Key
/// 必须能选中 CN 账号。改之前池恒读默认变体（TraeWork），这类用户请求必然失败。
#[tokio::test]
async fn cn_only_accounts_with_cn_key_routes_to_the_cn_pool() {
    let _guard = guard();
    // 只装 Trae CN 账号（写进带 `.trae_cn` 后缀的账号库；Work 账号库为空）。
    let home = isolated_home("cn-only-cn-key", &[]);
    write_accounts_for(&home, TraeVariant::Trae, &[("uid-cn", "jwt-cn")]);
    let base = spawn_mock(Behavior::Normal).await;
    let mut state = TraeGatewayState::new(TraeGatewayConfig::default());
    state.upstream = base;
    let key = create_key(&home, TraeVariant::Trae);

    let response = router(state)
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":false}"#,
        ))
        .await
        .expect("路由调用");

    assert_eq!(
        response.status(),
        StatusCode::OK,
        "归属 Trae CN 的 Key 必须能选中 Trae CN 账号（这正是本轮修掉的既有洞）"
    );
    let text = body_text(response).await;
    let parsed: serde_json::Value = serde_json::from_str(&text).expect("聚合 JSON");
    assert_eq!(
        parsed["choices"][0]["message"]["content"], "jwt-cn",
        "必须由 Trae CN 账号完成请求\n{text}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// 只有**国内**账号、Key 却归属**国际版** → 国际版池为空 → 503，且文案点名区域
/// 并提示另一个区域有账号（不得是 401/500）。
///
/// ⚠️ 契约在 2026-09-21 变了：国内两条产品线**共用一本账号库**（`TraeRegion::Cn`），
/// 因此「Work Key + 只有 CN 账号 ⇒ Work 池为空」这一前提**不再成立** —— 两个标识
/// 读到的是同一批账号。能造出空池的只剩**跨区域**（国内 / 国际是两套互不相通的
/// 账号体系），那也正是现在唯一有意义的划分。
#[tokio::test]
async fn cn_only_accounts_with_global_key_reports_global_pool_empty() {
    let _guard = guard();
    let home = isolated_home("cn-only-global-key", &[]);
    // 账号写在国内库（`TraeVariant::TraeWork` 的区域就是国内）。
    write_accounts_for(&home, TraeVariant::TraeWork, &[("uid-cn", "jwt-cn")]);
    let base = spawn_mock(Behavior::Normal).await;
    let mut state = TraeGatewayState::new(TraeGatewayConfig::default());
    state.upstream = base;
    let key = create_key(&home, TraeVariant::Global);

    let response = router(state)
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}]}"#,
        ))
        .await
        .expect("路由调用");

    assert_eq!(
        response.status(),
        StatusCode::SERVICE_UNAVAILABLE,
        "国际版 Key + 只有国内账号 → 国际版池为空 → 503（不是 401/500）"
    );
    let text = body_text(response).await;
    assert!(text.contains("no_healthy_account"), "{text}");
    assert!(
        text.contains("「Trae」"),
        "文案必须点名选中的区域（Trae）\n{text}"
    );
    assert!(
        text.contains("检测到 Trae CN 有账号"),
        "文案必须提示另一个区域有账号，用户才知道该改用哪个区域的 Key\n{text}"
    );
    assert!(
        !text.contains("账号库为空或全部不可用"),
        "不得复用升级前那句变体无关的旧文案\n{text}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// R8③：只有 Work 账号 + legacy（`settings.apiKey`）Key → 与升级前逐字节一致。
#[tokio::test]
async fn legacy_settings_key_routes_to_work_pool_unchanged() {
    let _guard = guard();
    let home = isolated_home("legacy-work", &[("uid-a", "jwt-a")]);
    let legacy = "sk-trae-11111111111111111111111111111111";
    std::fs::write(
        home.join(".buddy-switch")
            .join("trae")
            .join("settings.json"),
        serde_json::json!({ "apiKey": legacy }).to_string(),
    )
    .expect("写入 legacy settings");

    let base = spawn_mock(Behavior::Normal).await;
    let mut state = TraeGatewayState::new(TraeGatewayConfig::default());
    state.upstream = base;

    // legacy 合成记录的归属必须是**默认变体**（第二条零回归前提）。
    // ★ issue #28：默认变体已改为**合并版**（`TraeMerged`）—— 老默认 `TraeWork`
    //   指向已被官方合并卸载的 `TRAE SOLO CN`，继续拿它当默认就是给流量打给死客户端。
    let record = state
        .key_store
        .verify(legacy)
        .expect("旧 settings.apiKey 必须可用（否则升级即全量 401）");
    assert_eq!(record.variant, TraeVariant::default());

    let response = router(state)
        .oneshot(chat_request(
            Some(legacy),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":false}"#,
        ))
        .await
        .expect("路由调用");

    assert_eq!(
        response.status(),
        StatusCode::OK,
        "legacy Key 必须照常选中 Work 账号"
    );
    let text = body_text(response).await;
    let parsed: serde_json::Value = serde_json::from_str(&text).expect("聚合 JSON");
    assert_eq!(parsed["choices"][0]["message"]["content"], "jwt-a");
    let _ = std::fs::remove_dir_all(&home);
}

/// T02④：请求日志必须带 `variant`（Token 统计的变体范围条数据源）。
#[tokio::test]
async fn request_log_carries_the_variant() {
    let _guard = guard();
    let home = isolated_home("log-variant", &[]);
    write_accounts_for(&home, TraeVariant::Trae, &[("uid-cn", "jwt-cn")]);
    let base = spawn_mock(Behavior::Normal).await;
    let mut state = TraeGatewayState::new(TraeGatewayConfig::default());
    state.upstream = base;
    let key = create_key(&home, TraeVariant::Trae);

    let response = router(state)
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"m","messages":[{"role":"user","content":"hi"}],"stream":false}"#,
        ))
        .await
        .expect("路由调用");
    assert_eq!(response.status(), StatusCode::OK);
    let _ = body_text(response).await;

    let entries = trae_gateway_log_entries(&home);
    assert!(!entries.is_empty(), "请求日志应已按天落盘");
    let entry = entries
        .iter()
        .rev()
        .find(|item| item.get("variant").is_some())
        .expect("日志条目必须带 variant 键");
    assert_eq!(
        entry["variant"],
        serde_json::json!("trae_cn"),
        "variant 必须用 as_str() 的下划线形态\n{entries:?}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// T02：`status_view` 按区域取池，且响应键集合不变（护栏测试的端到端佐证）。
///
/// ⚠️ 契约在 2026-09-21 变了：国内两个产品线标识读到**同一本库**（账号已按区域合并），
/// 因此「TraeWork 池为空」不再成立；能区分开的是**区域**（国内 / 国际两套账号体系）。
#[tokio::test]
async fn status_view_selects_the_variant_pool_without_new_keys() {
    let _guard = guard();
    let home = isolated_home("status-variant", &[]);
    write_accounts_for(&home, TraeVariant::TraeWork, &[("uid-cn", "jwt-cn")]);
    let state = TraeGatewayState::new(TraeGatewayConfig::default());

    // 国内区域的两个标识都应看到那 1 个账号（共用一本库）。
    for variant in [TraeVariant::TraeWork, TraeVariant::Trae] {
        let cn = status_view(&state, false, None, "test", variant).await;
        assert_eq!(
            cn["pool"]["total"], 1,
            "{variant:?} 属于国内区域，应看到共用库里的 1 个账号"
        );
        // 键集合不变：不得新增 `variant` 键（前端形状靠键集合钉住）。
        assert!(cn.get("api_key_prefix").is_some());
        assert!(
            cn.get("variant").is_none(),
            "status_view 不得新增 variant 键"
        );
    }
    // 国际版是另一套账号体系 → 空池。
    let global = status_view(&state, false, None, "test", TraeVariant::Global).await;
    assert_eq!(
        global["pool"]["total"], 0,
        "国际版池应为空（两套独立账号体系）"
    );

    let _ = std::fs::remove_dir_all(&home);
}

// ---------------------------------------------------------------------------
// Anthropic 协议入口（`/v1/messages`）
// ---------------------------------------------------------------------------

/// `/v1/messages` 请求构造。
fn messages_request(key: Option<&str>, body: &str) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/v1/messages")
        .header("content-type", "application/json");
    if let Some(key) = key {
        builder = builder.header("authorization", format!("Bearer {key}"));
    }
    builder
        .body(Body::from(body.to_string()))
        .expect("构造请求")
}

/// ★ `/v1/messages` **必须**走鉴权。
///
/// 它是新加的路由 —— 若 `router()` 忘了把 layer 挂在它上面，端口一开就是
/// **任何人可白嫖额度**，而这类「零护栏接线」单测抓不到（见本文件头的说明）。
#[tokio::test]
async fn anthropic_endpoint_requires_authorization() {
    let _guard = guard();
    let home = isolated_home("anthropic-auth", &[("uid-a", "jwt-a")]);
    let (state, _key) = gateway_for(Behavior::Normal).await;
    let app = router(state);

    let body = serde_json::json!({"model": "m", "max_tokens": 1, "messages": []}).to_string();
    let response = app
        .oneshot(messages_request(None, &body))
        .await
        .expect("请求应完成");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // 错误体必须是 **Anthropic 形状** —— 同一个 Anthropic 客户端要能读懂。
    let text = body_text(response).await;
    let value: serde_json::Value = serde_json::from_str(&text).expect("错误体应是 JSON");
    assert_eq!(value["type"], "error", "错误体形状：{text}");
    assert!(value["error"]["message"].is_string(), "错误体形状：{text}");

    let _ = std::fs::remove_dir_all(&home);
}

/// ★★ 非流式：客户端要 JSON，就必须给 JSON（**不是**事件流）。
///
/// 回归背景（本用例写下之前刚修掉）：`to_upstream_request` 会把上游的 `stream`
/// 强制为 `true`，若拿**转换后**的体判断流式开关，这里会收到 SSE ——
/// 而客户端在等 JSON，且不会报错、只会解析失败。
#[tokio::test]
async fn anthropic_non_streaming_returns_a_message_object() {
    let _guard = guard();
    let home = isolated_home("anthropic-json", &[("uid-a", "jwt-a")]);
    let (state, key) = gateway_for(Behavior::Normal).await;
    let app = router(state);

    // 刻意**不带** `stream`：Anthropic 的默认就是非流式。
    let body = serde_json::json!({
        "model": "m",
        "max_tokens": 100,
        "messages": [{"role": "user", "content": "hi"}],
    })
    .to_string();

    let response = app
        .oneshot(messages_request(Some(&key), &body))
        .await
        .expect("请求应完成");
    assert_eq!(response.status(), StatusCode::OK);

    let text = body_text(response).await;
    let value: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|_| panic!("非流式必须返回 JSON，实际：{text}"));

    assert_eq!(value["type"], "message", "Anthropic 响应体：{text}");
    assert_eq!(value["role"], "assistant");
    // ★ `msg_` 前缀只应出现**一次**。
    //
    // `message_from_accumulator` 会在上游 id 上**再包一层** `msg_`；若上游 id 自身
    // 也带 `msg_`，就会得到 `msg_msg_xxx` —— 真实请求实测到过这个形态，
    // 而只断言 `starts_with("msg_")` 是抓不住的（双重前缀同样满足）。
    let id = value["id"].as_str().unwrap_or_default();
    assert!(id.starts_with("msg_"), "id 应是 msg_ 前缀：{text}");
    assert_eq!(
        id.matches("msg_").count(),
        1,
        "msg_ 前缀不得重复（上游 chat id 不应自带 msg_）：{id}"
    );
    let content = value["content"].as_array().expect("content 应是数组");
    assert!(!content.is_empty(), "正文不能为空：{text}");
    assert_eq!(content[0]["type"], "text");
    // mock 上游回显 jwt ⇒ 正文非空，证明**整条链路**真的通了（不只是形状对）。
    assert!(
        content[0]["text"].as_str().is_some_and(|t| !t.is_empty()),
        "正文应有内容：{text}"
    );
    assert_eq!(value["usage"]["input_tokens"], 11);
    assert_eq!(value["usage"]["output_tokens"], 22);

    // ★ 日志端点必须记成 `/v1/messages`：否则「Token 统计」页会把 Anthropic 流量
    // 算进 OpenAI 端点 —— 用户看到的分布是错的，而且**不报错**。
    let log_text = trae_gateway_log_text(&home);
    assert!(
        log_text.contains("/v1/messages"),
        "日志应记录 Anthropic 端点名，实际：{log_text}"
    );
    assert!(
        !log_text.contains("/v1/chat/completions"),
        "Anthropic 请求不得被记成 chat completions：{log_text}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// ★★ 流式：必须产出 **Anthropic 事件序列**（不是 OpenAI 的 data-only 形态）。
#[tokio::test]
async fn anthropic_streaming_emits_anthropic_events() {
    let _guard = guard();
    let home = isolated_home("anthropic-sse", &[("uid-a", "jwt-a")]);
    let (state, key) = gateway_for(Behavior::Normal).await;
    let app = router(state);

    let body = serde_json::json!({
        "model": "m",
        "max_tokens": 100,
        "stream": true,
        "messages": [{"role": "user", "content": "hi"}],
    })
    .to_string();

    let response = app
        .oneshot(messages_request(Some(&key), &body))
        .await
        .expect("请求应完成");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("text/event-stream")
    );

    let text = body_text(response).await;
    // 首尾事件必须齐：缺 `message_start` 客户端根本无法开始解析。
    for event in ["message_start", "content_block_delta", "message_stop"] {
        assert!(
            text.contains(&format!("event: {event}")),
            "缺 Anthropic 事件 `{event}`：{text}"
        );
    }
    // 反向断言：绝不能漏出 OpenAI chunk 形态（那说明转换层没接上）。
    assert!(
        !text.contains("chat.completion.chunk"),
        "不应出现 OpenAI chunk（转换层没接上）：{text}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

/// A large repeated Responses prefix must keep stable Trae IDs, isolate a different
/// project prefix, and report upstream cache usage in both the API response and log.
#[tokio::test]
async fn responses_large_prefix_preserves_cache_identity_and_usage() {
    let _guard = guard();
    let home = isolated_home("responses-cache-probe", &[("uid-cache", "jwt-cache")]);
    let (base, probe) = spawn_cache_probe().await;
    let mut state = TraeGatewayState::new(TraeGatewayConfig::default());
    state.upstream = base;
    let key = create_key(&home, TraeVariant::default());
    let app = router(state);

    // Synthetic text only. Its size crosses the adapter's history budget while
    // remaining well below the gateway's request body limit.
    let large_prefix = "synthetic-cache-prefix ".repeat(20_000);
    let request_body = |instructions: &str, input: &str| {
        serde_json::json!({
            "model": "deepseek-v4.1-flash",
            "stream": false,
            "instructions": instructions,
            "input": input,
        })
    };
    let project_a = request_body("synthetic project A", &large_prefix);
    let project_b = request_body("synthetic project B", &format!("project-b-{large_prefix}"));

    let mut usages = Vec::new();
    for body in [&project_a, &project_a, &project_b] {
        let response = app
            .clone()
            .oneshot(responses_request(&key, body))
            .await
            .expect("Responses gateway request should complete");
        assert_eq!(response.status(), StatusCode::OK);
        let text = body_text(response).await;
        let value: serde_json::Value = serde_json::from_str(&text)
            .unwrap_or_else(|_| panic!("expected JSON response: {text}"));
        usages.push(value["usage"].clone());
    }

    assert_eq!(usages[0]["input_tokens"], 200_000);
    // P1-2：Responses wire 恒给整数 `cached_tokens`；上游没报 ⇒ 兜底 0（Codex 严格 i64 解析）。
    assert_eq!(
        usages[0]["input_tokens_details"]["cached_tokens"], 0,
        "未观测缓存必须兜底为整数 0：{}",
        usages[0]["input_tokens_details"]
    );
    assert_eq!(usages[1]["input_tokens"], 200_000);
    assert_eq!(usages[1]["input_tokens_details"]["cached_tokens"], 180_000);
    assert_eq!(
        usages[2]["input_tokens_details"]["cached_tokens"], 0,
        "不同前缀仍是未观测缓存状态，兜底为 0：{}",
        usages[2]["input_tokens_details"]
    );

    let captured = probe.requests.lock().expect("lock probe records").clone();
    assert_eq!(
        captured.len(),
        3,
        "all three requests should reach the mock upstream"
    );
    for index in 0..2 {
        assert!(
            serde_json::to_vec(&captured[index]["payload"])
                .unwrap()
                .len()
                > 256 * 1024,
            "large synthetic prompt should reach the upstream intact"
        );
        for field in ["conversation_id", "session_id", "project_id"] {
            assert_eq!(
                captured[0]["payload"][field], captured[index]["payload"][field],
                "same project prefix must reuse upstream {field}"
            );
        }
    }
    for field in ["conversation_id", "session_id", "project_id"] {
        assert_ne!(
            captured[0]["payload"][field], captured[2]["payload"][field],
            "different project prompts must not share upstream {field}"
        );
    }

    let entries = trae_gateway_log_entries(&home);
    let responses: Vec<_> = entries
        .iter()
        .filter(|entry| entry["endpoint"] == "/v1/responses")
        .collect();
    assert_eq!(responses.len(), 3);
    assert!(responses
        .iter()
        .all(|entry| entry["promptTokens"] == 200_000));
    assert_eq!(responses[0]["cachedTokens"].as_u64().unwrap_or(0), 0);
    assert_eq!(responses[1]["cachedTokens"], 180_000);
    assert_eq!(responses[2]["cachedTokens"].as_u64().unwrap_or(0), 0);

    let _ = std::fs::remove_dir_all(&home);
}

/// Trae explicitly marked this request as having no prompt-cache pool. Its
/// zero cache counter is therefore unobserved, not a measured miss. P1-2：
/// Responses **wire 恒给整数 0**（Codex 严格 i64 解析不接受缺键）；账本日志仍保留
/// 三态 `cachedTokens: null`（未知）—— wire 整数兜底与日志三态是两个表达层。
#[tokio::test]
async fn responses_no_cache_pool_wire_defaults_zero_while_log_keeps_unknown() {
    let _guard = guard();
    let home = isolated_home("responses-no-cache-pool", &[("uid-no-pool", "jwt-no-pool")]);
    let upstream = axum::Router::new().route(
        "/api/agent/v3/llm_utils_chat",
        post(|| async {
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "text/event-stream")
                .body(Body::from(concat!(
                    "event:metadata\ndata:{\"prompt_cache_pool_record\":null}\n\n",
                    "event:output\ndata:{\"response\":\"synthetic-ok\"}\n\n",
                    "event:token_usage\ndata:{\"prompt_tokens\":200,\"completion_tokens\":2,\"total_tokens\":202,\"cache_read_input_tokens\":0}\n\n",
                    "event:done\ndata:{\"finish_reason\":\"stop\"}\n\n",
                )))
                .expect("build no-pool response")
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind no-pool upstream");
    let address = listener.local_addr().expect("read no-pool address");
    tokio::spawn(async move {
        let _ = axum::serve(listener, upstream).await;
    });
    let mut state = TraeGatewayState::new(TraeGatewayConfig::default());
    state.upstream = format!("http://{address}");
    let key = create_key(&home, TraeVariant::default());
    let body = serde_json::json!({
        "model": "deepseek-v4.1-flash",
        "stream": false,
        "input": "synthetic no-pool request",
    });
    let response = router(state)
        .oneshot(responses_request(&key, &body))
        .await
        .expect("no-pool Responses request should complete");
    assert_eq!(response.status(), StatusCode::OK);
    let text = body_text(response).await;
    let value: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|_| panic!("expected JSON response: {text}"));
    assert_eq!(value["usage"]["input_tokens"], 200);
    assert_eq!(
        value["usage"]["input_tokens_details"]["cached_tokens"], 0,
        "Responses wire 必须恒给整数 cached_tokens（未知兜底 0，Codex 严格解析）"
    );

    let entries = trae_gateway_log_entries(&home);
    let log = entries
        .iter()
        .find(|entry| entry["endpoint"] == "/v1/responses")
        .expect("Responses log entry");
    assert_eq!(log["promptTokens"], 200);
    assert_eq!(log["cachedTokens"], serde_json::Value::Null);

    let _ = std::fs::remove_dir_all(&home);
}
// ---------------------------------------------------------------------------
// P11 模型禁用：出口① / 出口② 的**路由级**端到端（T04 #5）
// ---------------------------------------------------------------------------

fn models_request(key: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri("/v1/models")
        .header("authorization", format!("Bearer {key}"))
        .body(Body::empty())
        .expect("构造请求")
}

/// 取 `/v1/models` 返回的模型 id 列表（走真实路由 + 鉴权中间件）。
async fn models_json(app: &axum::Router, key: &str) -> serde_json::Value {
    let response = app
        .clone()
        .oneshot(models_request(key))
        .await
        .expect("请求应完成");
    assert_eq!(response.status(), StatusCode::OK, "/v1/models 应 200");
    serde_json::from_str(&body_text(response).await).expect("响应应为 JSON")
}

async fn models_ids(app: &axum::Router, key: &str) -> Vec<String> {
    models_json(app, key).await["data"]
        .as_array()
        .expect("data 应为数组")
        .iter()
        .filter_map(|model| model["id"].as_str().map(str::to_string))
        .collect()
}

fn seed_upstream_fixture(variant: TraeVariant, response: serde_json::Value) {
    buddy_switch_core::modules::trae::model_list_upstream::write_cache(variant, &response)
        .expect("写入直连上游模型缓存夹具");
}

#[tokio::test]
async fn max_mode_has_no_shadow_ids() {
    let _guard = guard();
    let variant = TraeVariant::default();
    let home = isolated_home("max-mode", &[("uid-mm", "jwt-mm")]);
    seed_upstream_fixture(
        variant,
        serde_json::json!({
            "function_configs": [
                {
                    "function": "solo_work_lite",
                    "config_info_list": [
                        {"config_name": "glm-5.3", "status": true, "usage": "chat_completion"},
                        {"config_name": "qwen3.8-max", "status": true, "usage": "chat_completion"}
                    ]
                }
            ]
        }),
    );
    let key = create_key(&home, variant);
    let app = router(TraeGatewayState::new(TraeGatewayConfig::default()));

    let body = models_json(&app, &key).await;
    let rows = body["data"].as_array().expect("data 应为数组");
    let ids: Vec<&str> = rows.iter().filter_map(|row| row["id"].as_str()).collect();

    assert!(ids.contains(&"glm-5.3"), "清单应有 glm-5.3：{ids:?}");
    assert!(
        !ids.iter()
            .any(|id| id.ends_with("-max") && *id != "qwen3.8-max"),
        "不得出现 `-max` 影子条目：{ids:?}"
    );
    let glm = rows.iter().find(|row| row["id"] == "glm-5.3").unwrap();
    assert!(
        glm["context_length"].as_i64().unwrap_or(0) > 0,
        "窗口必须为正数：{glm:?}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn p11_disabled_model_is_hidden_from_models_and_rejected_on_call() {
    let _guard = guard();
    let variant = TraeVariant::default();
    let home = isolated_home("p11-disable", &[("uid-p11", "jwt-p11")]);
    seed_upstream_fixture(
        variant,
        serde_json::json!({
            "function_configs": [
                {
                    "function": "solo_work_lite",
                    "config_info_list": [
                        {"config_name": "glm-5.3", "status": true, "usage": "chat_completion"},
                        {"config_name": "deepseek-v4.1-flash", "status": true, "usage": "chat_completion"},
                        {"config_name": "retired-offline", "status": false, "usage": "chat_completion"}
                    ]
                }
            ]
        }),
    );
    let key = create_key(&home, variant);
    let state = TraeGatewayState::new(TraeGatewayConfig::default());
    let app = router(state);

    let target = "glm-5.3";
    let region = buddy_switch_core::modules::product::scope_of_trae_region(variant.region());
    let store = buddy_switch_gateway::disabled_models::shared();

    // 基线：未禁用 ⇒ 出现在 /v1/models（且已下线的 retired-offline 不出现）。
    let before = models_ids(&app, &key).await;
    assert!(
        before.iter().any(|id| id == target),
        "未禁用时应出现在 /v1/models：{before:?}"
    );
    assert!(
        !before.iter().any(|id| id == "retired-offline"),
        "status: false 已下线模型不得出现在 /v1/models：{before:?}"
    );

    // 禁用该模型（写进**进程内唯一**的禁用存储 —— 与两个出口读的是同一份）。
    {
        let mut lock = store.write().await;
        lock.set(region, target, true);
    }

    // 出口①：真的少一条。
    let after = models_ids(&app, &key).await;
    assert!(
        !after.iter().any(|id| id == target),
        "禁用后不应出现在 /v1/models：{after:?}"
    );
    assert_eq!(after.len() + 1, before.len(), "禁用后应正好少一条");

    // 出口②：硬调用真的回 403 `model_disabled`（在触达上游之前就拒）。
    let response = app
        .clone()
        .oneshot(chat_request(
            Some(&key),
            &format!(r#"{{"model":"{target}","messages":[]}}"#),
        ))
        .await
        .expect("请求应完成");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let text = body_text(response).await;
    assert!(text.contains("model_disabled"), "{text}");
    assert!(text.contains("被禁用"), "{text}");

    // 大小写变体也必须被拒。
    let response = app
        .clone()
        .oneshot(chat_request(
            Some(&key),
            &format!(r#"{{"model":"{}","messages":[]}}"#, target.to_uppercase()),
        ))
        .await
        .expect("请求应完成");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    {
        let mut lock = store.write().await;
        lock.set(region, target, false);
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn empty_catalog_returns_empty_list_without_stale_fallback() {
    let _guard = guard();
    let prev_appdata = std::env::var_os("APPDATA");
    let prev_localappdata = std::env::var_os("LOCALAPPDATA");
    let home = isolated_home("empty-models", &[("uid-empty", "jwt-empty")]);
    std::env::set_var("APPDATA", &home);
    std::env::set_var("LOCALAPPDATA", &home);

    // Use GlobalTraeMerged so no CN network auto-sync can fire in any environment.
    let key = create_key(&home, TraeVariant::GlobalTraeMerged);
    let app = router(TraeGatewayState::new(TraeGatewayConfig::default()));
    let body = models_json(&app, &key).await;
    let rows = body["data"].as_array().expect("data 应为数组");
    assert!(
        rows.is_empty(),
        "未加载上游或客户端缓存时必须返回空表，不得退回 9 月过时静态表：{rows:?}"
    );

    match prev_appdata {
        Some(v) => std::env::set_var("APPDATA", v),
        None => std::env::remove_var("APPDATA"),
    }
    match prev_localappdata {
        Some(v) => std::env::set_var("LOCALAPPDATA", v),
        None => std::env::remove_var("LOCALAPPDATA"),
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn cross_function_4001_retries_fallback_function_and_caches_for_stream_and_aggregate() {
    let _guard = guard();
    let variant = TraeVariant::TraeMerged;
    let home = isolated_home("fn-fallback", &[("uid-fn", "jwt-fn")]);
    // Model appears in both chat_v3 (priority 1) and solo_agent (priority 3);
    // mock upstream rejects chat_v3 with SSE event:error 4001 after metadata, accepts solo_agent.
    seed_upstream_fixture(
        variant,
        serde_json::json!({
            "function_configs": [
                {
                    "function": "chat_v3",
                    "config_info_list": [
                        {"config_name": "Dual-Group-Model", "status": true, "usage": "chat_completion"}
                    ]
                },
                {
                    "function": "solo_agent",
                    "config_info_list": [
                        {"config_name": "Dual-Group-Model", "status": true, "usage": "chat_completion"}
                    ]
                }
            ]
        }),
    );

    let seen_functions: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_ref = seen_functions.clone();
    let mock_app = axum::Router::new().route(
        "/api/agent/v3/llm_utils_chat",
        post(move |body: Bytes| {
            let seen = seen_ref.clone();
            async move {
                let payload: serde_json::Value =
                    serde_json::from_slice(&body).expect("upstream body JSON");
                let func = payload["function"].as_str().unwrap_or("").to_string();
                seen.lock().unwrap().push(func.clone());
                let sse = if func == "chat_v3" {
                    "id:0\nevent:metadata\ndata:{\"trace\":\"m\"}\n\n\
                     id:1\nevent:error\ndata:{\"code\":4001,\"message\":\"param is invalid\"}\n\n"
                } else {
                    "id:0\nevent:metadata\ndata:{\"trace\":\"ok\"}\n\n\
                     id:1\nevent:output\ndata:{\"response\":\"fn-ok\"}\n\n\
                     id:2\nevent:done\ndata:{\"finish_reason\":\"stop\"}}\n\n"
                };
                Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "text/event-stream")
                    .body(Body::from(sse.to_string()))
                    .unwrap()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    let key = create_key(&home, variant);
    let mut state = TraeGatewayState::new(TraeGatewayConfig::default());
    state.upstream = upstream_url.clone();
    let app = router(state);

    // 1. Streaming request: chat_v3 returns metadata + error(4001) -> peek intercepts before headers -> retries solo_agent.
    let stream_resp = app
        .clone()
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"Dual-Group-Model","stream":true,"messages":[{"role":"user","content":"hi"}]}"#,
        ))
        .await
        .expect("streaming request completes");
    assert_eq!(stream_resp.status(), StatusCode::OK);
    let stream_text = body_text(stream_resp).await;
    assert!(
        stream_text.contains("fn-ok"),
        "流式首帧 4001 应无感切换至 solo_agent：{stream_text}"
    );

    // Give background settle task a brief moment to cache solo_agent in resolved_functions.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    // 2. Follow-up non-streaming request: must hit solo_agent directly from runtime cache!
    let agg_resp = app
        .clone()
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"Dual-Group-Model","stream":false,"messages":[{"role":"user","content":"hi2"}]}"#,
        ))
        .await
        .expect("non-streaming request completes");
    assert_eq!(agg_resp.status(), StatusCode::OK);
    let agg_json: serde_json::Value = serde_json::from_str(&body_text(agg_resp).await).unwrap();
    assert_eq!(agg_json["choices"][0]["message"]["content"], "fn-ok");

    let calls = seen_functions.lock().unwrap().clone();
    assert_eq!(
        calls,
        vec!["chat_v3", "solo_agent", "solo_agent"],
        "第一次走 chat_v3 4001 -> 回退 solo_agent；第二次直奔缓存的 solo_agent"
    );
    assert_eq!(
        cooldowns(&home),
        serde_json::json!({}),
        "function 不匹配重试不得惩罚账号进入冷却"
    );

    // 3. Fresh state (uncached): non-streaming request also retries 4001 -> solo_agent cleanly.
    seen_functions.lock().unwrap().clear();
    let mut state2 = TraeGatewayState::new(TraeGatewayConfig::default());
    state2.upstream = upstream_url;
    let app2 = router(state2);
    let fresh_agg = app2
        .oneshot(chat_request(
            Some(&key),
            r#"{"model":"Dual-Group-Model","stream":false,"messages":[{"role":"user","content":"hi3"}]}"#,
        ))
        .await
        .expect("fresh non-streaming request completes");
    assert_eq!(fresh_agg.status(), StatusCode::OK);
    let fresh_json: serde_json::Value = serde_json::from_str(&body_text(fresh_agg).await).unwrap();
    assert_eq!(fresh_json["choices"][0]["message"]["content"], "fn-ok");
    assert_eq!(
        *seen_functions.lock().unwrap(),
        vec!["chat_v3".to_string(), "solo_agent".to_string()],
        "非流式冷启动也应先试 chat_v3 再无感切 solo_agent"
    );
    assert_eq!(cooldowns(&home), serde_json::json!({}));
    let _ = std::fs::remove_dir_all(&home);
}

/// issue #347 第三轮：运行中直接改 `api_gateway.json`（如 `preferred_uid`）应热加载生效，
/// 无需重启；文件被写坏时保留内存现有配置，不回落默认值清空在用设置。
#[tokio::test]
async fn config_file_hot_reload_picks_up_edits_without_restart() {
    let _guard = guard();
    let home = isolated_home("config-hot-reload", &[("uid-a", "jwt-a")]);
    let config_file = home
        .join(".buddy-switch")
        .join("trae")
        .join("api_gateway.json");

    let mut config = TraeGatewayConfig::default();
    config.preferred_uid = "uid-a".to_string();
    config.capture_enabled = true;
    std::fs::write(&config_file, serde_json::to_string_pretty(&config).unwrap())
        .expect("写入初始配置");

    let state = TraeGatewayState::new(TraeGatewayConfig::default());
    let snapshot = state.config_snapshot().await;
    assert_eq!(snapshot.preferred_uid, "uid-a");
    assert!(snapshot.capture_enabled);

    // 运行中直接改文件：`preferred_uid` 换成 uid-b，下一次读快照即生效。
    config.preferred_uid = "uid-b".to_string();
    std::fs::write(&config_file, serde_json::to_string_pretty(&config).unwrap())
        .expect("改写配置文件");
    let snapshot = state.config_snapshot().await;
    assert_eq!(snapshot.preferred_uid, "uid-b");

    // 文件被写坏：保留内存现有配置（不回落默认值），避免坏文件清空在用设置。
    std::fs::write(&config_file, "{not-json").expect("写入损坏配置");
    let snapshot = state.config_snapshot().await;
    assert_eq!(snapshot.preferred_uid, "uid-b");
    assert!(snapshot.capture_enabled);

    let _ = std::fs::remove_dir_all(&home);
}
