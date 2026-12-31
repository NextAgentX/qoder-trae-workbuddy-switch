//! A2 §13.5 供应商**独立端口**运行时管理器（桌面 Tauri 宿主）。
//!
//! 与 server 宿主 `crates/buddy-switch-server/src/dedicated_port.rs` 同构（两宿主不共享
//! 模块，与既有 `gateway_host` / `unified_gateway_host` 双份宿主一致）。职责：
//! 读 core `providers::list`（`enabled && dedicatedPort != null`），为每个供应商在
//! **回环 `127.0.0.1:<port>`** 起独立 axum 监听：
//! - `GET  /v1/models`：只列该供应商台账的裸模型名；
//! - `POST /v1/chat/completions`：统一网关 Key 鉴权（`UnifiedApiKeyStore`）→ Key 模型
//!   白名单 403 → 未知模型 404 → 转发供应商 `baseUrl`（带其自身 apiKey）；
//! - `GET  /health`：免鉴权探活。
//!
//! ## 边界（诚实声明）
//! - 端口纯规划复用 `buddy_switch_gateway::dedicated`；bind 失败只记 `lastPortError`，
//!   不拖垮其它供应商与主应用。
//! - 三.2 起，统一 Key 请求/token 配额经 `KeyActor::check_quota_and_count`（与主统一网关
//!   同一 `KeyUsageStore`、`unified` 作用域）在转发前判定，超限 429 `key.budget_exceeded`；
//!   USD 日/月预算经 `UnifiedGatewayState.budget` 只读判定。SSE 流末复用 B1 公开的
//!   `usage_breakdown_from_sse_tail` 解析 tail 并回写 token/美元（`actor.record_tokens` /
//!   `budget.record_cost_scoped`）；非流式 JSON 由 `record_usage_to_actor` 记账。
//! - 桌面端走 Tauri invoke + 系统保存对话框的既有凭据导出不受本模块影响（本模块只服务
//!   「供应商独立端口」这一本地 OpenAI 兼容入口）。

use std::collections::HashMap;
use std::sync::OnceLock;

use axum::extract::State;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::sync::{Mutex, oneshot};

use buddy_switch_gateway::dedicated;
use buddy_switch_gateway::unified::{
    UnifiedApiKeyRecord, UnifiedApiKeyStore, UnifiedGatewayConfig, UnifiedGatewayState,
};
use buddy_switch_core::modules::{upstream_accounts, upstream_providers};

struct RunningPort {
    port: u16,
    addr: String,
    shutdown: Option<oneshot::Sender<()>>,
    join: Option<tokio::task::JoinHandle<()>>,
    last_error: Option<String>,
    /// 上游账本端口持有的凭据指纹（FNV-1a 64 位 hex）；provider 既有端口为 None。
    /// 凭据覆盖复用同一账号 id 时，对账据此判断旧端口是否需要热重启以换新 token。
    token_fingerprint: Option<String>,
}

impl RunningPort {
    fn error_placeholder(port: u16, error: String) -> Self {
        Self { port, addr: String::new(), shutdown: None, join: None, last_error: Some(error), token_fingerprint: None }
    }

    async fn stop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(join) = self.join.take() {
            let _ = join.await;
        }
    }
}

static MANAGER: OnceLock<Mutex<HashMap<String, RunningPort>>> = OnceLock::new();

fn manager() -> &'static Mutex<HashMap<String, RunningPort>> {
    MANAGER.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 应用 setup 时调用：后台对账一次（失败不阻断启动）。
pub fn spawn_startup() {
    tauri::async_runtime::spawn(async {
        if let Err(error) = sync_all().await {
            eprintln!("[dedicated-port] 启动同步失败：{error}");
        }
    });
}

/// provider save/delete 命令后调用：非阻塞热对账。
pub fn sync_after_mutation() {
    tauri::async_runtime::spawn(async {
        if let Err(error) = sync_all().await {
            eprintln!("[dedicated-port] 变更后同步失败：{error}");
        }
    });
}

/// 读 core 台账并对账（起停 / 重启 / 删除 / 端口变更）。
pub async fn sync_all() -> Result<(), String> {
    // providers::list 内含同步文件 IO，放进 spawn_blocking（与 gateway_providers_list 同纪律）。
    let list = tauri::async_runtime::spawn_blocking(|| {
        buddy_switch_core::modules::providers::list_with_secrets(json!({}))
    })
    .await
    .unwrap_or_else(|_| Ok(json!({ "providers": [] })))
    .unwrap_or_else(|_| json!({ "providers": [] }));

    let providers = list
        .get("providers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut desired: HashMap<String, ProviderInfo> = HashMap::new();
    for provider in &providers {
        let enabled = provider.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let port = provider.get("dedicatedPort").and_then(Value::as_u64).map(|n| n as u16);
        if !enabled {
            continue;
        }
        if let Some(port) = port.filter(|p| (1024..=65535).contains(p)) {
            let id = provider.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            if id.is_empty() {
                continue;
            }
            desired.insert(
                id,
                ProviderInfo {
                    port,
                    base_url: provider.get("baseUrl").and_then(Value::as_str).unwrap_or_default().to_string(),
                    api_key: provider.get("apiKey").and_then(Value::as_str).unwrap_or_default().to_string(),
                    models: provider
                        .get("models")
                        .and_then(Value::as_array)
                        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect())
                        .unwrap_or_default(),
                },
            );
        }
    }

    let mut map = manager().lock().await;

    let mut removed = Vec::new();
    for (id, running) in map.iter_mut() {
        let keep = desired.get(id).is_some_and(|info| info.port == running.port && running.shutdown.is_some());
        if !keep {
            running.stop().await;
            removed.push(id.clone());
        }
    }
    for id in removed {
        map.remove(&id);
    }

    let main_port = UnifiedGatewayConfig::load().port;
    for (id, info) in &desired {
        let already_running = map.get(id).is_some_and(|r| r.shutdown.is_some());
        if already_running {
            continue;
        }
        map.remove(id);

        let mut occupied: Vec<u16> = map.values().map(|r| r.port).collect();
        occupied.push(main_port);
        if let Some(kind) = dedicated::conflict_kind(info.port, &occupied) {
            let reason = match kind {
                "reserved" => format!("端口 {} 是已知网关/代理保留端口", info.port),
                "occupied" => format!("端口 {} 已被其它独立端口占用", info.port),
                other => format!("端口 {} 冲突（{other}）", info.port),
            };
            map.insert(id.clone(), RunningPort::error_placeholder(info.port, reason));
            continue;
        }

        match start_one(id, info.clone()).await {
            Ok(running) => {
                map.insert(id.clone(), running);
            }
            Err(error) => {
                map.insert(id.clone(), RunningPort::error_placeholder(info.port, error));
            }
        }
    }

    // v15 R3：上游账本账号（Kimi / ZCode / Gemini / Copilot / Pi / MiniMax Code 等）独立端口对账。
    sync_upstream().await?;

    Ok(())
}

/// 热重启单个 provider。
pub async fn restart(id: &str) -> Result<Value, String> {
    {
        let mut map = manager().lock().await;
        if let Some(running) = map.get_mut(id) {
            running.stop().await;
            map.remove(id);
        }
    }
    sync_all().await?;
    let snapshot = status_snapshot().await;
    Ok(snapshot.get(id).cloned().unwrap_or_else(|| json!({ "running": false })))
}

/// 状态快照：`{ providerId: { running, port, addr, error? } }`（含上游账本端口）。
pub async fn status_snapshot() -> Value {
    let mut out = serde_json::Map::new();
    {
        let map = manager().lock().await;
        for (id, running) in map.iter() {
            out.insert(
                id.clone(),
                json!({
                    "running": running.shutdown.is_some(),
                    "port": running.port,
                    "addr": running.addr,
                    "error": running.last_error,
                }),
            );
        }
    }
    {
        let upstream = upstream_manager().lock().await;
        for (key, running) in upstream.iter() {
            out.insert(
                key.clone(),
                json!({
                    "running": running.shutdown.is_some(),
                    "port": running.port,
                    "addr": running.addr,
                    "error": running.last_error,
                }),
            );
        }
    }
    Value::Object(out)
}

/// 把运行时状态投影进 `providers::list` 返回值。
pub async fn project_status(list: Value) -> Value {
    let snapshot = status_snapshot().await;
    let mut list = list;
    if let Some(providers) = list.get_mut("providers").and_then(Value::as_array_mut) {
        for provider in providers.iter_mut() {
            let id = provider.get("id").and_then(Value::as_str).unwrap_or_default();
            let status = snapshot.get(id).cloned().unwrap_or_else(|| json!({ "running": false }));
            if let Some(obj) = provider.as_object_mut() {
                obj.insert("dedicatedStatus".to_string(), status);
            }
        }
    }
    list
}

// ---------------------------------------------------------------------------
// Tauri 命令（B4 需补 api/demo/DEMO_READ）
// ---------------------------------------------------------------------------

/// 查询全部供应商独立端口运行状态。
#[tauri::command]
pub async fn dedicated_port_status() -> Result<Value, String> {
    Ok(status_snapshot().await)
}

/// 热重启某个供应商的独立端口监听。
#[tauri::command]
pub async fn dedicated_port_restart(id: String) -> Result<Value, String> {
    restart(&id).await
}

// ---------------------------------------------------------------------------
// 单 provider 监听 + axum router
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ProviderInfo {
    port: u16,
    base_url: String,
    api_key: String,
    models: Vec<String>,
}

#[derive(Clone)]
struct DedicatedState {
    provider_id: String,
    base_url: String,
    api_key: String,
    models: Vec<String>,
    keys: std::sync::Arc<UnifiedApiKeyStore>,
    /// 统一网关共享状态（Key 用量 / 价格 / 预算）。生产由 `unified_gateway::shared_state()`
    /// 注入；测试注入临时 store，避免污染进程级 OnceLock（第五轮任务①）。
    shared: UnifiedGatewayState,
}

async fn start_one(id: &str, info: ProviderInfo) -> Result<RunningPort, String> {
    let addr = format!("127.0.0.1:{}", info.port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .map_err(|error| format!("无法监听 {addr}：端口可能被占用或不可用（{error}）"))?;
    let local_addr = listener.local_addr().map(|a| a.to_string()).unwrap_or(addr);

    let shared = crate::unified_gateway::shared_state();
    let state = DedicatedState {
        provider_id: id.to_string(),
        base_url: info.base_url.clone(),
        api_key: info.api_key.clone(),
        models: info.models.clone(),
        keys: shared.keys.clone(),
        shared,
    };

    let app = Router::new()
        .route("/health", get(health))
        .route("/v1/models", get(list_models))
        .route("/v1/chat/completions", post(chat_completions))
        .with_state(state);

    let (tx, rx) = oneshot::channel::<()>();
    let join = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = rx.await;
            })
            .await;
    });

    Ok(RunningPort {
        port: info.port,
        addr: local_addr,
        shutdown: Some(tx),
        join: Some(join),
        last_error: None,
        token_fingerprint: None,
    })
}

async fn health(State(state): State<DedicatedState>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "dedicated": true,
        "providerId": state.provider_id,
        "models": state.models,
    }))
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|token| !token.is_empty())
}

fn error_response(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "error": { "code": code, "message": message } }))).into_response()
}

#[allow(clippy::result_large_err)]
fn authorize(headers: &HeaderMap, keys: &UnifiedApiKeyStore) -> Result<UnifiedApiKeyRecord, Response> {
    let token = bearer_token(headers).ok_or_else(|| {
        error_response(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "缺少 Authorization: Bearer <统一网关 Key>",
        )
    })?;
    keys.verify(token).ok_or_else(|| {
        error_response(StatusCode::UNAUTHORIZED, "unauthorized", "统一网关 Key 无效或已吊销")
    })
}

async fn list_models(State(state): State<DedicatedState>, headers: HeaderMap) -> Response {
    if let Err(response) = authorize(&headers, &state.keys) {
        return response;
    }
    let data: Vec<Value> = state
        .models
        .iter()
        .map(|model| {
            json!({
                "id": model,
                "object": "model",
                "created": 0,
                "owned_by": state.provider_id,
            })
        })
        .collect();
    Json(json!({ "object": "list", "data": data })).into_response()
}

/// 薄壳专用：把端口启动时快照的供应商字段投影成 `ProviderRuntime`，交给
/// `sources::provider::relay_runtime`（协议选择 / 映射 / SSE / usage 与统一入口同一实现）。
fn provider_runtime_from_state(state: &DedicatedState) -> buddy_switch_core::modules::providers::ProviderRuntime {
    buddy_switch_core::modules::providers::ProviderRuntime {
        id: state.provider_id.clone(),
        name: state.provider_id.clone(),
        enabled: true,
        base_url: state.base_url.clone(),
        api_key: state.api_key.clone(),
        api_format: "openai-chat".to_string(),
        models: state.models.clone(),
        models_url: None,
        slots: Default::default(),
        proxy_url: None,
        model_proxies: None,
        model_filters: None,
        request_headers: None,
        user_agent: None,
        include_non_chat_models: false,
        keys: Vec::new(),
        routing: None,
        ..Default::default()
    }
}

async fn chat_completions(
    State(state): State<DedicatedState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let record = match authorize(&headers, &state.keys) {
        Ok(record) => record,
        Err(response) => return response,
    };

    let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let model = parsed.get("model").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if model.is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "bad_request", "请求体缺少 model 字段");
    }
    // 空模型表 ⇒ 直通（与上游端口 / 统一入口同口径：目录只是发现手段，不按目录存在性拒绝）。
    if !state.models.is_empty() && !state.models.iter().any(|m| m == &model) {
        return error_response(
            StatusCode::NOT_FOUND,
            "model_not_found",
            &format!("该独立端口未提供模型「{model}」（裸模型名须与供应商台账一致）"),
        );
    }
    if !record.models.is_empty() && !record.models.iter().any(|m| m == &model) {
        return error_response(
            StatusCode::FORBIDDEN,
            "forbidden",
            "当前统一网关 Key 未被授权使用该模型",
        );
    }

    let shared = state.shared.clone();
    let actor = buddy_switch_gateway::apikey::KeyActor::new(
        record.id.clone(),
        record.policy(),
        shared.key_usage.clone(),
        "unified",
    );
    let _permit = match buddy_switch_gateway::sources::gate_before_request(&actor, &shared) {
        Ok(permit) => permit,
        Err(rejected) => {
            return error_response(rejected.status, "key.budget_exceeded", &rejected.message);
        }
    };

    let runtime = provider_runtime_from_state(&state);
    match buddy_switch_gateway::sources::provider::relay_runtime(
        &shared,
        &runtime,
        buddy_switch_gateway::sources::InboundProtocol::Chat,
        &headers,
        body,
        &model,
        &actor,
    )
    .await
    {
        Ok(response) => response,
        Err(error) => error_response(error.status, &error.code, &error.message),
    }
}

/// 测试专用：非流式 JSON 响应解析出的 token 用量（旧独立端口测试用，生产改用 sources::provider 统一管线）。
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct NonStreamUsage {
    input: u64,
    output: u64,
    cached: u64,
}

/// 测试专用：从非流式 JSON 响应体解析 usage；无 usage / 解析失败 / input+output 全 0 时返回 `None`。
#[cfg(test)]
fn parse_non_stream_usage(bytes: &[u8]) -> Option<NonStreamUsage> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let usage = value.get("usage")?;
    let input = usage
        .get("prompt_tokens")
        .or_else(|| usage.get("input_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output = usage
        .get("completion_tokens")
        .or_else(|| usage.get("output_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cached = usage
        .get("prompt_tokens_details")
        .and_then(|details| details.get("cached_tokens"))
        .or_else(|| {
            usage
                .get("input_tokens_details")
                .and_then(|details| details.get("cached_tokens"))
        })
        .and_then(Value::as_u64)
        .unwrap_or(0);
    (input > 0 || output > 0).then_some(NonStreamUsage {
        input,
        output,
        cached,
    })
}

/// 测试专用：把解析出的 token 用量记入统一 Key 账本。
#[cfg(test)]
fn record_usage_to_actor(
    actor: &buddy_switch_gateway::apikey::KeyActor,
    bytes: &[u8],
    now_ms: i64,
) -> Option<NonStreamUsage> {
    let usage = parse_non_stream_usage(bytes)?;
    let total = usage.input.saturating_add(usage.output);
    if total > 0 {
        actor.record_tokens(total, now_ms);
    }
    Some(usage)
}

/// 测试专用：SSE tail 滚动缓冲上限（超 128KB 只保留末 64KB，与主网关同口径）。
#[cfg(test)]
const SSE_TAIL_MAX: usize = 128 * 1024;
#[cfg(test)]
const SSE_TAIL_KEEP: usize = 64 * 1024;

/// 测试专用：把一个 SSE chunk 追加进 tail，超限时按字符边界截断保留末段。
#[cfg(test)]
fn append_sse_tail(tail: &mut String, chunk: &str) {
    tail.push_str(chunk);
    if tail.len() > SSE_TAIL_MAX {
        let mut start = tail.len().saturating_sub(SSE_TAIL_KEEP);
        while !tail.is_char_boundary(start) {
            start += 1;
        }
        *tail = tail[start..].to_string();
    }
}

/// 测试专用：流末 SSE tail → 复用公开解析；total>0 时记 token。
#[cfg(test)]
fn record_sse_tail_usage(
    actor: &buddy_switch_gateway::apikey::KeyActor,
    tail: &str,
    now_ms: i64,
) -> Option<buddy_switch_gateway::unified::SseUsageBreakdown> {
    let usage = buddy_switch_gateway::unified::usage_breakdown_from_sse_tail(tail)?;
    if usage.total > 0 {
        actor.record_tokens(usage.total, now_ms);
    }
    Some(usage)
}
// ---------------------------------------------------------------------------
// 上游账本 2API 监听（v15 R3）：读 `upstream_accounts` 启用凭据 + `adapter_for`，
// 从 57910 起分配独立回环端口；转发走 core relay 协议转换（OpenAI / Anthropic / Gemini）。
// ---------------------------------------------------------------------------

/// 上游账本独立端口首选区间（区别现有 57896 豆包 / 57897 Loomy / 57898 小浣熊）。
const UPSTREAM_PORT_START: u16 = 57910;
const UPSTREAM_PORT_END: u16 = 57929;

static UPSTREAM_MANAGER: OnceLock<Mutex<HashMap<String, RunningPort>>> = OnceLock::new();

fn upstream_manager() -> &'static Mutex<HashMap<String, RunningPort>> {
    UPSTREAM_MANAGER.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Clone)]
struct UpstreamState {
    /// 统一网关命名空间 id（账号的 `scope`，如 `kimi-cn`）—— 决策台账用。
    source_id: String,
    agent_id: String,
    account_id: String,
    adapter: upstream_providers::UpstreamAdapter,
    token: String,
    /// 账号的 OAuth 秘密封装（JSON 文本，如 copilot 的 `{"domain":"ghe.example.com"}`）：
    /// 由 `relay_fixed` 透传给 `AccountRuntime.secret_envelope`，供 GHES 域解析 token 端点。
    secret_envelope: Option<String>,
    models: Vec<String>,
    keys: std::sync::Arc<UnifiedApiKeyStore>,
    shared: UnifiedGatewayState,
}

fn upstream_key(agent_id: &str, account_id: &str) -> String {
    format!("upstream:{agent_id}:{account_id}")
}

/// 凭据指纹：FNV-1a 64 位 hex（稳定、无外部依赖）；仅用于对账判断 token 是否变化，不泄露 token。
fn token_fingerprint(token: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in token.as_bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// 读账本启用凭据，构造期望的上游监听清单；无上游 base 的 planned / 未配置 config 客户端不起端口。
fn desired_upstream() -> HashMap<String, UpstreamState> {
    let mut out = HashMap::new();
    let shared = crate::unified_gateway::shared_state();
    // 账号运行时视图：作用域（`kimi-cn` 等，供薄壳查 `gateway_sources::resolve(source_id)`）+
    // OAuth `secret_envelope`（copilot GHES 域等，传给 `relay_fixed` → `AccountRuntime`）。
    let accounts: HashMap<String, upstream_accounts::AccountRuntime> =
        upstream_accounts::runtime_accounts()
            .into_iter()
            .map(|account| (account.id.clone(), account))
            .collect();
    for (account_id, agent_id, token) in upstream_accounts::list_enabled_credentials() {
        let Some(adapter) = upstream_providers::adapter_for(&agent_id) else {
            continue;
        };
        if adapter.base_url.is_none() {
            continue;
        }
        let models = adapter.models.clone();
        let secret_envelope = accounts
            .get(&account_id)
            .and_then(|account| account.secret_envelope.clone());
        let source_id = accounts
            .get(&account_id)
            .map(|account| account.scope.clone())
            .filter(|scope| buddy_switch_core::modules::gateway_sources::resolve(scope).is_some())
            .unwrap_or_else(|| {
                upstream_providers::registry()
                    .into_iter()
                    .find(|meta| meta.id == agent_id)
                    .and_then(|meta| meta.account_scopes.into_iter().next())
                    .unwrap_or_default()
            });
        out.insert(
            upstream_key(&agent_id, &account_id),
            UpstreamState {
                source_id,
                agent_id: agent_id.clone(),
                account_id: account_id.clone(),
                adapter,
                token,
                secret_envelope,
                models,
                keys: shared.keys.clone(),
                shared: shared.clone(),
            },
        );
    }
    out
}

/// 在 57910-57929 内找一个既未被占用、也非已知保留的端口。
fn allocate_upstream_port(occupied: &[u16]) -> Option<u16> {
    let main_port = UnifiedGatewayConfig::load().port;
    let mut occupied = occupied.to_vec();
    occupied.push(main_port);
    for port in UPSTREAM_PORT_START..=UPSTREAM_PORT_END {
        if occupied.contains(&port) || dedicated::is_reserved_port(port) {
            continue;
        }
        return Some(port);
    }
    None
}

async fn start_upstream(state: UpstreamState, port: u16) -> Result<RunningPort, String> {
    let addr = format!("127.0.0.1:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .map_err(|error| format!("无法监听 {addr}：端口可能被占用或不可用（{error}）"))?;
    let local_addr = listener.local_addr().map(|a| a.to_string()).unwrap_or(addr);

    // `.with_state(state)` 会按值移动 state，指纹先取出。
    let token_fingerprint = Some(token_fingerprint(&state.token));
    let app = Router::new()
        .route("/health", get(upstream_health))
        .route("/v1/models", get(upstream_models))
        .route("/v1/chat/completions", post(upstream_chat))
        .with_state(state);

    let (tx, rx) = oneshot::channel::<()>();
    let join = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = rx.await;
            })
            .await;
    });

    Ok(RunningPort {
        port,
        addr: local_addr,
        shutdown: Some(tx),
        join: Some(join),
        last_error: None,
        token_fingerprint,
    })
}

/// 对账上游账本监听：停掉已删除/停用账号的端口，为新启用账号起端口。
#[allow(clippy::unnecessary_get_then_check)]
async fn sync_upstream() -> Result<(), String> {
    let desired = desired_upstream();
    let mut map = upstream_manager().lock().await;

    let mut removed = Vec::new();
    for (key, running) in map.iter_mut() {
        if desired.get(key).is_none() {
            running.stop().await;
            removed.push(key.clone());
        }
    }
    for key in removed {
        map.remove(&key);
    }

    let occupied: Vec<u16> = map.values().map(|r| r.port).collect();
    for (key, state) in desired {
        let desired_fp = Some(token_fingerprint(&state.token));
        // 凭据覆盖复用同一账号 id 时，旧端口仍持有旧 token；指纹不一致 ⇒ 停掉重启换新凭据。
        if let Some(running) = map.get(&key) {
            if running.shutdown.is_some() && running.token_fingerprint == desired_fp {
                continue;
            }
            if let Some(mut old) = map.remove(&key) {
                old.stop().await;
            }
        }
        let Some(port) = allocate_upstream_port(&occupied) else {
            map.insert(
                key,
                RunningPort::error_placeholder(0, "无可用上游端口（57910-57929 已占或被保留）".into()),
            );
            continue;
        };
        match start_upstream(state, port).await {
            Ok(running) => {
                map.insert(key, running);
            }
            Err(error) => {
                map.insert(key, RunningPort::error_placeholder(port, error));
            }
        }
    }
    Ok(())
}

async fn upstream_health(State(state): State<UpstreamState>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "upstream": true,
        "agentId": state.agent_id,
        "models": state.models,
    }))
}

async fn upstream_models(State(state): State<UpstreamState>, headers: HeaderMap) -> Response {
    if let Err(response) = authorize(&headers, &state.keys) {
        return response;
    }
    let data: Vec<Value> = state
        .models
        .iter()
        .map(|model| {
            json!({
                "id": model,
                "object": "model",
                "created": 0,
                "owned_by": state.agent_id,
            })
        })
        .collect();
    Json(json!({ "object": "list", "data": data })).into_response()
}

async fn upstream_chat(
    State(state): State<UpstreamState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let record = match authorize(&headers, &state.keys) {
        Ok(record) => record,
        Err(response) => return response,
    };

    let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let model = parsed
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if model.is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "bad_request", "请求体缺少 model 字段");
    }
    if !state.models.is_empty() && !state.models.iter().any(|m| m == &model) {
        return error_response(
            StatusCode::NOT_FOUND,
            "model_not_found",
            &format!("该上游端口未提供模型「{model}」"),
        );
    }
    if !record.models.is_empty() && !record.models.iter().any(|m| m == &model) {
        return error_response(
            StatusCode::FORBIDDEN,
            "forbidden",
            "当前统一网关 Key 未被授权使用该模型",
        );
    }

    let shared = state.shared.clone();
    let actor = buddy_switch_gateway::apikey::KeyActor::new(
        record.id.clone(),
        record.policy(),
        shared.key_usage.clone(),
        "unified",
    );
    let _permit = match buddy_switch_gateway::sources::gate_before_request(&actor, &shared) {
        Ok(permit) => permit,
        Err(rejected) => {
            return error_response(rejected.status, "key.budget_exceeded", &rejected.message);
        }
    };

    match buddy_switch_gateway::sources::upstream::relay_fixed(
        &shared,
        &state.source_id,
        &state.agent_id,
        &state.account_id,
        &state.token,
        state.secret_envelope.as_deref(),
        &state.adapter,
        buddy_switch_gateway::sources::InboundProtocol::Chat,
        &headers,
        body,
        &model,
        &actor,
    )
    .await
    {
        Ok(response) => response,
        Err(error) => {
            // 兼容旧独立端口信封：上游 401/403 → 401 `auth`；4xx 客户端错误保留原状态码；
            // 其余（5xx / 网络 / 候选耗尽）沿用 `upstream_error`。
            if error.code == "upstream_account_unauthorized"
                || error.code == "upstream_account_suspended"
            {
                return error_response(StatusCode::UNAUTHORIZED, "auth", &error.message);
            }
            let code =
                if error.status.is_client_error() && error.status != StatusCode::TOO_MANY_REQUESTS {
                    error.code.as_str()
                } else {
                    "upstream_error"
                };
            error_response(error.status, code, &error.message)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buddy_switch_core::modules::upstream_relay::plan_request;
    use buddy_switch_gateway::apikey::{
        quota_verdict_for_policy, KeyActor, KeyPolicy, QuotaMode, QuotaPeriod, QuotaUnit,
        QuotaVerdict, ScopeMode,
    };

    fn limited_policy(limit: u64) -> KeyPolicy {
        KeyPolicy {
            quota_mode: QuotaMode::Limited,
            quota_limit: limit,
            quota_unit: QuotaUnit::Request,
            quota_period: QuotaPeriod::Daily,
            scope_mode: ScopeMode::All,
            scope_accounts: Vec::new(),
            scope_groups: Vec::new(),
            ..KeyPolicy::default()
        }
    }

    #[test]
    fn unlimited_key_passes_quota_verdict() {
        let policy = KeyPolicy::default();
        assert!(matches!(quota_verdict_for_policy(&policy, 999), QuotaVerdict::Ok));
    }

    #[test]
    fn limited_key_at_limit_is_exceeded() {
        let policy = limited_policy(10);
        assert!(matches!(quota_verdict_for_policy(&policy, 9), QuotaVerdict::Ok));
        assert!(matches!(
            quota_verdict_for_policy(&policy, 10),
            QuotaVerdict::Exceeded { .. }
        ));
    }

    /// 非流式 JSON 成功响应：input+output token 记入同一 `unified` 账本（cached 一并解析）。
    #[test]
    fn non_stream_json_usage_records_tokens_to_unified_ledger() {
        let path = std::env::temp_dir().join(format!(
            "dp-usage-tauri-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = std::sync::Arc::new(buddy_switch_gateway::key_usage::KeyUsageStore::new(
            path.clone(),
        ));
        let policy = KeyPolicy::default();
        let actor = KeyActor::new("k1", policy.clone(), store.clone(), "unified");
        let body = br#"{"usage":{"prompt_tokens":100,"completion_tokens":50,"total_tokens":150,"prompt_tokens_details":{"cached_tokens":20}}}"#;
        let usage = record_usage_to_actor(&actor, body, 1_700_000_000_000)
            .expect("应解析出 usage");
        assert_eq!(usage.input, 100);
        assert_eq!(usage.output, 50);
        assert_eq!(usage.cached, 20);
        assert_eq!(
            store.used_for("k1", QuotaUnit::Token, policy.quota_period, 1_700_000_000_000),
            150
        );
        let _ = std::fs::remove_file(&path);
    }

    /// 无 usage 字段 / usage 全 0：不解析、不写 0 样本、不外推。
    #[test]
    fn non_stream_without_usage_does_not_extrapolate() {
        let path = std::env::temp_dir().join(format!(
            "dp-usage-tauri-none-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = std::sync::Arc::new(buddy_switch_gateway::key_usage::KeyUsageStore::new(
            path.clone(),
        ));
        let policy = KeyPolicy::default();
        let actor = KeyActor::new("k1", policy.clone(), store.clone(), "unified");
        let now = 1_700_000_000_000;
        assert!(record_usage_to_actor(&actor, br#"{"id":"x","choices":[]}"#, now).is_none());
        assert!(record_usage_to_actor(
            &actor,
            br#"{"usage":{"prompt_tokens":0,"completion_tokens":0}}"#,
            now
        )
        .is_none());
        assert_eq!(store.used_for("k1", QuotaUnit::Token, policy.quota_period, now), 0);
        let _ = std::fs::remove_file(&path);
    }

    /// 第四轮任务②a：SSE tail 滚动缓冲——跨 chunk 拼接，超 128KB 只留末 64KB。
    #[test]
    fn sse_tail_appends_across_chunks_and_rolls_over() {
        let mut tail = String::new();
        append_sse_tail(&mut tail, "data: {\"usage\":{\"prompt_tokens\":1");
        append_sse_tail(&mut tail, "0,\"completion_tokens\":5}}\n");
        assert!(tail.contains("\"prompt_tokens\":10"), "跨 chunk 必须拼回: {tail}");

        let big = "x".repeat(200_000);
        append_sse_tail(&mut tail, &big);
        assert_eq!(tail.len(), SSE_TAIL_KEEP, "超上限后只保留末 64KB");
        assert!(tail.ends_with('x'));
    }

    /// SSE 末帧 usage（OpenAI chat 形状，跨 chunk）经 B1 解析后记 token 到 unified 账本。
    #[test]
    fn sse_tail_usage_records_tokens_to_unified_ledger() {
        let path = std::env::temp_dir().join(format!(
            "dp-sse-tauri-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = std::sync::Arc::new(buddy_switch_gateway::key_usage::KeyUsageStore::new(
            path.clone(),
        ));
        let policy = KeyPolicy::default();
        let actor = KeyActor::new("k1", policy.clone(), store.clone(), "unified");
        let now = 1_700_000_000_000;

        let mut tail = String::new();
        append_sse_tail(
            &mut tail,
            "data: {\"id\":\"1\",\"choices\":[],\"usage\":{\"prompt_tokens\":100,\"completion_tokens\":50,\"total_tokens\":150,\"prompt_tokens_details\":{\"cached_tokens\":20}}}\n\n",
        );
        let usage = record_sse_tail_usage(&actor, &tail, now).expect("应解析出 SSE usage");
        assert_eq!(usage.prompt, 100);
        assert_eq!(usage.completion, 50);
        assert_eq!(usage.cached, 20);
        assert_eq!(usage.total, 150);
        assert_eq!(
            store.used_for("k1", QuotaUnit::Token, policy.quota_period, now),
            150
        );
        let _ = std::fs::remove_file(&path);
    }

    /// 无 usage 事件 / usage 全 0（B1 返回 None）：不解析、不写 0 样本。
    #[test]
    fn sse_tail_without_usage_does_not_record() {
        let path = std::env::temp_dir().join(format!(
            "dp-sse-tauri-none-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = std::sync::Arc::new(buddy_switch_gateway::key_usage::KeyUsageStore::new(
            path.clone(),
        ));
        let policy = KeyPolicy::default();
        let actor = KeyActor::new("k1", policy.clone(), store.clone(), "unified");
        let now = 1_700_000_000_000;

        let mut tail = String::new();
        append_sse_tail(&mut tail, "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n");
        assert!(record_sse_tail_usage(&actor, &tail, now).is_none());

        let zero = "data: {\"usage\":{\"prompt_tokens\":0,\"completion_tokens\":0}}\n";
        assert!(record_sse_tail_usage(&actor, zero, now).is_none());
        assert_eq!(
            store.used_for("k1", QuotaUnit::Token, policy.quota_period, now),
            0
        );
        let _ = std::fs::remove_file(&path);
    }

    // =======================================================================
    // 第五轮任务①：tauri 宿主 dedicated_port「真实 HTTP 转发」集成测试
    //
    // 与 server 宿主同构：起 127.0.0.1:0 mock 上游（真实 TCP/HTTP），直接驱动
    // `chat_completions`（DedicatedState 注入临时 UnifiedGatewayState），覆盖
    // 429 配额、OpenAI / Responses 非流式 usage、SSE 流末账本与字节透传。
    // 未收录模型 USD 由 SharedPrices::cost_usd 返回 0（任务②c，不臆造）。
    // =======================================================================

    async fn spawn_mock_upstream(body: Vec<u8>, content_type: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let content_type = content_type.to_string();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock upstream");
        let addr = listener.local_addr().expect("local addr");
        let base = format!("http://{addr}");
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = vec![0u8; 16384];
                let mut n = 0usize;
                for _ in 0..8 {
                    match tokio::time::timeout(
                        std::time::Duration::from_millis(200),
                        stream.read(&mut buf[n..]),
                    )
                    .await
                    {
                        Ok(Ok(got)) if got > 0 => {
                            n += got;
                            if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
                let _ = stream.flush().await;
            }
        });
        base
    }

    struct DpFixture {
        state: DedicatedState,
        shared: buddy_switch_gateway::unified::UnifiedGatewayState,
        key_id: String,
        plaintext: String,
        _dir: std::path::PathBuf,
    }

    fn build_fixture(quota: Option<(&str, u64)>) -> DpFixture {
        let dir = std::env::temp_dir().join(format!(
            "dp-http-tauri-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create fixture dir");
        let keys_path = dir.join("keys.json");
        let usage_path = dir.join("usage.json");

        let keys_store = std::sync::Arc::new(UnifiedApiKeyStore::new(keys_path.clone()));
        let shared = buddy_switch_gateway::unified::UnifiedGatewayState::with_parts(
            UnifiedGatewayConfig::default(),
            UnifiedApiKeyStore::new(keys_path.clone()),
            buddy_switch_gateway::key_usage::KeyUsageStore::new(usage_path.clone()),
        );

        let ns = buddy_switch_gateway::unified::known_ids()
            .first()
            .cloned()
            .unwrap_or_else(|| "wb".to_string());
        let (record, plaintext) = keys_store
            .create_with_key(
                "dp-test-tauri".to_string(),
                vec![ns],
                None,
                Some("sk-uni-test-fixed-key".to_string()),
            )
            .expect("create test key");
        if let Some((mode, limit)) = quota {
            set_key_quota(&keys_path, &record.id, mode, limit);
        }

        let state = DedicatedState {
            provider_id: "prov-test".to_string(),
            base_url: String::new(),
            api_key: "upstream-key".to_string(),
            models: vec!["m1".to_string()],
            keys: keys_store,
            shared: shared.clone(),
        };
        DpFixture {
            state,
            shared,
            key_id: record.id,
            plaintext,
            _dir: dir,
        }
    }

    fn set_key_quota(path: &std::path::Path, key_id: &str, mode: &str, limit: u64) {
        let text = std::fs::read_to_string(path).expect("read keys");
        let mut records: Vec<Value> = serde_json::from_str(&text).expect("parse keys");
        for record in records.iter_mut() {
            if record["id"].as_str() == Some(key_id) {
                // 落盘台账为 snake_case 字段（枚举值本身经 rename_all=camelCase）。
                record["quota_mode"] = json!(mode);
                record["quota_limit"] = json!(limit);
                record["quota_unit"] = json!("request");
                record["quota_period"] = json!("daily");
            }
        }
        std::fs::write(path, serde_json::to_string_pretty(&records).unwrap()).expect("write keys");
    }

    async fn call_handler(fx: &DpFixture, base_url: &str, body: Value) -> Response {
        let mut state = fx.state.clone();
        state.base_url = base_url.to_string();
        let headers = HeaderMap::from_iter([(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {}", fx.plaintext).parse().unwrap(),
        )]);
        let bytes = axum::body::Bytes::from(serde_json::to_vec(&body).unwrap());
        chat_completions(axum::extract::State(state), headers, bytes).await
    }

    fn used_tokens(fx: &DpFixture, now: i64) -> u64 {
        let record = fx.state.keys.verify(&fx.plaintext).expect("verify key");
        let period = record.policy().quota_period;
        fx.shared
            .key_usage
            .used_for(&fx.key_id, QuotaUnit::Token, period, now)
    }

    fn openai_usage_body() -> Vec<u8> {
        br#"{"id":"chatcmpl-1","object":"chat.completion","choices":[{"index":0,"message":{"role":"assistant","content":"hi"},"finish_reason":"stop"}],"usage":{"prompt_tokens":100,"completion_tokens":50,"total_tokens":150,"prompt_tokens_details":{"cached_tokens":20}}}"#.to_vec()
    }

    #[tokio::test]
    async fn http_forward_quota_exceeded_returns_429_code() {
        let fx = build_fixture(Some(("limited", 1)));
        let base = spawn_mock_upstream(openai_usage_body(), "application/json").await;
        let body = json!({ "model": "m1", "messages": [{"role": "user", "content": "hi"}] });

        let first = call_handler(&fx, &base, body.clone()).await;
        assert_eq!(first.status(), StatusCode::OK, "首次请求应放行: {:?}", first.status());

        let second = call_handler(&fx, &base, body).await;
        assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
        let bytes = axum::body::to_bytes(second.into_body(), usize::MAX).await.unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["error"]["code"], json!("key.budget_exceeded"));
    }

    #[tokio::test]
    async fn http_forward_non_stream_openai_usage_records_and_passthrough() {
        let fx = build_fixture(None);
        let upstream = openai_usage_body();
        let base = spawn_mock_upstream(upstream.clone(), "application/json").await;
        let resp = call_handler(
            &fx,
            &base,
            json!({ "model": "m1", "messages": [{"role": "user", "content": "hi"}] }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        assert_eq!(bytes, upstream, "非流式响应体必须原样透传");
        let now = buddy_switch_core::modules::config::now_ms();
        assert_eq!(used_tokens(&fx, now), 150);
    }

    #[tokio::test]
    async fn http_forward_non_stream_responses_usage_records() {
        let fx = build_fixture(None);
        let upstream = br#"{"id":"resp_1","object":"response","status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"hi"}]}],"usage":{"input_tokens":80,"output_tokens":40,"total_tokens":120}}"#.to_vec();
        let base = spawn_mock_upstream(upstream.clone(), "application/json").await;
        let resp = call_handler(
            &fx,
            &base,
            json!({ "model": "m1", "input": "hi" }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        assert_eq!(bytes, upstream);
        let now = buddy_switch_core::modules::config::now_ms();
        assert_eq!(used_tokens(&fx, now), 120);
    }

    #[tokio::test]
    async fn http_forward_sse_usage_records_and_passthrough() {
        let fx = build_fixture(None);
        let upstream = b"data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n\
data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"choices\":[],\"usage\":{\"prompt_tokens\":100,\"completion_tokens\":50,\"total_tokens\":150,\"prompt_tokens_details\":{\"cached_tokens\":20}}}\n\n\
data: [DONE]\n\n"
            .to_vec();
        let base = spawn_mock_upstream(upstream.clone(), "text/event-stream").await;
        let resp = call_handler(
            &fx,
            &base,
            json!({ "model": "m1", "stream": true, "messages": [{"role": "user", "content": "hi"}] }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        assert_eq!(bytes.len(), upstream.len(), "SSE 字节长度不得改变");
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("[DONE]"), "SSE 末帧必须透传: {text}");
        assert!(text.contains("prompt_tokens"), "SSE usage 帧必须透传: {text}");
        let now = buddy_switch_core::modules::config::now_ms();
        assert_eq!(used_tokens(&fx, now), 150);
    }

    // =======================================================================
    // 第五轮任务②（tauri）：v4 modelOverrides 覆盖价断言（复用任务①真实 HTTP 夹具）
    // =======================================================================

    /// 临时把 `BUDDY_SWITCH_HOME` 指向夹具目录；drop 还原（调用方须持 crate::TEST_HOME_LOCK）。
    struct DpHomeGuard {
        prev: Option<String>,
    }

    impl Drop for DpHomeGuard {
        fn drop(&mut self) {
            match &self.prev {
                Some(value) => std::env::set_var(
                    buddy_switch_core::modules::config::BUDDY_SWITCH_HOME_ENV,
                    value,
                ),
                None => std::env::remove_var(
                    buddy_switch_core::modules::config::BUDDY_SWITCH_HOME_ENV,
                ),
            }
        }
    }

    /// 非流式 JSON：input 1M tokens × 覆盖 inputPer1M=2.5 → 2.5 USD 入预算账。
    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn http_forward_v4_override_price_non_stream_records_usd() {
        let _env_lock = crate::TEST_HOME_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let model = "dp-override-tauri";
        let mut fx = build_fixture(None);
        let home = fx._dir.clone();
        let prev = std::env::var(buddy_switch_core::modules::config::BUDDY_SWITCH_HOME_ENV).ok();
        std::env::set_var(
            buddy_switch_core::modules::config::BUDDY_SWITCH_HOME_ENV,
            &home,
        );
        let _guard = DpHomeGuard { prev };

        // 写 <home>/.buddy-switch/v4-policies.json 的 pricing.modelOverrides。
        let policy_dir = home.join(".buddy-switch");
        std::fs::create_dir_all(&policy_dir).unwrap();
        let policies = json!({
            "pricing": { "modelOverrides": {
                model: { "inputPer1M": 2.5, "outputPer1M": 8.0, "cachedPer1M": 2.5 }
            }}
        });
        std::fs::write(
            policy_dir.join("v4-policies.json"),
            serde_json::to_vec_pretty(&policies).unwrap(),
        )
        .unwrap();

        // 注入独立预算账本 + 从隔离 home 加载的覆盖价表（避免进程级 OnceLock 串扰）。
        fx.state.shared.budget = std::sync::Arc::new(
            buddy_switch_gateway::key_budget::BudgetStore::new(home.join("key_budgets.json")),
        );
        fx.state.shared.prices =
            std::sync::Arc::new(buddy_switch_gateway::state::SharedPrices::from_file());
        fx.state.models = vec![model.to_string()];

        let upstream = br#"{"id":"c1","object":"chat.completion","choices":[{"index":0,"message":{"role":"assistant","content":"hi"},"finish_reason":"stop"}],"usage":{"prompt_tokens":1000000,"completion_tokens":0,"total_tokens":1000000}}"#.to_vec();
        let base = spawn_mock_upstream(upstream, "application/json").await;
        let resp = call_handler(
            &fx,
            &base,
            json!({ "model": model, "messages": [{"role": "user", "content": "hi"}] }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        let policy = buddy_switch_core::modules::pricing::BudgetPolicy {
            windows: Vec::new(),
            daily_usd: None,
            monthly_usd: None,
            max_concurrency: None,
        };
        let spent = fx
            .state
            .shared
            .budget
            .snapshot_scoped("unified", &fx.key_id, &policy)
            .spent_today;
        assert!((spent - 2.5).abs() < 1e-6, "覆盖价 input 1M×2.5 应=2.5 USD，实际 {spent}");
    }

    // =======================================================================
    // v15 R3 第三轮：上游账本 2API 监听真实闭环集成测试
    //
    // 起真实 127.0.0.1 端口（`start_upstream`），用 reqwest 带统一 Key 打
    // `/v1/chat/completions`；本机 mock 上游记录收到的 method/path/headers/body，
    // 校验协议转换后的形状（URL/鉴权头/body），并校验回包归一化到 OpenAI 形状。
    // 全程不依赖外网。

    #[derive(Clone, Default)]
    struct RecordedRequest {
        method: String,
        path: String,
        headers: HashMap<String, String>,
        body: Value,
    }

    /// 记录请求的本机 mock 上游。`respond` 返回 `(HTTP 状态, Content-Type, 响应体)`。
    async fn spawn_recording_mock(
        respond: impl Fn() -> (u16, &'static str, Vec<u8>) + Send + 'static,
    ) -> (String, std::sync::Arc<tokio::sync::Mutex<Option<RecordedRequest>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let recorded = std::sync::Arc::new(tokio::sync::Mutex::new(None::<RecordedRequest>));
        let recorder = recorded.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock upstream");
        let addr = listener.local_addr().expect("local addr");
        let base = format!("http://{addr}");
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = vec![0u8; 16384];
                let mut n = 0usize;
                for _ in 0..8 {
                    match tokio::time::timeout(
                        std::time::Duration::from_millis(200),
                        stream.read(&mut buf[n..]),
                    )
                    .await
                    {
                        Ok(Ok(got)) if got > 0 => {
                            n += got;
                            if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let (method, path) = head
                    .split_once(' ')
                    .map(|(m, rest)| {
                        (
                            m.to_string(),
                            rest.split(' ').next().unwrap_or("").to_string(),
                        )
                    })
                    .unwrap_or_default();
                let mut headers = HashMap::new();
                for line in head.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        headers.insert(k.trim().to_lowercase(), v.trim().to_string());
                    }
                }
                // 头部之后可能已缓冲了部分 body，先保留，再从流里读满 Content-Length。
                let head_bytes = &buf[..n];
                let head_end = if let Some(pos) = head_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    pos + 4
                } else if let Some(pos) = head_bytes.windows(2).position(|w| w == b"\n\n") {
                    pos + 2
                } else {
                    n
                };
                let content_length = headers
                    .get("content-length")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0);
                let mut body_bytes: Vec<u8> = head_bytes[head_end..].to_vec();
                while body_bytes.len() < content_length {
                    let mut chunk = vec![0u8; content_length - body_bytes.len()];
                    match tokio::time::timeout(
                        std::time::Duration::from_millis(200),
                        stream.read(&mut chunk),
                    )
                    .await
                    {
                        Ok(Ok(got)) if got > 0 => body_bytes.extend_from_slice(&chunk[..got]),
                        _ => break,
                    }
                }
                let body: Value = serde_json::from_slice(&body_bytes).unwrap_or(Value::Null);
                *recorder.lock().await = Some(RecordedRequest {
                    method,
                    path,
                    headers,
                    body,
                });

                let (status, ctype, body_out) = respond();
                let head_out = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body_out.len()
                );
                let _ = stream.write_all(head_out.as_bytes()).await;
                let _ = stream.write_all(&body_out).await;
                let _ = stream.flush().await;
            }
        });
        (base, recorded)
    }

    fn test_adapter(protocol: &str, base: &str, model: &str) -> upstream_providers::UpstreamAdapter {
        upstream_providers::UpstreamAdapter {
            protocol: protocol.to_string(),
            base_url: Some(base.to_string()),
            auth_header: "Authorization".to_string(),
            auth_scheme: Some("Bearer".to_string()),
            models: vec![model.to_string()],
        }
    }

    fn build_upstream_state(
        fx: &DpFixture,
        agent_id: &str,
        adapter: upstream_providers::UpstreamAdapter,
    ) -> UpstreamState {
        let models = adapter.models.clone();
        UpstreamState {
            source_id: "kimi-cn".to_string(),
            agent_id: agent_id.to_string(),
            account_id: "acc-test".to_string(),
            adapter,
            token: "up-secret".to_string(),
            secret_envelope: None,
            models,
            keys: fx.state.keys.clone(),
            shared: fx.shared.clone(),
        }
    }

    /// 起真实上游监听端口，带统一 Key 发 chat/completions，返回归一化响应。
    async fn call_upstream(fx: &DpFixture, state: UpstreamState, body: Value) -> Response {
        let running = start_upstream(state, 0).await.expect("bind upstream port");
        let addr = running.addr.clone();
        let resp = reqwest::Client::new()
            .post(format!("http://{addr}/v1/chat/completions"))
            .bearer_auth(&fx.plaintext)
            .json(&body)
            .send()
            .await
            .expect("upstream chat request");
        let status = resp.status();
        let bytes = resp.bytes().await.expect("upstream response bytes");
        Response::builder()
            .status(status)
            .body(axum::body::Body::from(bytes))
            .expect("build response")
    }

    async fn take_recorded(recorded: &std::sync::Arc<tokio::sync::Mutex<Option<RecordedRequest>>>) -> RecordedRequest {
        recorded.lock().await.clone().expect("mock 应记录到请求")
    }

    #[tokio::test]
    async fn upstream_openai_non_stream_passthrough_and_records() {
        let fx = build_fixture(None);
        let upstream = br#"{"id":"c1","object":"chat.completion","choices":[{"index":0,"message":{"role":"assistant","content":"hi"},"finish_reason":"stop"}],"usage":{"prompt_tokens":100,"completion_tokens":50,"total_tokens":150}}"#.to_vec();
        let (base, recorded) = spawn_recording_mock(move || {
            (200, "application/json", upstream.clone())
        })
        .await;
        let state = build_upstream_state(&fx, "kimi", test_adapter("openai", &base, "kimi-k2"));
        let resp = call_upstream(
            &fx,
            state,
            json!({ "model": "kimi-k2", "messages": [{"role": "user", "content": "hi"}] }),
        )
        .await;

        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["choices"][0]["message"]["content"], json!("hi"));
        assert_eq!(value["usage"]["prompt_tokens"], json!(100));
        assert_eq!(value["usage"]["completion_tokens"], json!(50));

        let req = take_recorded(&recorded).await;
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1/chat/completions");
        assert_eq!(req.headers.get("authorization").map(String::as_str), Some("Bearer up-secret"));
        assert_eq!(req.body["model"], json!("kimi-k2"));
        assert_eq!(req.body["messages"][0]["content"], json!("hi"));

        let now = buddy_switch_core::modules::config::now_ms();
        assert_eq!(used_tokens(&fx, now), 150);
    }

    #[tokio::test]
    async fn upstream_openai_stream_emits_openai_chunks() {
        let fx = build_fixture(None);
        let upstream = b"data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\" world\"}}]}\n\n\
data: [DONE]\n\n"
            .to_vec();
        let (base, recorded) = spawn_recording_mock(move || {
            (200, "text/event-stream", upstream.clone())
        })
        .await;
        let state = build_upstream_state(&fx, "kimi", test_adapter("openai", &base, "kimi-k2"));
        let resp = call_upstream(
            &fx,
            state,
            json!({ "model": "kimi-k2", "stream": true, "messages": [{"role": "user", "content": "hi"}] }),
        )
        .await;

        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&bytes).to_string();
        assert!(text.contains("\"content\":\"hello\""), "OpenAI delta 帧: {text}");
        assert!(text.contains("\"content\":\" world\""), "OpenAI delta 帧: {text}");
        assert!(text.contains("[DONE]"), "SSE 末帧: {text}");
        let req = take_recorded(&recorded).await;
        assert_eq!(req.path, "/v1/chat/completions");
    }

    #[tokio::test]
    async fn upstream_anthropic_non_stream_converts_blocks_and_body() {
        let fx = build_fixture(None);
        let upstream = br#"{"content":[{"type":"text","text":"part1"},{"type":"text","text":"part2"}],"usage":{"input_tokens":12,"output_tokens":8,"cache_read_input_tokens":3}}"#.to_vec();
        let (base, recorded) = spawn_recording_mock(move || {
            (200, "application/json", upstream.clone())
        })
        .await;
        let state = build_upstream_state(&fx, "zcode", test_adapter("anthropic", &base, "glm-4.6"));
        let resp = call_upstream(
            &fx,
            state,
            json!({
                "model": "glm-4.6",
                "messages": [
                    {"role": "system", "content": "be brief"},
                    {"role": "user", "content": "hello"}
                ]
            }),
        )
        .await;

        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["choices"][0]["message"]["content"], json!("part1part2"));
        assert_eq!(value["usage"]["prompt_tokens"], json!(12));
        assert_eq!(value["usage"]["completion_tokens"], json!(8));

        let req = take_recorded(&recorded).await;
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1/messages");
        assert_eq!(req.headers.get("authorization").map(String::as_str), Some("Bearer up-secret"));
        assert_eq!(req.body["system"], json!("be brief"));
        assert_eq!(req.body["messages"][0]["role"], json!("user"));
        assert_eq!(req.body["messages"][0]["content"], json!("hello"));
        assert_eq!(req.body["max_tokens"], json!(4096));
    }

    #[tokio::test]
    async fn upstream_anthropic_stream_extracts_delta() {
        let fx = build_fixture(None);
        let upstream = b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"a\"}}\n\n\
event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
            .to_vec();
        let (base, _) = spawn_recording_mock(move || {
            (200, "text/event-stream", upstream.clone())
        })
        .await;
        let state = build_upstream_state(&fx, "zcode", test_adapter("anthropic", &base, "glm-4.6"));
        let resp = call_upstream(
            &fx,
            state,
            json!({ "model": "glm-4.6", "stream": true, "messages": [{"role": "user", "content": "hi"}] }),
        )
        .await;

        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&bytes).to_string();
        assert!(text.contains("\"content\":\"a\""), "Anthropic delta 帧: {text}");
        assert!(text.contains("[DONE]"), "SSE 末帧: {text}");
    }

    #[tokio::test]
    async fn upstream_gemini_non_stream_converts_parts_and_body() {
        let fx = build_fixture(None);
        let upstream = br#"{"candidates":[{"content":{"parts":[{"text":"a"},{"text":"b"}]}}],"usageMetadata":{"promptTokenCount":7,"candidatesTokenCount":4,"cachedContentTokenCount":1}}"#.to_vec();
        let (base, recorded) = spawn_recording_mock(move || {
            (200, "application/json", upstream.clone())
        })
        .await;
        let state = build_upstream_state(&fx, "gemini", test_adapter("gemini", &base, "gemini-2.5-pro"));
        let resp = call_upstream(
            &fx,
            state,
            json!({
                "model": "gemini-2.5-pro",
                "messages": [
                    {"role": "system", "content": "answer in code"},
                    {"role": "user", "content": "write a fn"}
                ]
            }),
        )
        .await;

        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["choices"][0]["message"]["content"], json!("ab"));
        assert_eq!(value["usage"]["prompt_tokens"], json!(7));
        assert_eq!(value["usage"]["completion_tokens"], json!(4));

        let req = take_recorded(&recorded).await;
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1beta/models/gemini-2.5-pro:generateContent");
        assert_eq!(req.body["contents"][0]["role"], json!("user"));
        assert_eq!(req.body["systemInstruction"]["parts"][0]["text"], json!("answer in code"));
    }

    #[tokio::test]
    async fn upstream_gemini_stream_extracts_delta() {
        let fx = build_fixture(None);
        let upstream = b"data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"g\"}]}}]}\n\n"
            .to_vec();
        let (base, recorded) = spawn_recording_mock(move || {
            (200, "text/event-stream", upstream.clone())
        })
        .await;
        let state = build_upstream_state(&fx, "gemini", test_adapter("gemini", &base, "gemini-2.5-pro"));
        let resp = call_upstream(
            &fx,
            state,
            json!({ "model": "gemini-2.5-pro", "stream": true, "messages": [{"role": "user", "content": "hi"}] }),
        )
        .await;

        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&bytes).to_string();
        assert!(text.contains("\"content\":\"g\""), "Gemini delta 帧: {text}");
        assert!(text.contains("[DONE]"), "SSE 末帧: {text}");
        let req = take_recorded(&recorded).await;
        assert_eq!(req.path, "/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse");
    }

    #[tokio::test]
    async fn upstream_error_401_maps_auth_envelope() {
        let fx = build_fixture(None);
        let upstream = br#"{"error":{"message":"invalid token"}}"#.to_vec();
        let (base, _) = spawn_recording_mock(move || {
            (401, "application/json", upstream.clone())
        })
        .await;
        let state = build_upstream_state(&fx, "kimi", test_adapter("openai", &base, "kimi-k2"));
        let resp = call_upstream(
            &fx,
            state,
            json!({ "model": "kimi-k2", "messages": [{"role": "user", "content": "hi"}] }),
        )
        .await;

        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["error"]["code"], json!("auth"));
    }

    /// planned / 未配置 base=None 的客户端不起端口：规划阶段即报错，注册表也不提供 base。
    #[test]
    fn upstream_planned_missing_base_does_not_plan() {
        let planned = upstream_providers::UpstreamAdapter {
            protocol: "anthropic".into(),
            base_url: None,
            auth_header: "Authorization".into(),
            auth_scheme: Some("Bearer".into()),
            models: Vec::new(),
        };
        assert!(plan_request(&planned, "m1", &json!({}), false).is_err());
        for id in ["codebuddy", "grokbuild", "agy", "omp"] {
            let base = upstream_providers::adapter_for(id).and_then(|a| a.base_url);
            assert!(base.is_none(), "未提供 base 的 {id} 客户端不应规划端口");
        }
    }

    /// config 位通过显式覆盖环境变量给出 base 后，adapter 带 base 且规划成功。
    #[test]
    fn upstream_config_with_override_plans() {
        let key = "BUDDY_SWITCH_UPSTREAM_CODEBUDDY_BASE_URL";
        let previous = std::env::var_os(key);
        std::env::set_var(key, "https://override.example.com/v1");
        let result = std::panic::catch_unwind(|| {
            let adapter = upstream_providers::adapter_for("codebuddy").expect("adapter");
            assert_eq!(
                adapter.base_url.as_deref(),
                Some("https://override.example.com/v1")
            );
            plan_request(&adapter, "m1", &json!({}), false).is_ok()
        });
        match previous {
            Some(v) => std::env::set_var(key, v),
            None => std::env::remove_var(key),
        }
        assert!(result.unwrap(), "带 base 的 config adapter 应规划成功");
    }

    /// 测试用 home 环境变量恢复器（对齐 core `HomeOverrideGuard` 的 drop 语义）。
    struct RestoreHome {
        previous: Option<std::ffi::OsString>,
    }

    impl Drop for RestoreHome {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var("BUDDY_SWITCH_HOME", value),
                None => std::env::remove_var("BUDDY_SWITCH_HOME"),
            }
        }
    }

    /// 账本账号增 / 禁 / 删后，对账起 / 停端口（无需重启宿主）。
    #[tokio::test]
    async fn upstream_sync_starts_and_stops_port_on_ledger_mutation() {
        // `HomeOverrideGuard` 是 core 内 cfg(test) pub(crate) 类型，宿主测试不可见；
        // 这里直接按同一环境变量隔离 home，并在 drop 时恢复原值。
        let dir = std::env::temp_dir().join(format!(
            "dp-sync-tauri-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create sync fixture dir");
        let previous_home = std::env::var_os("BUDDY_SWITCH_HOME");
        std::env::set_var("BUDDY_SWITCH_HOME", &dir);
        let _restore = RestoreHome { previous: previous_home };

        // 1) 新增一个已注册、有固定 base 的账号（kimi / openai）。
        upstream_accounts::add(upstream_accounts::NewAccount {
            agent_id: "kimi",
            scope: "kimi-cn",
            name: "Kimi Sync Test",
            credential: "dummy-token",
            refresh_credential: None,
            note: None,
            weight: None,
        })
        .expect("add ledger account");
        sync_upstream().await.expect("sync after add");

        let snapshot = status_snapshot().await;
        let entry = snapshot
            .as_object()
            .expect("snapshot object")
            .iter()
            .find(|(key, _)| key.starts_with("upstream:kimi:"));
        assert!(entry.is_some(), "新增账号后应起上游端口");
        assert_eq!(
            entry.unwrap().1.get("running").and_then(Value::as_bool),
            Some(true),
            "新账号端口应处于运行态"
        );

        let account_key = entry.unwrap().0.clone();
        let account_id = account_key
            .strip_prefix("upstream:kimi:")
            .expect("account id from key")
            .to_string();

        // 2) 停用该账号 → 对应端口随对账停掉（账本停用账号不进入 desired 清单，条目移除）。
        upstream_accounts::set_enabled(&account_id, false).expect("disable account");
        sync_upstream().await.expect("sync after disable");

        let stopped = status_snapshot().await;
        let stopped_entry = stopped
            .as_object()
            .expect("snapshot object")
            .iter()
            .find(|(key, _)| key.starts_with("upstream:kimi:"));
        assert!(stopped_entry.is_none(), "停用账号端口应停止并移除条目");

        // 3) 删除该账号 → 端口条目仍不存在（幂等）。
        upstream_accounts::delete(&account_id).expect("delete account");
        sync_upstream().await.expect("sync after delete");

        let final_snapshot = status_snapshot().await;
        assert!(
            !final_snapshot
                .as_object()
                .expect("snapshot object")
                .iter()
                .any(|(key, _)| key.starts_with("upstream:kimi:")),
            "删除账号后不应再有上游端口条目"
        );
    }

    #[test]
    fn token_fingerprint_is_stable_and_distinct() {
        assert_eq!(token_fingerprint("old-token"), token_fingerprint("old-token"));
        assert_ne!(token_fingerprint("old-token"), token_fingerprint("new-token"));
        assert_eq!(token_fingerprint("").len(), 16);
    }

    /// 凭据覆盖复用同一账号 id 时，对账按凭据指纹热重启端口（旧端口不再持旧 token）。
    #[tokio::test]
    async fn upstream_sync_restarts_port_when_token_fingerprint_changes() {
        let dir = std::env::temp_dir().join(format!(
            "dp-fp-tauri-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create fingerprint fixture dir");
        let previous_home = std::env::var_os("BUDDY_SWITCH_HOME");
        std::env::set_var("BUDDY_SWITCH_HOME", &dir);
        let _restore = RestoreHome { previous: previous_home };

        upstream_accounts::add(upstream_accounts::NewAccount {
            agent_id: "kimi",
            scope: "kimi-cn",
            name: "Kimi FP Test",
            credential: "old-token",
            refresh_credential: None,
            note: None,
            weight: None,
        })
        .expect("add ledger account");
        sync_upstream().await.expect("sync after add");

        let account_key = {
            let manager = upstream_manager().lock().await;
            let (key, entry) = manager
                .iter()
                .find(|(k, _)| k.starts_with("upstream:kimi:"))
                .expect("entry after add");
            assert_eq!(
                entry.token_fingerprint,
                Some(token_fingerprint("old-token")),
                "新端口应持有旧凭据指纹"
            );
            assert!(entry.shutdown.is_some(), "端口应处于运行态");
            key.clone()
        };

        // 同 agent / scope / name 再次入库 ⇒ 命中 upsert 覆盖凭据（账号 id 不变），换 token。
        upstream_accounts::add(upstream_accounts::NewAccount {
            agent_id: "kimi",
            scope: "kimi-cn",
            name: "Kimi FP Test",
            credential: "new-token-xyz",
            refresh_credential: None,
            note: None,
            weight: None,
        })
        .expect("overwrite credential");
        sync_upstream().await.expect("sync after credential overwrite");

        let manager = upstream_manager().lock().await;
        let entry = manager.get(&account_key).expect("entry still present after restart");
        assert_eq!(
            entry.token_fingerprint,
            Some(token_fingerprint("new-token-xyz")),
            "重启后端口应持有新凭据指纹"
        );
        assert!(entry.shutdown.is_some(), "重启后端口应仍在运行");
    }

    /// 波次九：copilot 账号的 `secret_envelope`（GHES `domain`）须从 `runtime_accounts` 带进
    /// `UpstreamState`，最终经 `relay_fixed` 落到 `AccountRuntime.secret_envelope`，让
    /// `copilot_token_url_for_envelope` 解析到 GHES token 端点（而非 github.com）。
    #[tokio::test]
    async fn desired_upstream_carries_copilot_secret_envelope_for_ghes_domain() {
        let dir = std::env::temp_dir().join(format!(
            "dp-copilot-ghes-tauri-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create ghes fixture dir");
        let previous_home = std::env::var_os("BUDDY_SWITCH_HOME");
        std::env::set_var("BUDDY_SWITCH_HOME", &dir);
        let _restore = RestoreHome {
            previous: previous_home,
        };

        let envelope = r#"{"domain":"https://ghe.example.com"}"#;
        let saved = upstream_accounts::add_authorized(upstream_accounts::AuthorizedAccountInput {
            agent_id: "copilot",
            scope: "copilot-cn",
            name: "Copilot GHES",
            credential_kind: "oauth",
            secret_kind: "copilot-oauth",
            credential: "gho_test_token",
            refresh_credential: None,
            secret_envelope: Some(envelope),
            identity: None,
            quota: None,
            expires_at: None,
            native_slot: None,
            relogin_account_id: None,
        })
        .expect("add copilot ghes account");
        let account_id = saved["id"].as_str().expect("account id").to_string();

        let desired = desired_upstream();
        let state = desired
            .get(&upstream_key("copilot", &account_id))
            .expect("copilot 账号应有专用端口状态");
        assert_eq!(state.agent_id, "copilot");
        assert_eq!(state.source_id, "copilot-cn");
        assert_eq!(
            state.secret_envelope.as_deref(),
            Some(envelope),
            "GHES domain envelope 必须从 runtime_accounts 带入 UpstreamState"
        );
        assert_eq!(state.token, "gho_test_token");

        // 对照：无 envelope 的账号保持 None（不伪造）。
        upstream_accounts::add(upstream_accounts::NewAccount {
            agent_id: "kimi",
            scope: "kimi-cn",
            name: "Kimi Plain",
            credential: "kimi-token",
            refresh_credential: None,
            note: None,
            weight: None,
        })
        .expect("add plain kimi account");
        let desired_after = desired_upstream();
        let plain = desired_after
            .values()
            .find(|state| state.agent_id == "kimi")
            .expect("kimi 账号应入 desired");
        assert!(
            plain.secret_envelope.is_none(),
            "无 secret_envelope 的账号必须保持 None，不伪造"
        );
    }
}
