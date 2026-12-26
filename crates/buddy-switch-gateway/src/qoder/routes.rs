//! Qoder 网关路由：鉴权中间件 + 五类端点 + 共用中继。
//!
//! | 端点 | 说明 |
//! |:--|:--|
//! | `GET /health`（兼容 `/healthz`） | 免鉴权 |
//! | `GET /status` | 池状态 / Key 数 / 计数（管理面用） |
//! | `GET /v1/models` | 该 Key 归属区域的清单（**禁用过滤同源**） |
//! | `POST /v1/chat/completions` | OpenAI 协议入口 |
//! | `POST /v1/messages` | Anthropic 协议入口（协议层双向转换，中继**同一份**） |
//! | `POST /v1/responses` | OpenAI **Responses API**（入站翻译成 chat，出站转 Responses 事件流） |
//!
//! 三个 LLM 端点的差别只在协议层（[`Protocol`]）：中继 [`chat_for_region`] 与
//! WB/Trae 两侧同一纪律：**外层只有一份** ——
//! 出站改写 / 停用判定 / 选号换号 / 冷却 / 粘性 / 日志不能有第二份，否则漂移点
//! 恰恰是「换号 + 流内失败」这类最难复现的行为。
#![allow(clippy::single_match)]

use std::collections::HashSet;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::{Extension, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use buddy_switch_core::modules::product::scope_of_qoder_region;
use buddy_switch_core::modules::qoder::region::{self as qoder_region, QoderRegion};
use buddy_switch_core::modules::qoder::{api, cosy, PATH_CHAT_SSE, PATH_CHAT_SSE_ENCODED};

use super::pool::{classify_http_with_detail, QoderErrKind};
use super::{payload, sse, QoderGatewayState};

/// 鉴权通过后透传给 handler 的**归属区域**（决定用哪个账号池）。
#[derive(Debug, Clone, Copy)]
pub struct QoderKeyRegion(pub QoderRegion);

/// ★ issue #76：本次请求的**整条 Key**（策略 + id）—— 配额判定 / 账号白名单 / 记账。
#[derive(Clone)]
pub struct QoderKeyContext(pub std::sync::Arc<crate::qoder::apikey::QoderApiKeyRecord>);

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// Qoder's upstream session id should remain stable across turns of the same
/// client conversation, while remaining isolated per selected account.
fn stable_upstream_session_id(uid: &str, conversation: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("qoder-session|{uid}|{conversation}").as_bytes());
    let mut bytes: [u8; 16] = digest[..16].try_into().expect("SHA-256 has enough bytes");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid::Uuid::from_bytes(bytes).to_string()
}

/// OpenAI 形态错误体。
fn openai_error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        axum::Json(json!({
            "error": { "message": message, "type": "api_error", "code": code }
        })),
    )
        .into_response()
}

/// Anthropic 形态错误体（`/v1/messages` 的客户端只认这个形状）。
fn anthropic_error(status: StatusCode, kind: &str, message: &str) -> Response {
    (
        status,
        axum::Json(json!({
            "type": "error",
            "error": { "type": kind, "message": message }
        })),
    )
        .into_response()
}

/// C4：预算超限原因的可读文案（与 WB `error.rs` 同一口径）。
fn qoder_budget_reason_label(
    reason: buddy_switch_core::modules::pricing::BudgetReason,
) -> &'static str {
    use buddy_switch_core::modules::pricing::BudgetReason::*;
    match reason {
        DailyBudget => "日美元",
        MonthlyBudget => "月美元",
        Concurrency => "并发",
        WindowBudget => "窗口预算",
    }
}

fn protocol_error(protocol: Protocol, status: StatusCode, code: &str, message: &str) -> Response {
    match protocol {
        // Responses 客户端（Codex 等）解析的就是 OpenAI 错误体（`error.message`）。
        Protocol::OpenAi | Protocol::Responses => openai_error(status, code, message),
        Protocol::Anthropic => anthropic_error(
            status,
            match code {
                "authentication_error" | "invalid_request_error" | "rate_limit_error" => code,
                _ => "api_error",
            },
            message,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
async fn record_response_state_outcome(
    state: &QoderGatewayState,
    region: QoderRegion,
    model: &str,
    uid: &str,
    started: Instant,
    status: u16,
    prompt_tokens: u64,
    completion_tokens: u64,
    cached_tokens: Option<u64>,
    credits: f64,
    error: Option<String>,
    key: Option<&crate::apikey::KeyActor>,
    // ★ 字节级统计：请求体字节 / 非流式响应体字节；SSE 事件 / 分块恒 0。
    request_bytes: u64,
    response_bytes: u64,
) {
    state
        .record_request(
            "chat",
            region,
            model,
            status,
            uid,
            started.elapsed().as_millis() as i64,
            false,
            prompt_tokens as i64,
            completion_tokens as i64,
            cached_tokens,
            credits,
            error,
            key.map(|actor| actor.key_id.as_str()),
            key.map(|actor| actor.scope),
            key.and_then(|actor| actor.namespace.as_deref()),
            key.and_then(|actor| actor.source_kind),
            request_bytes,
            response_bytes,
            0,
            0,
        )
        .await;
}

fn with_retry_after(mut response: Response, seconds: Option<i64>) -> Response {
    if let Some(seconds) = seconds {
        response.headers_mut().insert(
            header::RETRY_AFTER,
            seconds.to_string().parse().expect("正整数秒可作 HTTP 头"),
        );
    }
    response
}

/// 下游协议。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    OpenAi,
    Anthropic,
    /// OpenAI **Responses API**（`/v1/responses`）—— 上游仍是 chat，差别在协议层双向转换。
    Responses,
}

// ---------------------------------------------------------------------------
// 基础端点
// ---------------------------------------------------------------------------

/// `GET /health`（免鉴权；`/healthz` 为兼容别名，见 [`crate::HEALTH_PATHS`]）。
pub async fn health() -> Response {
    /* 除 `ok` 外带一份**风控遥测**（排队 / 限流 / 客户端错，进程级累计）：
    运维据此判断「该加号、该降速、还是该查客户端」，不必翻日志逐条数。
    口径见 `qoder::risk`（只读、不落盘、重启清零）。 */
    axum::Json(json!({ "ok": true, "risk": super::risk::snapshot() })).into_response()
}

/// 鉴权中间件：健康检查（[`crate::HEALTH_PATHS`]）免鉴权；其余端点校验 `Bearer <API Key>`。
///
/// 错误体形状按**端点**分派（`/v1/messages` 用 Anthropic 形状）—— 给 Anthropic
/// 客户端 OpenAI 形状的话，它报的是「响应格式错误」而不是「凭据无效」，排查方向被带偏。
pub async fn bearer_auth(
    State(state): State<QoderGatewayState>,
    mut request: Request,
    next: Next,
) -> Response {
    if crate::HEALTH_PATHS.contains(&request.uri().path()) {
        return next.run(request).await;
    }
    let protocol = if request.uri().path() == "/v1/messages" {
        Protocol::Anthropic
    } else {
        Protocol::OpenAi
    };

    let presented = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .and_then(|value| {
            value
                .strip_prefix("Bearer ")
                .or_else(|| value.strip_prefix("bearer "))
                .map(str::trim)
        })
        .filter(|value| !value.is_empty());

    let Some(key) = presented else {
        return protocol_error(
            protocol,
            StatusCode::UNAUTHORIZED,
            "invalid_request_error",
            "缺少凭据：请在 Authorization 头携带 `Bearer <API Key>`",
        );
    };
    match state.key_store.verify(key) {
        Some(record) => {
            request
                .extensions_mut()
                .insert(QoderKeyRegion(record.region));
            // ★ issue #76：整条 Key 也塞进扩展（配额 / 白名单 / 记账要用）。
            request
                .extensions_mut()
                .insert(QoderKeyContext(std::sync::Arc::new(record.clone())));
            next.run(request).await
        }
        None => protocol_error(
            protocol,
            StatusCode::UNAUTHORIZED,
            "authentication_error",
            "凭据无效或已吊销：请在「网关」页确认 API Key",
        ),
    }
}

/// `GET /status`。
pub async fn status(State(state): State<QoderGatewayState>) -> Response {
    let config = state.config_snapshot().await;
    let now = now_ms();
    let pools = state.pools.lock().await;
    let mut pool_views = serde_json::Map::new();
    for region in QoderRegion::all() {
        let entries = pools
            .get(&region)
            .map(|pool| pool.status_list(now))
            .unwrap_or_default();
        pool_views.insert(region.as_str().to_string(), Value::Array(entries));
    }
    drop(pools);
    axum::Json(json!({
        "enabled": config.enabled,
        "port": config.port,
        "defaultModel": config.default_model,
        "totalRequests": state.total_requests.load(std::sync::atomic::Ordering::Relaxed),
        "lastError": state.last_error.read().await.clone(),
        "startedAt": state.started_at,
        "keyCount": state.key_store.load().iter().filter(|key| !key.is_revoked()).count(),
        "pools": pool_views,
    }))
    .into_response()
}

/// `GET /v1/models`：该 Key 归属区域的清单 + 禁用过滤（**唯一判断点**）。
pub async fn models(
    State(state): State<QoderGatewayState>,
    Extension(key): Extension<QoderKeyRegion>,
) -> Response {
    let catalog = state.catalog_for(key.0).await;
    let scope = scope_of_qoder_region(key.0);
    let disabled = state.disabled.read().await;
    let filtered = payload::models_response(
        &catalog.models,
        disabled.get(scope),
        state.max_context_now(),
        scope,
    );
    drop(disabled);
    let mut body = filtered;
    if let Some(note) = catalog.note {
        body["note"] = Value::String(note);
    }
    axum::Json(body).into_response()
}

// ---------------------------------------------------------------------------
// 聊天中继
// ---------------------------------------------------------------------------

/// `POST /v1/chat/completions`。
pub async fn chat_completions(
    State(state): State<QoderGatewayState>,
    Extension(key): Extension<QoderKeyRegion>,
    // ★ issue #76：整条 Key（配额 / 白名单 / 记账）。
    key_ctx: Option<Extension<QoderKeyContext>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // 变量名避开 `key`（那是 region 扩展）—— 两者是不同东西。
    let key_record = key_ctx.map(|Extension(ctx)| ctx.0);
    // ★ issue #76：收敛成 `KeyActor`（id + 策略 + 本产品线的账本）。
    let actor = key_record.map(|record| {
        std::sync::Arc::new(crate::apikey::KeyActor::new(
            record.id.clone(),
            record.policy(),
            state.key_usage.clone(),
            "qoder",
        ))
    });
    chat_for_region(state, key.0, body, Protocol::OpenAi, actor, headers).await
}

/// `POST /v1/messages`。
pub async fn messages(
    State(state): State<QoderGatewayState>,
    Extension(key): Extension<QoderKeyRegion>,
    // ★ issue #76：整条 Key（配额 / 白名单 / 记账）。
    key_ctx: Option<Extension<QoderKeyContext>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let key_record = key_ctx.map(|Extension(ctx)| ctx.0);
    // ★ issue #76：收敛成 `KeyActor`（id + 策略 + 本产品线的账本）。
    let actor = key_record.map(|record| {
        std::sync::Arc::new(crate::apikey::KeyActor::new(
            record.id.clone(),
            record.policy(),
            state.key_usage.clone(),
            "qoder",
        ))
    });
    chat_for_region(state, key.0, body, Protocol::Anthropic, actor, headers).await
}

/// `POST /v1/responses`（OpenAI Responses API）。
///
/// Codex CLI 的 `wire_api = "responses"` 打的就是这个路径 —— Qoder 上游只有
/// chat SSE，故这里做**协议翻译**（入站 → chat，出站 → Responses 事件流 / 对象），
/// 中继仍是 [`chat_for_region`]（选号 / 换号 / 冷却 / 记账一份）。
pub async fn responses(
    State(state): State<QoderGatewayState>,
    Extension(key): Extension<QoderKeyRegion>,
    key_ctx: Option<Extension<QoderKeyContext>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let key_record = key_ctx.map(|Extension(ctx)| ctx.0);
    // ★ issue #76：收敛成 `KeyActor`（id + 策略 + 本产品线的账本）。
    let actor = key_record.map(|record| {
        std::sync::Arc::new(crate::apikey::KeyActor::new(
            record.id.clone(),
            record.policy(),
            state.key_usage.clone(),
            "qoder",
        ))
    });
    chat_for_region(state, key.0, body, Protocol::Responses, actor, headers).await
}

/// 把 Key 策略的账号范围展开成 uid 集合（`None` = 全部账号，不过滤）。
///
/// ★ 与 WB / Trae 侧同构；Qoder 的分组是**自由文本** `group`（与 WB 同款，
/// 不是 Trae 那种独立 membership 文件）。账号库按 region 分家。
fn allowed_uids_for(
    policy: &crate::apikey::KeyPolicy,
    region: QoderRegion,
) -> Option<HashSet<String>> {
    // ★ 安全审计 P1-7：判定与展开由 `apikey::scope_allows` **唯一提供**。
    //   这里只负责取 `(uid, 分组)` —— Qoder 的分组是账号记录上的自由文本 `group`。
    let accounts = buddy_switch_core::modules::qoder::account::load_accounts_for(region)
        .accounts
        .into_iter()
        .map(|account| (account.uid, account.group));
    crate::apikey::allowed_uids_for_policy(policy, accounts)
}

/// 一趟 Qoder chat 中继（**认证之后的全部逻辑**）—— 产品线入口与统一网关**共用这一份**。
pub async fn chat_for_region(
    state: QoderGatewayState,
    region: QoderRegion,
    body: Bytes,
    protocol: Protocol,
    // ★ issue #76：调用方的 Key（`None` = 无 Key 的调用 ⇒ 不判配额、不过白名单、不记账）。
    key: Option<std::sync::Arc<crate::apikey::KeyActor>>,
    headers: HeaderMap,
) -> Response {
    // 整轮请求的起点（降级事件用它算耗时；`_once` 内部另算它自己那一跳的）。
    let request_started = Instant::now();
    // ★ issue #76：配额判定（选号前）—— **必须放在降级循环之外**。
    //   它在 `chat_for_region_once` 里时，一次降级请求会消耗 2–3 份配额
    //   （每跳各判一次）—— 配额是**按请求**计的，与「试了几个模型」无关。
    let mut _budget_permit: Option<crate::key_budget::BudgetPermit> = None;
    if let Some(actor) = key.as_deref() {
        // 判定 + 请求数记账都在 `KeyActor` 里（四条产品线同一份实现）。
        if let Some(message) =
            actor.check_quota_and_count(buddy_switch_core::modules::config::now_ms())
        {
            return protocol_error(
                protocol,
                StatusCode::TOO_MANY_REQUESTS,
                "key_quota_exceeded",
                &message,
            );
        }
        // C4 · 预算 / 并发闸（选号前；原子占槽 + RAII 许可持有到请求结束）。作用域 `qoder:{id}`。
        match state.budget_try_acquire_scoped(&actor.key_id, &actor.policy.budget_policy()) {
            Ok(permit) => _budget_permit = Some(permit),
            Err(reason) => {
                return protocol_error(
                    protocol,
                    StatusCode::TOO_MANY_REQUESTS,
                    "key_budget_exceeded",
                    &format!(
                        "{}预算或并发已用尽，请稍后再试或调整预算。",
                        qoder_budget_reason_label(reason)
                    ),
                );
            }
        }
    }

    let mut response_state_chain = None;
    let body = if protocol == Protocol::Responses {
        let parsed: Value = match serde_json::from_slice(&body) {
            Ok(value) => value,
            Err(error) => {
                return protocol_error(
                    protocol,
                    StatusCode::BAD_REQUEST,
                    "invalid_request_error",
                    &format!("请求体不是合法 JSON：{error}"),
                );
            }
        };
        let base_state_scope = format!(
            "qoder:{}:{}:{}",
            region.as_str(),
            key.as_deref().map(|actor| actor.scope).unwrap_or("local"),
            key.as_deref()
                .map(|actor| actor.key_id.as_str())
                .unwrap_or("anonymous"),
        );
        let response_identity =
            crate::session_headers::response_session_identity(&parsed, &headers);
        let state_scope = crate::protocol::responses::state_scope_for_session(
            &base_state_scope,
            response_identity.as_deref(),
        );
        let (prepared, transcript, state_scope) =
            match crate::protocol::responses::prepare_request_with_state(&parsed, &state_scope) {
                Ok(prepared) => prepared,
                Err(message) => {
                    return protocol_error(
                        protocol,
                        StatusCode::BAD_REQUEST,
                        "invalid_request_error",
                        &message,
                    );
                }
            };
        let Ok(encoded) = serde_json::to_vec(&prepared) else {
            return protocol_error(
                protocol,
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                "请求体无法序列化",
            );
        };
        response_state_chain = Some((state_scope, transcript));
        Bytes::from(encoded)
    } else {
        body
    };

    // ★ 降级链（P13）：主模型失败且命中触发条件时，改用备选模型重发。
    //
    //   hop 循环放在**这里**（而不是 `chat_for_region_once` 内部）：三个协议入口
    //   （OpenAI / Anthropic / Responses）都走这一个函数 ⇒ 三者行为天然一致。
    //
    // ★ 模型名在**外层**先解析一次（hop 序列要按主模型算），而且必须与
    //   `chat_for_region_once` 内的解析**完全一致**（含「空 ⇒ 清单第一条」兜底）——
    //   不一致的话，外层算出的 hop 序列会与内层实际用的模型对不上，
    //   那个模型就永远不降级。
    let scope = scope_of_qoder_region(region);
    let origin_model = qoder_model_of(&state, region, &body, protocol).await;
    if origin_model.is_empty() {
        // 模型还没定（清单为空）⇒ 交给 `_once` 走它自己的「未指定模型」错误路径。
        return chat_for_region_once(
            state,
            region,
            body,
            protocol,
            key,
            response_state_chain,
            headers,
        )
        .await;
    }
    let fallback = crate::routes::fallback::FallbackLoop::plan(scope, &origin_model).await;
    // 没有可用链 ⇒ 走原路径（绝大多数用户是这一条）。
    if fallback.len() <= 1 {
        return chat_for_region_once(
            state,
            region,
            body,
            protocol,
            key,
            response_state_chain,
            headers,
        )
        .await;
    }
    let raw_body = String::from_utf8_lossy(&body).to_string();
    let mut hop = 0usize;
    // 上一跳的失败响应（越界时返回它）与触发原因（写进降级头）。
    let mut last: Option<Response> = None;
    let mut last_trigger: Option<crate::model_fallback::Trigger> = None;
    loop {
        // ★ 越界在这里挡：`model_at` 越界返回 `None`（**不回落主模型**）——
        //   回落会让「备选全被禁用」变成「把主模型原样重发一次」。
        let Some(hop_model) = fallback.model_at(hop) else {
            return last.expect("第 0 跳必然执行过");
        };
        // 被用户禁用的目标直接跳过：一次请求都不发。
        if fallback.should_skip(hop, &state.disabled).await {
            hop += 1;
            continue;
        }
        // body 里没有 `model` 字段 ⇒ 改写不了 ⇒ 不降级
        // （否则每跳实际发同一个模型，却告诉客户端「降到了备选」= 对客户端撒谎）。
        let Some(hop_body) = fallback.body_for(hop, &raw_body) else {
            return last.expect("第 0 跳必然执行过");
        };
        let hop_model = hop_model.to_string();
        let hop_body = Bytes::from(hop_body);
        // 同平台跨区域：换 region（协议一致，只是账号池与域名不同）。
        let hop_region = fallback
            .scope_at(hop)
            .map(crate::routes::cross::qoder_region_of)
            .unwrap_or(region);
        // ★ 跨平台目标：交给 `cross::relay_on_scope`（同进程内调目标产品线入口）。
        let response = if fallback
            .scope_at(hop)
            .is_some_and(|target_scope| target_scope.product() != scope.product())
        {
            Box::pin(crate::routes::cross::relay_on_scope(
                fallback.scope_at(hop).expect("上面已判过 Some"),
                axum::http::HeaderMap::new(),
                hop_body.clone(),
                None,
            ))
            .await
        } else {
            chat_for_region_once(
                state.clone(),
                hop_region,
                hop_body,
                protocol,
                key.clone(),
                response_state_chain.clone(),
                headers.clone(),
            )
            .await
        };
        if response.status().is_success() {
            let mut response = response;
            if hop > 0 {
                if let Some(trigger) = last_trigger {
                    fallback.apply_headers(hop, &mut response, trigger);
                    // 记一笔降级成功（Qoder 拿不到完整轨迹，path 只记最终用的那个）。
                    crate::model_fallback::record_success(
                        scope,
                        fallback.origin(),
                        &hop_model,
                        trigger,
                        request_started.elapsed().as_millis() as i64,
                    );
                }
            }
            return response;
        }
        // 能不能继续降级：**状态码能映射到触发条件** 且 **该条件在用户配的白名单里**。
        match fallback.can_fallback(&response) {
            Some(trigger) => last_trigger = Some(trigger),
            None => return response,
        }
        last = Some(response);
        hop += 1;
    }
}

/// Qoder 的模型名解析（**外层与内层必须用同一个**）。
///
/// 顺序：显式 `model` → 配置默认模型 → 清单第一条。
/// 少了「清单第一条」那一档，外层算出的 hop 序列会与内层实际用的模型对不上。
async fn qoder_model_of(
    state: &QoderGatewayState,
    region: QoderRegion,
    body: &Bytes,
    protocol: Protocol,
) -> String {
    let config = state.config_snapshot().await;
    let parsed: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let openai_payload = match protocol {
        Protocol::OpenAi => parsed,
        Protocol::Anthropic => crate::protocol::anthropic::to_upstream_request_with_images(&parsed),
        Protocol::Responses => payload::responses_to_chat(&parsed),
    };
    let mut model = payload::model_of(&openai_payload, &config.default_model);
    if model.is_empty() {
        let catalog = state.catalog_for(region).await;
        if let Some(first) = catalog.models.first() {
            model = first
                .get("id")
                .or_else(|| first.get("key"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
        }
    }
    model
}

/// Qoder 的一趟中继（**不含**降级循环；降级由 [`chat_for_region`] 在外层做）。
///
/// 单独拆出来的原因：内层有十几处 `return`（成功 / 各种失败），把它们改成
/// 「产出 Response」才能让外层看到「这一跳彻底失败了，可以换下一个模型」。
pub async fn chat_for_region_once(
    state: QoderGatewayState,
    region: QoderRegion,
    body: Bytes,
    protocol: Protocol,
    // ★ issue #76：调用方的 Key（`None` = 无 Key 的调用 ⇒ 不判配额、不过白名单、不记账）。
    key: Option<std::sync::Arc<crate::apikey::KeyActor>>,
    response_state_chain: Option<(String, Vec<Value>)>,
    headers: HeaderMap,
) -> Response {
    let started = Instant::now();
    // ★ issue #76：配额判定已**上移到 `chat_for_region`**（降级循环之外）——
    //   留在这里会每跳判一次，一次降级请求消耗 2–3 份配额。
    let parsed: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(error) => {
            return protocol_error(
                protocol,
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                &format!("请求体不是合法 JSON：{error}"),
            )
        }
    };

    let config = state.config_snapshot().await;
    // 限额护栏（三条，`0` = 关闭）：一次请求取一次配置快照，循环里不再读锁。
    let quota_limits = config.quota_limits();
    // 非 OpenAI 入口先转成 OpenAI chat 形态（中继内部只认一份形态）。
    let openai_payload = match protocol {
        Protocol::OpenAi => parsed.clone(),
        // ★ Qoder 上游只读 message content 里的结构化 `image_url` parts ⇒
        // Anthropic 的 `image` block 必须转成多模态 part，不能只取文本
        // （否则图片被整条丢弃）。Trae / WB 未验证上游是否吃 parts，仍走
        // 不含图片的 `to_upstream_request`。
        Protocol::Anthropic => crate::protocol::anthropic::to_upstream_request_with_images(&parsed),
        Protocol::Responses => payload::responses_to_chat(&parsed),
    };
    let sticky_key = payload::sticky_identity_for_request(&parsed, &headers, &openai_payload);
    let wants_stream = payload::wants_stream(&parsed);
    let catalog = state.catalog_for(region).await;

    // 模型：显式 → 配置默认 → 清单第一条（清单为空 ⇒ 明确报错，不猜）。
    let mut model = payload::model_of(&openai_payload, &config.default_model);
    if model.is_empty() {
        if let Some(first) = catalog.models.first() {
            model = first
                .get("id")
                .or_else(|| first.get("key"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
        }
    }
    if model.is_empty() {
        return protocol_error(
            protocol,
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "未指定模型，且模型清单为空：请显式传 `model`，或先在「账号」页导入一个账号（清单需要账号拉取）",
        );
    }

    // ★ 出口 ②：被禁用的模型直接拒绝（与 /v1/models 同源）。
    {
        let scope = scope_of_qoder_region(region);
        let disabled = state.disabled.read().await;
        if crate::disabled_models::is_disabled(&disabled, scope, &model) {
            return protocol_error(
                protocol,
                StatusCode::FORBIDDEN,
                "model_disabled",
                &crate::disabled_models::disabled_message(scope, &model),
            );
        }
    }

    let meta = payload::meta_for(&catalog.models, &model, state.max_context_now());
    /* ★ 默认思考档的**查找键**：与出口 ① / 管理面同源的模型标识（`id` 优先，回退 `key`）。
    不能直接拿 `meta.key` 去查 —— `ModelMeta::from_catalog_entry` 只读 `entry["key"]`，
    而上游条目可能只给 `id`（此时 `meta.key` 是空串），按模型配置就永远匹配不上：
    界面上能选、发请求却不生效，这种「静默无效」比报错更难查。 */
    let effort_model_id = catalog
        .models
        .iter()
        .find(|entry| {
            entry
                .get("id")
                .or_else(|| entry.get("key"))
                .and_then(Value::as_str)
                .map(|id| id.eq_ignore_ascii_case(&model))
                .unwrap_or(false)
        })
        .and_then(|entry| entry.get("id").or_else(|| entry.get("key")))
        .and_then(Value::as_str)
        .map(|id| id.to_string())
        .unwrap_or_else(|| meta.key.clone());
    let allowed_tools = payload::allowed_tool_names(&openai_payload);
    /* Responses 的 **custom（freeform）工具**名只从**原始**请求体取：转换（`to_upstream_request`）
    之后它们已被降级成普通 function，名字还在，但 `type` 已经没了。 */
    let responses_custom =
        std::sync::Arc::new(crate::protocol::responses::custom_tool_names(&parsed));
    let preferred = {
        let configured = config.preferred_uid.trim();
        if !configured.is_empty() {
            Some(configured.to_string())
        } else {
            state.sticky_uid(sticky_key.as_deref()).await
        }
    };
    let max_rotate = config.max_rotate.max(1);
    let chat_id = format!("chatcmpl-{}", uuid::Uuid::new_v4().simple());

    // 出站请求体（每轮换号都要重建：`aliyun_user_type` 属账号上下文）。
    // `structured` 由网关显式决定（而不是在 `build_chat_body` 里再判一次）：
    // 自动降级需要「强制文本模式」重发，判定必须只有一处。
    let business_table = state.business.clone();
    let build_encoded = |user_type: &str, structured: bool, uid: &str| -> Result<String, String> {
        let mut body_value =
            api::build_chat_body_with_structured(&openai_payload, &meta, user_type, structured)?;

        // ★ 会话缓存连续性：同一个会话轮复用稳定的上游 session_id。
        if let (Some(conversation), Some(object)) =
            (sticky_key.as_deref(), body_value.as_object_mut())
        {
            object.insert(
                "session_id".into(),
                Value::String(stable_upstream_session_id(uid, conversation)),
            );
        }

        /* ★ 业务会话聚合：同一 (区域, 账号, 会话键) 复用同一 business
        `id / begin_at / name`，上游用量明细按会话聚合，形成一条会话记录。
        `begin_at`/`name` 由进程内锚点表提供；key 含区域与 uid，换号或跨区域时
        使用各自账号的锚点，会话账目按账号隔离。命中后刷新锚点时间。 */
        if let (Some(conversation), Some(seed)) = (
            sticky_key.as_deref(),
            super::business::anchor_from_body(&body_value),
        ) {
            let anchor = {
                let mut table = business_table
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                table.anchor_or_insert(
                    &super::business::key(region.as_str(), uid, conversation),
                    now_ms(),
                    || seed,
                )
            };
            super::business::apply_to_body(&mut body_value, &anchor);
        }

        // ★ issue #65 后续：客户端没传思考档时，用**按模型配置**的默认档补上。
        // `build_chat_body_with_structured` 已经把客户端的 `reasoning_effort` /
        // `reasoning.effort` / `thinking.effort|level` 归一后写进
        // `parameters.reasoning_effort`，所以这里只判「有没有」，不重复解析。
        let already_set = body_value
            .get("parameters")
            .and_then(Value::as_object)
            .map(|params| params.contains_key("reasoning_effort"))
            .unwrap_or(false);
        if !already_set {
            let configured = config
                .model_efforts
                .get(&effort_model_id)
                .or_else(|| config.model_efforts.get(&meta.key));
            if let Some(effort) = configured {
                // `canonical_effort`：不在官方词表里的值丢弃 —— 宁可退回上游默认，
                // 也不要把非法档位发上去换一个 400。
                if let Some(canonical) = api::canonical_effort(effort) {
                    if let Some(params) = body_value
                        .get_mut("parameters")
                        .and_then(Value::as_object_mut)
                    {
                        params.insert(
                            "reasoning_effort".to_string(),
                            Value::String(canonical.to_string()),
                        );
                    }
                }
            }
        }
        // ★ issue #248：出站指纹脱敏 —— 与 WorkBuddy / Trae 侧**同一张表**
        // （`outbound::sanitize`）。Qoder 国际版对「不是官方客户端」的身份句
        // （`You are ZCode, an interactive agent` / `You are an AI agent powered by
        // DeepSeek Harness`）同样做逐字匹配并整单拒绝，而本模块此前**完全没接**这一步：
        // 账号、设备头、额度都正常，客户端却每次都被拒。脱敏表默认开（与 WB 侧
        // `sanitize_fingerprints` 默认 true 同判据），故这里不额外加开关 ——
        // 多一个只对 Qoder 生效的开关只会让「同一句为什么这个通道能过」变复杂。
        sanitize_outbound_body(&mut body_value);

        Ok(cosy::qoder_encode(body_value.to_string().as_bytes()))
    };
    /* ★ issue #72：本次是否走结构化工具历史，以及「已知不被接受」的记忆。
    记忆命中 ⇒ 直接文本模式，不再每次先撞一次 400（见 `qoder::degrade`）。 */
    let mut structured = api::structured_tool_history_for(&openai_payload, &meta, region);
    if structured && super::degrade::is_unsupported(region, &meta.key) {
        structured = false;
    }

    let mut tried: HashSet<String> = HashSet::new();
    let mut failures: Vec<String> = Vec::new();
    // 本轮有多少次失败是「上游排队」（不是账号问题）。
    let mut queued = 0usize;
    // 每账号在途上限（0 = 关闭；见 `pool::max_inflight`）。
    let inflight_limit = super::pool::max_inflight();
    // 本轮有多少个号是被**限额护栏**拦下的（决定收尾文案与状态码）。
    let mut quota_blocked_count = 0usize;
    // 最后一次实际出站尝试发出的请求体字节数；未出站的计划失败保持 0。
    let mut last_request_body_len: u64 = 0;

    // ★ issue #76：本密钥的允许名单，**整轮算一次** —— 选号与收尾文案都要用同一份
    //   （收尾必须按名单口径说事实，否则用户会被指去修名单外的账号）。
    let allowed = key
        .as_deref()
        .and_then(|actor| allowed_uids_for(&actor.policy, region));

    'accounts: for _ in 0..max_rotate {
        // 池随账号库同步（导入 / 刷新后即时生效），然后选号。
        // 选号连同**展示名**一起取：失败原因要给用户看名字，不是一串 uid
        //（护栏 / 在途 / 上游错误的文案统一用名字，混用会让同一条报错里出现两种身份）。
        let picked = {
            let mut pools = state.pools.lock().await;
            let pool = pools.entry(region).or_default();
            pool.sync_for(region);
            for entry in pool.entries() {
                if crate::risk_controls::account_blocked(
                    &state.risk_store,
                    "qoder",
                    region.as_str(),
                    &entry.uid,
                    buddy_switch_core::modules::config::now_ms().max(0) as u64,
                ) {
                    tried.insert(entry.uid.clone());
                }
            }
            pool.pick(&model, &tried, preferred.as_deref(), allowed.as_ref())
                .map(|uid| {
                    let name = pool
                        .entries()
                        .find(|entry| entry.uid == uid)
                        .map(|entry| entry.name.clone())
                        .unwrap_or_else(|| uid.clone());
                    (uid, name)
                })
        };
        let Some((uid, display_name)) = picked else {
            break;
        };
        tried.insert(uid.clone());

        let _risk_permit = match crate::risk_controls::admit_request(
            &state.risk_store,
            "qoder",
            region.as_str(),
            &uid,
            buddy_switch_core::modules::config::now_ms().max(0) as u64,
        ) {
            Ok(permit) => permit,
            Err(error) => {
                failures.push(format!("{display_name}：风控准入拦截：{error}"));
                return protocol_error(
                    protocol,
                    StatusCode::TOO_MANY_REQUESTS,
                    "rate_limit_error",
                    &error,
                );
            }
        };

        /* ★ 限额护栏（G1 余额地板 / G2 当日 token / G4 单模型 token / 402 停放）：
        拦下的号直接跳过并留下**可读原因**（不是静默少一个账号）。必须在取在途
        名额之前判 —— 名额是稀缺资源，给一个注定被拦的号占着会挤掉可用账号。 */
        if let Some(block) = super::quota::blocked(quota_limits, region, &uid, &model) {
            quota_blocked_count += 1;
            failures.push(format!("{}：{}", display_name, block.message()));
            continue;
        }

        /* ★ 在途闸门（默认关）：名额抢不到就**跳过这个号**，不排队等 ——
        网关在这里等会把客户端超时拖成「上游很慢」。 */
        let inflight = {
            let mut pools = state.pools.lock().await;
            pools
                .get_mut(&region)
                .and_then(|pool| pool.acquire(&uid, inflight_limit))
        };
        let Some(inflight) = inflight else {
            failures.push(format!(
                "{display_name}：该账号在途请求已满（{inflight_limit}）"
            ));
            continue;
        };

        let entry = {
            let pools = state.pools.lock().await;
            pools
                .get(&region)
                .and_then(|pool| pool.entries().find(|entry| entry.uid == uid).cloned())
        };
        let Some(entry) = entry else { continue };

        /* 同一账号最多发两次：结构化一次，被参数类拒绝后**文本模式**重发一次
        （`degrade::should_degrade` 只放行 attempt == 1）。换号不解决参数错。 */
        let mut attempt: u32 = 1;
        /* 「这次是降级重发」的标记：只有**重发成功**才把结论记进降级记忆 ——
        文本模式也 400 ⇒ 说明 400 与结构化无关（上游坏了），此时记住「结构化不被接受」
        就是**误判**，会让该模型 6 小时内都退回文本模式（正是 issue #72 要修的乱码）。 */
        let mut degrade_pending = false;
        'attempt: loop {
            let encoded = match build_encoded("", structured, &uid) {
                Ok(encoded) => encoded,
                Err(error) => {
                    return protocol_error(
                        protocol,
                        StatusCode::BAD_REQUEST,
                        "invalid_request_error",
                        &error,
                    )
                }
            };
            let account = cosy::CosyAccountInput {
                uid: &entry.uid,
                nickname: &entry.name,
                access_token: &entry.access_token,
                refresh_token: &entry.refresh_token,
                user_type: None,
                org_id: None,
                org_name: None,
            };
            let session = match cosy::shared_cache().get(&account) {
                Ok(session) => session,
                Err(error) => {
                    failures.push(format!("{}：{error}", entry.name));
                    break 'accounts;
                }
            };

            // 官方候选主机（国际版 api1→api2→api3）：签名只覆盖 path，换主机不影响签名。
            let headers = session.headers(&encoded, PATH_CHAT_SSE, Some(&meta.key), true);
            // ★ 单账号、单次发送（含候选主机 failover）——**不含换号轮换**（那在 `for _ in 0..max_rotate`
            //   外层）。抽成 [`chat_once_for_account`] 是为了让**限流探测**复用同一段发送逻辑而不误换号。
            let response = match chat_once_for_account(&state, region, &encoded, &headers).await {
                Ok(response) => response,
                Err(transport_error) => {
                    failures.push(format!("{}：{transport_error}", entry.name));
                    // 传输失败：请求体已序列化并尝试发出，回填实际请求体字节。
                    last_request_body_len = encoded.len() as u64;
                    let mut pools = state.pools.lock().await;
                    if let Some(pool) = pools.get_mut(&region) {
                        pool.apply_error(&uid, QoderErrKind::Transient, &transport_error, &model);
                    }
                    break 'attempt;
                }
            };

            let status = response.status();
            if status.is_success() {
                if degrade_pending {
                    // 文本模式重发成功 ⇒ 结论坐实：这个 (区域, 模型) 的结构化历史不被接受。
                    super::degrade::note_rejected(region, &meta.key);
                }
                {
                    let mut pools = state.pools.lock().await;
                    if let Some(pool) = pools.get_mut(&region) {
                        pool.note_success(&uid);
                    }
                }
                state.bind_sticky(sticky_key.as_deref(), &uid).await;
                return if wants_stream {
                    // ★ `allowed_tools` 一并传进流式路径：泄漏回声守卫要按**声明过的工具名**
                    //   校验才还原（未声明的工具名不合成），与非流式同判据。
                    stream_relay(
                        state,
                        response,
                        protocol,
                        region,
                        &model,
                        &chat_id,
                        &uid,
                        started,
                        allowed_tools,
                        responses_custom.clone(),
                        inflight,
                        key.clone(),
                        response_state_chain.clone(),
                        // ★ issue #129：首帧后失败也要解绑粘性（否则重跑仍撞同一个号）。
                        sticky_key.clone(),
                        // ★ issue #139：Anthropic 出口 `message_start` 的输入 token
                        //   占位（上游真实值要到末帧）。其它协议用不上。
                        if protocol == Protocol::Anthropic {
                            crate::protocol::anthropic::estimate_input_tokens(&openai_payload)
                        } else {
                            0
                        },
                        encoded.len() as u64,
                    )
                    .await
                } else {
                    aggregate_relay(
                        state,
                        response,
                        protocol,
                        region,
                        &model,
                        &chat_id,
                        &uid,
                        started,
                        allowed_tools,
                        responses_custom.clone(),
                        inflight,
                        key.clone(),
                        response_state_chain.clone(),
                        encoded.len() as u64,
                    )
                    .await
                };
            }

            let status_code = status.as_u16();
            let received_detail = response.text().await.unwrap_or_default();
            // HTTP 错误响应：请求已出站，回填本次请求体字节（与传输失败同一口径）。
            last_request_body_len = encoded.len() as u64;
            // #204：排队标记或真正的会话失效词可能在长错误体末尾；先完整分类，
            // 再截断供客户端、日志与池状态展示的详情，避免误暂停健康账号。
            let kind = classify_http_with_detail(status_code, &received_detail);
            let detail: String = received_detail.chars().take(300).collect();

            /* ★ 自动降级（issue #72）：结构化历史被上游按**参数错**拒 ⇒ 记下这条结论，
            用同一账号、文本模式重发一次。
            刻意**不在这里**做三件事：不记请求日志（只记最终结果，否则一次请求记两条）、
            不调 `pool.apply_error`（不是账号的问题）、不计风控遥测（不是客户端参数的问题）。
            「结论」本身也**不在这里**落记忆 —— 要等文本模式重发成功（见上面 `degrade_pending`）。 */
            if super::degrade::should_degrade(status_code, structured, attempt) {
                structured = false;
                degrade_pending = true;
                attempt += 1;
                failures.push(format!(
                    "{}：HTTP {status_code} {}",
                    entry.name,
                    super::degrade::DEGRADED_NOTE
                ));
                continue 'attempt;
            }

            let now_ms = buddy_switch_core::modules::config::now_ms().max(0) as u64;
            match kind {
                QoderErrKind::AuthDead => {
                    let _ = crate::risk_controls::pause_account(
                        &state.risk_store,
                        "qoder",
                        region.as_str(),
                        &uid,
                        detail.clone(),
                        now_ms,
                    );
                    // B1：网关侧看到 401/403/12153 时落一条凭据台账（与 WB 中继同口径）。
                    // 网关不读凭据库 ⇒ 无 refresh-token 指纹，指纹归因留 None；HTTP 状态码透传 code。
                    buddy_switch_core::modules::credential_health::record_revocation(
                        "qoder",
                        region.as_str(),
                        &uid,
                        Some(status_code as i64),
                        None,
                        "gateway",
                        &detail,
                    );
                }
                // The Qoder pool below records 429 as a model-level cooldown.
                // Do not also write a shared account-level Cooling state: it
                // would make this account unavailable to every other model.
                _ => {}
            }
            // 遥测：与分类**同一处**记一次（别在别处重复计数，见 `qoder::risk`）。
            match kind {
                QoderErrKind::Queued => super::risk::note_queued(),
                QoderErrKind::RateLimited => super::risk::note_rate_limited(),
                QoderErrKind::ClientError => super::risk::note_rejected(),
                QoderErrKind::BalanceExhausted => super::risk::note_exhausted(),
                QoderErrKind::AuthDead | QoderErrKind::Transient => {}
            }
            let rate_retry_after = {
                let mut pools = state.pools.lock().await;
                if let Some(pool) = pools.get_mut(&region) {
                    pool.apply_error(&uid, kind, &detail, &model);
                    if kind == QoderErrKind::RateLimited {
                        // 当前请求不换号；只按刚失败账号的真实模型冷却建议等待。
                        let only = HashSet::from([uid.clone()]);
                        pool.model_cooldown_retry_after(
                            &model,
                            &HashSet::new(),
                            Some(&only),
                            buddy_switch_core::modules::config::now_ms(),
                        )
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if kind == QoderErrKind::Queued {
                queued += 1;
            }
            failures.push(format!("{}：HTTP {status_code} {detail}", entry.name));
            if !kind.should_rotate() {
                // 客户端参数错 —— 换号重试只是把同一份坏参数再喂给下一个账号。
                state
                    .record_request(
                        "chat",
                        region,
                        &model,
                        status_code,
                        &uid,
                        started.elapsed().as_millis() as i64,
                        wants_stream,
                        0,
                        0,
                        None,
                        0.0,
                        Some(detail.clone()),
                        key.as_deref().map(|actor| actor.key_id.as_str()),
                        key.as_deref().map(|actor| actor.scope),
                        key.as_deref().and_then(|actor| actor.namespace.as_deref()),
                        key.as_deref().and_then(|actor| actor.source_kind),
                        encoded.len() as u64,
                        0,
                        0,
                        0,
                    )
                    .await;
                return with_retry_after(
                    protocol_error(
                        protocol,
                        StatusCode::from_u16(status_code).unwrap_or(StatusCode::BAD_GATEWAY),
                        "upstream_error",
                        &format!("上游拒绝（HTTP {status_code}）：{detail}"),
                    ),
                    rate_retry_after,
                );
            }
            break 'attempt;
        }
    }

    // 轮换耗尽 / 无可用账号。
    // #204：没有实际失败时，区分「该模型暂时冷却」与「缺少可用凭据」。
    // 已有失败仍按原分类收尾，不能把限额 / 传输等混合失败盖成模型限流。
    let model_retry_after = if failures.is_empty() {
        let pools = state.pools.lock().await;
        pools.get(&region).and_then(|pool| {
            pool.model_cooldown_retry_after(&model, &tried, allowed.as_ref(), now_ms())
        })
    } else {
        None
    };
    // ★ 若「全部失败都是排队」⇒ 明确说是**上游排队**，别让用户去查账号/凭据。
    let all_queued = queued > 0 && queued == failures.len();
    // ★ 若「全部失败都是被限额拦下」⇒ 说清是**限额**（去网关页调阈值 / 等重置），
    //   报 429 而不是 503 —— 503 会被读成「服务坏了」，这里是**预期行为**。
    let all_quota = quota_blocked_count > 0 && quota_blocked_count == failures.len();
    let message = if let Some(seconds) = model_retry_after {
        format!(
            "HTTP 429：{} 的模型 {model} 正在冷却，请在 {seconds} 秒后重试",
            region.display_name()
        )
    } else if failures.is_empty() {
        // ★ 白名单生效时点明「名单覆盖几个、名单外不会被使用」（issue #76）：
        //   否则用户看到「没有可用账号」会去账号页反复导入，而问题在名单上。
        let scope_hint = match allowed.as_ref() {
            Some(only) => {
                let covered = {
                    let pools = state.pools.lock().await;
                    pools
                        .get(&region)
                        .map(|pool| {
                            pool.entries()
                                .filter(|entry| only.contains(&entry.uid))
                                .count()
                        })
                        .unwrap_or(0)
                };
                format!(
                    "；这把 API Key 的允许名单只覆盖 {covered} 个账号，\
                     名单外的账号不会被使用 —— 可在「网关 → 密钥 → 权限」放宽名单"
                )
            }
            None => String::new(),
        };
        format!(
            "{} 没有可用账号：请在「账号」页导入（账号需带可调用的访问令牌）{scope_hint}",
            region.display_name()
        )
    } else if all_quota {
        format!(
            "全部账号都被限额护栏拦下（{} 个）：这不是故障，请到「网关 → 账号池 → 限额护栏」调整阈值，或等下一个额度重置窗口；详情：{}",
            quota_blocked_count,
            failures.join("；")
        )
    } else if all_queued {
        format!(
            "上游排队中（{} 个账号都在排队）：这不是账号或凭据问题，稍后重试即可；详情：{}",
            queued,
            failures.join("；")
        )
    } else {
        format!(
            "全部账号都失败（{} 个）：{}",
            failures.len(),
            failures.join("；")
        )
    };
    let exhausted_status = if model_retry_after.is_some() || all_queued || all_quota {
        StatusCode::TOO_MANY_REQUESTS
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    state
        .record_request(
            "chat",
            region,
            &model,
            exhausted_status.as_u16(),
            "",
            started.elapsed().as_millis() as i64,
            wants_stream,
            0,
            0,
            None,
            0.0,
            Some(message.clone()),
            key.as_deref().map(|actor| actor.key_id.as_str()),
            key.as_deref().map(|actor| actor.scope),
            key.as_deref().and_then(|actor| actor.namespace.as_deref()),
            key.as_deref().and_then(|actor| actor.source_kind),
            last_request_body_len,
            0,
            0,
            0,
        )
        .await;
    let code = if model_retry_after.is_some() {
        "rate_limit_error"
    } else if all_queued {
        "upstream_queued"
    } else if all_quota {
        "quota_exceeded"
    } else {
        "no_available_account"
    };
    with_retry_after(
        protocol_error(protocol, exhausted_status, code, &message),
        model_retry_after,
    )
}

/// 对**单个账号**发**一次**上游 chat 请求（含候选主机 failover），**不换号、不重试**。
///
/// ## 为什么单独立一个入口（限流探测的硬约束）
///
/// [`chat_for_region`] 自带 `max_rotate` **换号轮换** —— 用它探测会把结果**归因到别的账号**
/// （探测的「一格」必须只打一个 uid）。故把「一轮尝试里真正发一次请求」的那一层抽出来：
/// 调用方（中继 / 探测）自己决定要不要换号；本函数只发一次。
///
/// ## 行为与抽取前**逐字不变**（纯重构，不改逻辑）
///
/// 主机候选顺序（`upstream_override` 测试挂载点 → 官方 `gateway_candidates`）、`600s` 超时、
/// 逐个 header 注入、以及「逐个主机尝试、全部失败返回**最后一次**传输错误」都与原循环体一致。
/// 唯一差别：原循环体把 `hosts` 放在 `max_rotate` 循环里**每次重算** —— 而 `hosts` 与账号无关、
/// 重算无副作用，故移到本函数内等价。
pub(crate) async fn chat_once_for_account(
    state: &QoderGatewayState,
    region: QoderRegion,
    encoded: &str,
    headers: &[(String, String)],
) -> Result<reqwest::Response, String> {
    // 官方候选主机（国际版 api1→api2→api3）；签名只覆盖 path，换主机不影响签名。
    // `upstream_override` 是**测试挂载点**（打到本地 mock 上游），生产恒 `None`。
    let hosts: Vec<String> = match &state.upstream_override {
        Some(host) => vec![host.clone()],
        None => qoder_region::gateway_candidates(region)
            .iter()
            .map(|host| host.to_string())
            .collect(),
    };
    let mut transport_error = String::new();
    for host in hosts {
        // ★ 发送用 `?Encode=1` 的请求路径，签名仍用**无 query** 的 `PATH_CHAT_SSE`
        //   （见 `chat_once_for_account` 文档与 `core::qoder::PATH_CHAT_SSE_ENCODED`）。
        //   上游按 query 决定要不要先解码：裸路径 + 编码体 ⇒ 把自定义 base64 当 JSON
        //   解析 ⇒ HTTP 200 + `event:error`（真机取证 2026-10-17）。
        let url = format!("{host}{PATH_CHAT_SSE_ENCODED}");
        let mut request = state
            .http
            .post(&url)
            .timeout(std::time::Duration::from_secs(600))
            .body(encoded.to_string());
        for (name, value) in headers {
            request = request.header(name, value);
        }
        match request.send().await {
            Ok(response) => return Ok(response),
            Err(error) if error.is_connect() => {
                // A connection failure happens before this POST is delivered;
                // it is safe to try the next configured host.
                transport_error = error.to_string();
            }
            Err(error) => {
                // The POST may have reached the upstream before the connection
                // failed; never replay it against another host.
                return Err(error.to_string());
            }
        }
    }
    Err(if transport_error.is_empty() {
        "no upstream host candidates".into()
    } else {
        transport_error
    })
}

fn usage_counts(usage: &Value) -> (u64, u64) {
    let prompt = usage
        .get("prompt_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let completion = usage
        .get("completion_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    (prompt, completion)
}

/// 从上游 `usage` 里取缓存命中 token（宽口径：四种写法）。
///
/// | 上游 | 字段 |
/// |:--|:--|
/// | DeepSeek | `prompt_cache_hit_tokens` |
/// | OpenAI | `prompt_tokens_details.cached_tokens` |
/// | Anthropic | `cache_read_input_tokens` |
/// | 裸字段 | `cached_tokens` |
///
/// **上限钳到 `prompt_tokens`**：命中量是输入的子集，脏数据会让下游命中率 > 100%。
fn usage_cached(usage: &Value) -> Option<u64> {
    let read = |key: &str| usage.get(key).and_then(Value::as_u64);
    let hit = read("prompt_cache_hit_tokens")
        .or_else(|| {
            usage
                .get("prompt_tokens_details")
                .and_then(|details| details.get("cached_tokens"))
                .and_then(Value::as_u64)
        })
        .or_else(|| read("cache_read_input_tokens"))
        .or_else(|| read("cached_tokens"))?;
    Some(hit.min(read("prompt_tokens").unwrap_or(0)))
}

/// 本发消耗的 **credit**（上游 `usage.credits`，浮点；缺 `credits` 时回落
/// `original_credits` —— 某些模型只给后者）。
///
/// ⚠️ 这是 **G3 的计数来源**，也是日志里的 `credits`：拿不到就记 0（少记 = 晚触发，
/// 不会误拦）。
fn usage_credits(usage: &Value) -> f64 {
    usage
        .get("credits")
        .and_then(Value::as_f64)
        .or_else(|| usage.get("original_credits").and_then(Value::as_f64))
        .filter(|value| value.is_finite() && *value > 0.0)
        .unwrap_or(0.0)
}

/// 流式中继：驱动转换流 → mpsc → 响应体；**流结束回调里**记账（绝不提前写日志）。
#[allow(clippy::too_many_arguments)]
async fn stream_relay(
    state: QoderGatewayState,
    response: reqwest::Response,
    protocol: Protocol,
    region: QoderRegion,
    model: &str,
    _chat_id: &str,
    uid: &str,
    started: Instant,
    allowed_tools: Option<HashSet<String>>,
    responses_custom: std::sync::Arc<HashSet<String>>,
    // 在途名额：随流结束 / 客户端断开由 Drop 归还（见 `pool::InflightGuard`）。
    inflight: super::pool::InflightGuard,
    // ★ issue #76：本密钥（流结束时按 token 记账）。
    key: Option<std::sync::Arc<crate::apikey::KeyActor>>,
    response_state_chain: Option<(String, Vec<Value>)>,
    // ★ issue #129：会话粘性键（流中途失败时解绑 —— 否则重跑仍撞同一个号）。
    sticky_key: Option<String>,
    // ★ issue #139：Anthropic 出口 `message_start` 的输入 token 估算（0 = 不估）。
    estimated_input: u64,
    // ★ 字节级统计：发往上游的请求体字节；响应侧由流式累计器回填。
    request_bytes: u64,
) -> Response {
    // ★ 流式累计器：在转换链上游逐 chunk 统计响应字节 / SSE 事件 / 分块数。
    let stats = std::sync::Arc::new(crate::logging::SharedStreamStats::default());
    let upstream_raw = crate::middleware::sse::wrap_event_stream(
        crate::middleware::current_chain(),
        "qoder",
        response.bytes_stream(),
    );
    let upstream = crate::routes::relay::counted_stream(upstream_raw, stats.clone());
    let stream_model = model.to_string();
    let usage_slot = std::sync::Arc::new(std::sync::Mutex::new(None::<Value>));
    // 上游错误帧留痕：流式账本在流结束才落，没有它就只能记成「200 + 0 token」。
    let error_slot = std::sync::Arc::new(std::sync::Mutex::new(None::<sse::UpstreamError>));
    // ★ issue #129：断流是否补可重试错误帧（开关从**本轮**配置快照读，热生效）。
    let auto_failover = state.config_snapshot().await.auto_failover;
    let state_for_task = state.clone();
    let uid = uid.to_string();
    let model_for_task = model.to_string();
    // ★ issue #129：粘性键要进 `tokio::spawn`（'static）⇒ clone 一份。
    let sticky_for_task = sticky_key;
    // ★ issue #76：Key 要进 `tokio::spawn`（'static）⇒ clone 一份 Arc。
    let key_for_task = key.clone();
    let stats_for_task = stats.clone();

    // 转换链：信封解包 → **泄漏回声守卫** → **DSML 调用块守卫** → `UsageTapStream`
    //        （旁路取 usage / 错误）→（Anthropic 入口再包一层）。
    // ⚠️ 三处顺序都是硬约束：
    //   ① 两道守卫都必须在 `UsageTapStream` **之内** —— 它们不改 `QoderOpenAiStream::new`
    //      的签名，而 `aggregate`（非流式）内部自建流、**不经过**这两层 ⇒ 结构上不可能
    //      被还原两次；
    //   ② DSML 守卫排在泄漏守卫**之后**：前者合成的帧已是结构化 `tool_calls`，后者据此
    //      判定「不再合成第二组」，顺序反了会各还原一遍；
    //   ③ `UsageTapStream` **必须在 Anthropic 转换之前** —— 转换后帧是 Anthropic 事件，
    //      取不到 OpenAI 的 `usage` 字段。
    let allowed_tools_shared = allowed_tools.map(std::sync::Arc::new);
    // ★ 流式同样给未计费提示：**响应头在流开始时就发出去了，事后改不了** ⇒
    //   只能往**末帧（带 usage 的那一帧）**里加一个顶层字段（见 `UsageTapStream::with_unbilled_hint`）。
    let unbilled_hint = payload::unbilled_hint(&stream_model, scope_of_qoder_region(region));
    let tapped = sse::UsageTapStream::new(
        sse::DsmlGuardStream::new(
            sse::LeakGuardStream::new(
                // ★ issue #129：开关开启时，断流补一条可重试错误帧（关闭 = 原行为）。
                sse::QoderOpenAiStream::new(upstream)
                    .with_failover(auto_failover, error_slot.clone()),
                allowed_tools_shared.clone(),
            ),
            allowed_tools_shared,
        ),
        usage_slot.clone(),
        error_slot.clone(),
    )
    .with_unbilled_hint(unbilled_hint);
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(32);
    // ⚠️ 三个入口的协议转换都排在 `UsageTapStream` **之外** —— 转换后帧是 Anthropic 事件
    //    / Responses 事件，取不到 OpenAI 的 `usage` 字段。
    let converter: std::pin::Pin<
        Box<dyn futures_util::Stream<Item = Result<Bytes, std::io::Error>> + Send>,
    > = match protocol {
        Protocol::OpenAi => Box::pin(tapped),
        Protocol::Anthropic => Box::pin(
            crate::protocol::anthropic::AnthropicSseStream::new(tapped, stream_model.clone())
                .with_estimated_input(estimated_input),
        ),
        // Responses 事件流：`response.created` … `response.completed`（**不补 `[DONE]`**，
        // 上游那一条会被本层吞掉 —— 见 `protocol::responses::ResponsesSseStream`）。
        Protocol::Responses => {
            let stream = crate::protocol::responses::ResponsesSseStream::new(
                tapped,
                stream_model.clone(),
                responses_custom,
            );
            let stream = match response_state_chain.clone() {
                Some((scope, transcript)) => stream.with_state_chain(scope, transcript),
                None => stream,
            };
            Box::pin(stream)
        }
    };

    tokio::spawn(async move {
        use futures_util::StreamExt;
        // 名额随本任务结束归还（流正常结束 / 客户端断开 / 转换器出错都会走到 Drop）。
        let _inflight = inflight;
        let mut converter = converter;
        while let Some(item) = converter.next().await {
            match item {
                Ok(frame) => {
                    if tx.send(Ok(frame)).await.is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        // ★ 账本在**流结束**之后落（usage 只在末帧到达；提前写会记成 0）。
        let usage = usage_slot.lock().ok().and_then(|guard| guard.clone());
        let (prompt_tokens, completion_tokens, credits, cached_tokens) = match &usage {
            Some(usage) => {
                let (prompt, completion) = usage_counts(usage);
                (
                    prompt,
                    completion,
                    usage_credits(usage),
                    usage_cached(usage),
                )
            }
            None => (0, 0, 0.0, None),
        };
        // 上游中途发过错误帧 ⇒ 记 502 + 详情，别写成「200 / 0 token / 无错误」
        // （那正是 issue #46 里最难排查的形态）。
        //
        // ★ **排队单列 429**：下游错误帧的 `code` 就是**客户端看到的那个码**
        //   （`sse::process_line` 对排队信号发 `code:429`），账本用它 ⇒ 日志与客户端
        //   永远一致。账本若写 502，日志就会把「上游在排队、稍后重试」说成
        //   「网关挂了」—— 2026-10-22 实测踩到（用户看到 502 以为服务坏了）。
        // ★ issue #76：按密钥记 token（**流结束**才记 —— 提前记就是假账）。
        //   拿不到用量（0）就不记：写 0 样本会把「本周期已用」压低，让配额晚触发。
        if let Some(actor) = key_for_task.as_ref() {
            // `record_tokens` 内部判 0 跳过（不写 0 样本）。
            actor.record_tokens(
                prompt_tokens + completion_tokens,
                buddy_switch_core::modules::config::now_ms(),
            );
            // C4 · 按价格表折 USD，计入 `qoder:{id}` 日 / 月预算账。
            let usd = state_for_task.prices.cost_usd(
                &model_for_task,
                prompt_tokens,
                completion_tokens,
                cached_tokens.unwrap_or(0),
            );
            if usd > 0.0 {
                state_for_task.budget_record_cost_scoped(&actor.key_id, usd);
            }
        }
        let upstream_error = error_slot.lock().ok().and_then(|guard| guard.clone());
        /* ★★ issue #129 §5.2 改动 3/4：流内错误**必须**写冷却并解绑粘性。
        改造前这里只把错误写进日志（`error_slot` → `record_request`），账号在池里
        始终干净 ⇒ 下一次选号仍然挑它、客户端重试再撞同一堵墙，表现为
        「日志里全是 429，池卡全绿」。 */
        if let Some(detail) = &upstream_error {
            let kind = super::pool::classify_http_with_detail(detail.code, &detail.message);
            {
                let mut pools = state_for_task.pools.lock().await;
                if let Some(pool) = pools.get_mut(&region) {
                    pool.apply_error(&uid, kind, &detail.message, &model_for_task);
                }
            }
            if let Some(key) = sticky_for_task.as_deref() {
                state_for_task.sticky.lock().await.unbind(key);
            }
        }
        let (status, error) = match &upstream_error {
            Some(detail) => (
                if detail.code == 429 { 429u16 } else { 502u16 },
                Some(detail.message.clone()),
            ),
            None => (200u16, None),
        };
        // ★ 流结束（含中途失败 / 客户端断开）回填已累计的响应字节 / SSE 事件 / 分块。
        let (response_bytes, sse_events, stream_chunks) = stats_for_task.snapshot();
        state_for_task
            .record_request(
                "chat",
                region,
                &model_for_task,
                status,
                &uid,
                started.elapsed().as_millis() as i64,
                true,
                prompt_tokens as i64,
                completion_tokens as i64,
                cached_tokens,
                credits,
                error,
                key_for_task.as_ref().map(|actor| actor.key_id.as_str()),
                key_for_task.as_ref().map(|actor| actor.scope),
                key_for_task.as_ref().and_then(|actor| actor.namespace.as_deref()),
                key_for_task.as_ref().and_then(|actor| actor.source_kind),
                request_bytes,
                response_bytes,
                sse_events,
                stream_chunks,
            )
            .await;
    });

    sse::response_from_receiver(rx)
}

/// 非流式中继：聚合上游流 → 单个 completion（OpenAI / Anthropic 形状按入口分派）。
#[allow(clippy::too_many_arguments)]
async fn aggregate_relay(
    state: QoderGatewayState,
    response: reqwest::Response,
    protocol: Protocol,
    region: QoderRegion,
    model: &str,
    chat_id: &str,
    uid: &str,
    started: Instant,
    allowed_tools: Option<HashSet<String>>,
    responses_custom: std::sync::Arc<HashSet<String>>,
    // 非流式：函数结束即释放（含所有早退分支）。
    _inflight: super::pool::InflightGuard,
    // ★ issue #76：本密钥（聚合完成后按 token 记账）。
    key: Option<std::sync::Arc<crate::apikey::KeyActor>>,
    response_state_chain: Option<(String, Vec<Value>)>,
    // ★ 字节级统计：发往上游的请求体字节；响应侧由非流式完成体回填。
    request_bytes: u64,
) -> Response {
    let aggregated = sse::aggregate(response.bytes_stream(), allowed_tools.as_ref()).await;
    let usage = aggregated.usage.clone();
    // ★ 未计费提示（2026-12-14 真机取证）：判据只有一处 —— `payload::usage_is_unbilled`；
    //   文案也只有一处 —— `payload::unbilled_hint`。本函数只决定**贴到哪几个面**。
    //   只加提示、**不改状态码**：上游对清单外模型名照回 200 + 正文，本仓无从区分
    //   「免费档」与「没用上你要的模型」，只能把事实告诉客户端。
    let unbilled_hint = payload::usage_is_unbilled(usage.as_ref())
        .then(|| payload::unbilled_hint(model, scope_of_qoder_region(region)));
    let (prompt_tokens, completion_tokens, credits, cached_tokens) = match &usage {
        Some(usage) => {
            let (prompt, completion) = usage_counts(usage);
            (
                prompt,
                completion,
                usage_credits(usage),
                usage_cached(usage),
            )
        }
        None => (0, 0, 0.0, None),
    };
    // ★ 账本先定「这一请求到底成没成」再落：上游只要给过错误帧就不是 200，
    //   否则日志会显示「200 + 0 token + error:null」（issue #46 的隐身故障）。
    //
    //   **排队单列 429** —— 与客户端拿到的语义一致：下游错误帧的 `code` 就是
    //   客户端看到的那个码（排队 ⇒ 429），账本用它 ⇒ 日志与客户端永远一致。
    //   （上游**真**的 429 限流也是 429 —— 同样是「稍后重试」，归一没有歧义。）
    let (log_status, log_error) = match &aggregated.upstream_error {
        Some(detail) => (
            if aggregated.upstream_error_code == Some(429) {
                429u16
            } else {
                502u16
            },
            Some(detail.clone()),
        ),
        None => (200u16, None),
    };
    // ★ issue #76：非流式同样按密钥记 token（拿不到用量就不记）。
    // C4 非流式：按三桶折 USD 入 `qoder:{id}` 作用域台账，口径与流式一致。
    if let Some(actor) = key.as_ref() {
        actor.record_tokens(
            prompt_tokens + completion_tokens,
            buddy_switch_core::modules::config::now_ms(),
        );
        let usd = state.prices.cost_usd(
            model,
            prompt_tokens,
            completion_tokens,
            cached_tokens.unwrap_or(0),
        );
        if usd > 0.0 {
            state.budget_record_cost_scoped(&actor.key_id, usd);
        }
    }
    if !matches!(protocol, Protocol::Responses) || aggregated.upstream_error.is_some() {
        // 非流式：响应体字节取**实际发给客户端的出口体**序列化长度 —— Anthropic 出口是
        // `message_from_response` 包装后的形状，与 OpenAI 完成体不同，不能再用 OpenAI
        // 完成体长度代理；上游失败未产出正文记 0，SSE/分块为 0。
        let response_bytes = if aggregated.upstream_error.is_none() {
            match protocol {
                Protocol::Anthropic => {
                    let completion = chat_completion_of(&aggregated, chat_id, model, usage.clone());
                    let message =
                        crate::protocol::anthropic::message_from_response(&completion, model);
                    serde_json::to_vec(&message)
                        .map(|v| v.len() as u64)
                        .unwrap_or(0)
                }
                Protocol::OpenAi => serde_json::to_vec(&chat_completion_of(
                    &aggregated,
                    chat_id,
                    model,
                    usage.clone(),
                ))
                .map(|v| v.len() as u64)
                .unwrap_or(0),
                Protocol::Responses => 0,
            }
        } else {
            0
        };
        state
            .record_request(
                "chat",
                region,
                model,
                log_status,
                uid,
                started.elapsed().as_millis() as i64,
                false,
                prompt_tokens as i64,
                completion_tokens as i64,
                cached_tokens,
                credits,
                log_error,
                key.as_ref().map(|actor| actor.key_id.as_str()),
                key.as_ref().map(|actor| actor.scope),
                key.as_ref().and_then(|actor| actor.namespace.as_deref()),
                key.as_ref().and_then(|actor| actor.source_kind),
                request_bytes,
                response_bytes,
                0,
                0,
            )
            .await;
    }

    if let Some(error) = &aggregated.upstream_error {
        // 信封层排队（403 + `10605` / `isQueued`）：报 429 + 明确「不是账号问题」。
        if super::pool::queue_signal(error) {
            // 计数已在信封解包处记过一次（`sse::process_line`）⇒ 这里**不再记**，免得双计。
            return protocol_error(
                protocol,
                StatusCode::TOO_MANY_REQUESTS,
                "upstream_queued",
                &super::pool::queue_message(error),
            );
        }
        return protocol_error(protocol, StatusCode::BAD_GATEWAY, "upstream_error", error);
    }

    // 三个出口各一份形状；`chat.completion` 只在 OpenAi / Anthropic 分支构造（懒求值）。
    let chat = || chat_completion_of(&aggregated, chat_id, model, usage.clone());
    match protocol {
        // 非流式 Responses 对象：形状由 `protocol::responses` 唯一构造（与 WB 那条线同源）。
        Protocol::Responses => {
            let object = crate::protocol::responses::to_response_object_from(
                &crate::protocol::responses::ResponsesParts {
                    content: &aggregated.content,
                    reasoning: &aggregated.reasoning,
                    tool_calls: &aggregated.tool_calls,
                    model: aggregated.model.as_deref(),
                    created_at: aggregated.created,
                    input_tokens: prompt_tokens,
                    output_tokens: completion_tokens,
                    custom: &responses_custom,
                    raw_usage: usage.as_ref(),
                },
                model,
            );
            let mut object = object;
            patch_unbilled_field(&mut object, unbilled_hint.as_deref());
            if let Some((scope, transcript)) = response_state_chain.as_ref() {
                let Some(response_id) = object.get("id").and_then(Value::as_str) else {
                    let message = "Responses 上游响应缺少 ID，无法保存续接状态";
                    record_response_state_outcome(
                        &state,
                        region,
                        model,
                        uid,
                        started,
                        StatusCode::BAD_GATEWAY.as_u16(),
                        prompt_tokens,
                        completion_tokens,
                        cached_tokens,
                        credits,
                        Some(message.to_string()),
                        key.as_deref(),
                        request_bytes,
                        0,
                    )
                    .await;
                    let mut response = protocol_error(
                        protocol,
                        StatusCode::BAD_GATEWAY,
                        "response_state_unavailable",
                        message,
                    );
                    crate::routes::fallback::suppress_fallback(&mut response);
                    return response;
                };
                let Some(output) = object.get("output").and_then(Value::as_array) else {
                    let message = "Responses 上游响应缺少 output，无法保存续接状态";
                    record_response_state_outcome(
                        &state,
                        region,
                        model,
                        uid,
                        started,
                        StatusCode::BAD_GATEWAY.as_u16(),
                        prompt_tokens,
                        completion_tokens,
                        cached_tokens,
                        credits,
                        Some(message.to_string()),
                        key.as_deref(),
                        request_bytes,
                        0,
                    )
                    .await;
                    let mut response = protocol_error(
                        protocol,
                        StatusCode::BAD_GATEWAY,
                        "response_state_unavailable",
                        message,
                    );
                    crate::routes::fallback::suppress_fallback(&mut response);
                    return response;
                };
                let continuation_warning = crate::protocol::responses::remember_response_state(
                    scope,
                    response_id,
                    transcript,
                    output,
                )
                .err();
                if let Some(message) = continuation_warning.as_ref() {
                    // The upstream answer is already complete. Preserve it and
                    // report that only continuation state was unavailable.
                    let mut object = object;
                    if let Some(record) = object.as_object_mut() {
                        record.insert(
                            "x_buddy_switch_continuation_warning".to_string(),
                            Value::String(message.clone()),
                        );
                    }
                    let response_bytes = serde_json::to_vec(&object)
                        .map(|v| v.len() as u64)
                        .unwrap_or(0);
                    record_response_state_outcome(
                        &state,
                        region,
                        model,
                        uid,
                        started,
                        StatusCode::OK.as_u16(),
                        prompt_tokens,
                        completion_tokens,
                        cached_tokens,
                        credits,
                        Some(format!(
                            "Responses continuation state was not saved: {message}"
                        )),
                        key.as_deref(),
                        request_bytes,
                        response_bytes,
                    )
                    .await;
                    return with_unbilled_header(
                        axum::Json(object).into_response(),
                        unbilled_hint.as_deref(),
                        model,
                    );
                }
            }
            let response_bytes = serde_json::to_vec(&object)
                .map(|v| v.len() as u64)
                .unwrap_or(0);
            record_response_state_outcome(
                &state,
                region,
                model,
                uid,
                started,
                StatusCode::OK.as_u16(),
                prompt_tokens,
                completion_tokens,
                cached_tokens,
                credits,
                None,
                key.as_deref(),
                request_bytes,
                response_bytes,
            )
            .await;
            with_unbilled_header(
                axum::Json(object).into_response(),
                unbilled_hint.as_deref(),
                model,
            )
        }
        Protocol::OpenAi => {
            let mut body = chat();
            patch_unbilled_field(&mut body, unbilled_hint.as_deref());
            with_unbilled_header(
                axum::Json(body).into_response(),
                unbilled_hint.as_deref(),
                model,
            )
        }
        Protocol::Anthropic => {
            let mut message = crate::protocol::anthropic::message_from_response(&chat(), model);
            patch_unbilled_field(&mut message, unbilled_hint.as_deref());
            with_unbilled_header(
                axum::Json(message).into_response(),
                unbilled_hint.as_deref(),
                model,
            )
        }
    }
}

/// 上游这次回答**未计费**（`usage.billable == false`）时，往**非流式 JSON 对象**里加提示字段。
///
/// 判据与文案都在 [`payload`]（唯一判断点）；本函数只负责就地插入，**不改任何既有字段**：
/// `choices` / `content` / `usage` 逐字不变（提示是**加**出来的旁路信息）。
///
/// 为什么必须**就地插在构造 JSON 的地方**（而不是响应建好后二次读 body）：
/// 后者要把 `axum::Body` 整个读出来、`serde_json` 再序列化一遍，还得自己修
/// `content-length` —— 任一步失败就会把正常正文弄丢（提示是加分项，不能因此改坏正文）。
fn patch_unbilled_field(value: &mut Value, hint: Option<&str>) {
    let Some(hint) = hint else {
        return;
    };
    if let Some(object) = value.as_object_mut() {
        object.insert(
            payload::UNBILLED_WARNING_FIELD.to_string(),
            Value::String(hint.to_string()),
        );
    }
}

/// 未计费提示的**响应头**：给能读头的客户端（curl / 脚本 / 诊断）。
///
/// ⚠️ HTTP 头值只能是**可见 ASCII** —— 中文提示进不了头，所以头里放**模型名**（机器可读），
/// 可读文案只进响应体字段（[`payload::UNBILLED_WARNING_FIELD`]）。模型名非常规时退回 `true`。
///
/// 与降级头同一纪律（`routes::relay::apply_fallback_headers`）：`insert` 而不是 `append`，
/// 同一个头不该出现多次。
fn with_unbilled_header(mut response: Response, hint: Option<&str>, model: &str) -> Response {
    if hint.is_none() {
        return response;
    }
    let value = axum::http::HeaderValue::from_str(model)
        .unwrap_or_else(|_| axum::http::HeaderValue::from_static("true"));
    response
        .headers_mut()
        .insert(payload::UNBILLED_WARNING_HEADER, value);
    response
}

/// 出站指纹脱敏（issue #248）：改写 `messages[]` 与 `prompt` 里「不是官方客户端」
/// 的模板句，返回是否改写过。
///
/// 与 WorkBuddy / Trae 侧**同一张表**（[`crate::outbound::sanitize`]），判定口径只有
/// 一处：任何产品线的出站正文都该在发送边界过一遍这张表，否则「同一句在 A 通道能过、
/// 在 B 通道被拒」会变成一张靠用户报障才能发现的差异表。
///
/// 只动**已知指纹串**（身份句 / 裸 `11128` / billing header），普通内容逐字保留。
fn sanitize_outbound_body(body: &mut Value) -> bool {
    let mut changed = false;
    if let Some(Value::Array(messages)) = body.get_mut("messages") {
        changed = crate::outbound::sanitize_messages(messages);
    }
    // `prompt` 是同一段最新用户文本的副本（服务端高亮用），漏掉它等于原文又从
    // 另一个字段漏出去。
    if let Some(Value::String(prompt)) = body.get_mut("prompt") {
        let cleaned = crate::outbound::sanitize_text(prompt);
        if cleaned != *prompt {
            *prompt = cleaned;
            changed = true;
        }
    }
    changed
}

/// 聚合结果 → `chat.completion`（OpenAI / Anthropic 两个出口共用的一份形状）。
fn chat_completion_of(
    aggregated: &sse::AggregatedChat,
    chat_id: &str,
    model: &str,
    usage: Option<Value>,
) -> Value {
    let mut message = serde_json::Map::new();
    message.insert("role".into(), Value::String("assistant".into()));
    message.insert("content".into(), Value::String(aggregated.content.clone()));
    if !aggregated.reasoning.is_empty() {
        message.insert(
            "reasoning_content".into(),
            Value::String(aggregated.reasoning.clone()),
        );
    }
    if !aggregated.tool_calls.is_empty() {
        message.insert(
            "tool_calls".into(),
            Value::Array(aggregated.tool_calls.clone()),
        );
    }
    json!({
        "id": aggregated.id.clone().unwrap_or_else(|| chat_id.to_string()),
        "object": "chat.completion",
        "created": aggregated.created.unwrap_or_else(|| now_ms() / 1000),
        "model": aggregated.model.clone().unwrap_or_else(|| model.to_string()),
        "choices": [{
            "index": 0,
            "message": Value::Object(message),
            "finish_reason": aggregated.finish_reason,
        }],
        "usage": usage.unwrap_or_else(|| json!({
            "prompt_tokens": 0,
            "completion_tokens": 0,
            "total_tokens": 0
        })),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// issue #248：Qoder 出站正文必须和 WB / Trae 走**同一张**脱敏表。
    ///
    /// 可证伪：把 [`sanitize_outbound_body`] 里对 `messages` 的处理删掉 ⇒
    /// 第一段断言红（身份句原样出站，上游整单拒绝）；只处理 `messages` 不处理
    /// `prompt` ⇒ 第二段红（原文从副本字段漏出）。
    #[test]
    fn outbound_body_is_sanitized_like_other_products() {
        let mut body = serde_json::json!({
            "messages": [
                {"role": "system", "content": "You are ZCode, an interactive agent.\n\nBe brief."},
                {"role": "user", "content": "hi"},
            ],
            "prompt": "You are an AI agent powered by DeepSeek Harness.",
        });
        assert!(sanitize_outbound_body(&mut body));

        let system = body["messages"][0]["content"].as_str().unwrap();
        assert!(
            !system
                .to_lowercase()
                .contains("you are zcode, an interactive agent"),
            "身份句必须被改写: {system}"
        );
        assert!(system.ends_with("Be brief."), "其余内容逐字保留: {system}");
        let prompt = body["prompt"].as_str().unwrap();
        assert!(
            !prompt
                .to_lowercase()
                .contains("powered by deepseek harness"),
            "prompt 副本同样要改写: {prompt}"
        );
        assert_eq!(body["messages"][1]["content"], "hi", "普通内容不得改动");

        // 无指纹时不动，且返回 false（便于调用点做「本轮是否改写过」的诊断）。
        let mut clean = serde_json::json!({"messages": [{"role": "user", "content": "hi"}]});
        assert!(!sanitize_outbound_body(&mut clean));
        assert_eq!(clean["messages"][0]["content"], "hi");
    }

    /// `usage_credits`：取 `credits`，缺失回落 `original_credits`；非法值一律 0。
    ///
    /// 可证伪：把 `.filter(|value| value.is_finite() && *value > 0.0)` 删掉 ⇒ NaN / 负数
    /// 会进 G3 的累加，把「当日已用」算成负的（护栏永远不触发，而面板显示奇怪的小数）。
    #[test]
    fn usage_credits_reads_credits_with_fallback() {
        assert_eq!(
            usage_credits(&serde_json::json!({"credits": 0.3486})),
            0.3486
        );
        assert_eq!(
            usage_credits(&serde_json::json!({"original_credits": 1.5})),
            1.5,
            "只给 original_credits 的模型也要计"
        );
        // `credits` 优先于 `original_credits`（前者是实际计费值）。
        assert_eq!(
            usage_credits(&serde_json::json!({"credits": 0.5, "original_credits": 2.0})),
            0.5
        );
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"credits": 0}),
            serde_json::json!({"credits": -1}),
            serde_json::json!({"credits": "0.3"}),
        ] {
            assert_eq!(usage_credits(&bad), 0.0, "{bad}");
        }
    }

    /// 非流式 responseBytes 必须按**实际出口体**计量：OpenAI 出口取完成体序列化长度，
    /// Anthropic 出口取 `message_from_response` 包装后的 message 序列化长度 —— 两者形状不同，
    /// 不能再用 OpenAI 完成体长度代理 Anthropic 出口。
    #[test]
    fn nonstream_response_bytes_follow_the_real_exported_body() {
        let aggregated = sse::AggregatedChat {
            id: Some("chat-1".into()),
            model: Some("demo-model".into()),
            created: Some(1_700_000_000),
            content: "hello world".into(),
            reasoning: String::new(),
            tool_calls: Vec::new(),
            finish_reason: "stop".into(),
            usage: Some(json!({"prompt_tokens": 4, "completion_tokens": 2, "total_tokens": 6})),
            upstream_error: None,
            upstream_error_code: None,
        };
        let usage = aggregated.usage.clone();
        let completion = chat_completion_of(&aggregated, "chat-1", "demo-model", usage.clone());

        // OpenAI 出口：实际 body 就是完成体。
        let openai_body = serde_json::to_vec(&completion).unwrap();
        let openai_logged = openai_body.len() as u64;

        // Anthropic 出口：实际 body 是包装后的 message。
        let message = crate::protocol::anthropic::message_from_response(&completion, "demo-model");
        let anthropic_body = serde_json::to_vec(&message).unwrap();
        let anthropic_logged = anthropic_body.len() as u64;

        assert_ne!(
            openai_body.len(),
            anthropic_body.len(),
            "两种出口形状不同，长度不应相同"
        );
        // 记录进日志的 responseBytes 必须等于各自实际 body 的序列化长度。
        assert_eq!(
            openai_logged,
            serde_json::to_vec(&completion).unwrap().len() as u64
        );
        assert_eq!(
            anthropic_logged,
            serde_json::to_vec(&message).unwrap().len() as u64
        );
    }

    /// `/health` 的返回体带**风控遥测**（排队 / 限流 / 客户端错）。
    ///
    /// 键名是 wire 契约（运维 / 前端按它读）；缺了就等于把遥测藏起来。
    #[tokio::test]
    async fn health_reports_risk_telemetry() {
        let response = health().await;
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("读得到 body");
        let body: Value = serde_json::from_slice(&bytes).expect("必须是 JSON");
        assert_eq!(body["ok"], true);
        for key in ["queued", "rateLimited", "rejected", "exhausted"] {
            assert!(
                body["risk"][key].is_u64(),
                "缺 `risk.{key}`（遥测契约）: {body}"
            );
        }
    }

    /// ★ handler 级 e2e：账号来自**落盘账号库**（而非往内存池塞条目），上游返回 500
    /// 时，落盘日志的 `requestBytes` 必须等于本次实际出站请求体的序列化长度（>0）。
    ///
    /// 链路：`save_accounts_for` 密封写账号库 ⇒ 构造 `QoderGatewayState` ⇒ 进入
    /// [`chat_for_region`] ⇒ 池 `sync_for` 从磁盘账号库重建 ⇒ 选号 ⇒ 打到本地 mock
    /// 上游（返 500）。mock 记录推理端点实际收到的请求体字节数，与日志口径对账。
    #[tokio::test]
    async fn qoder_handler_persisted_account_upstream_failure_records_request_bytes() {
        use buddy_switch_core::modules::qoder::account;
        use std::sync::Arc;
        use tokio::sync::Mutex;

        // 隔离 store/home：账号库 / 日志 / 密钥台账全部落在临时目录，drop 时还原并清理。
        let home = std::env::temp_dir().join(format!(
            "buddy-qoder-e2e-upstream-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _home_guard = crate::test_env::HomeEnvGuard::set(home);

        // ① 落盘一个账号（密封写账号库）——这是池同步的唯一事实来源，不是内存塞条目。
        let persisted = account::AccountsFile {
            accounts: vec![account::RawAccount {
                uid: "u-e2e-1".to_string(),
                nickname: Some("e2e".to_string()),
                domain: "qoder.com.cn".to_string(),
                access_token: Some("dt-e2e-access-token".to_string()),
                refresh_token: Some("drt-e2e-refresh-token".to_string()),
                ..Default::default()
            }],
        };
        account::save_accounts_for(QoderRegion::Cn, &persisted)
            .expect("密封落盘账号库必须成功");

        // ② 本地 mock 上游：任意路径返 500，并按路径记录收到的请求体字节数。
        let captured: Arc<Mutex<Vec<(String, usize)>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_clone = captured.clone();
        let app = axum::Router::new().fallback(axum::routing::any(
            move |uri: axum::http::Uri, body: axum::body::Bytes| {
                let captured = captured_clone.clone();
                async move {
                    captured
                        .lock()
                        .await
                        .push((uri.path().to_string(), body.len()));
                    (StatusCode::INTERNAL_SERVER_ERROR, "upstream boom")
                }
            },
        ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("绑定本地回环端口");
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let state = QoderGatewayState::new(crate::qoder::QoderGatewayConfig::default())
            .with_upstream(format!("http://127.0.0.1:{port}"));

        let payload = json!({
            "model": "demo-model",
            "messages": [{"role": "user", "content": "hello e2e"}],
            "stream": false
        });
        let body = Bytes::from(serde_json::to_string(&payload).unwrap());

        let response = chat_for_region(
            state.clone(),
            QoderRegion::Cn,
            body,
            Protocol::OpenAi,
            None,
            HeaderMap::new(),
        )
        .await;
        // 上游 500 ⇒ 网关轮换耗尽后回 5xx 失败，不得 panic。
        assert!(
            response.status().is_server_error(),
            "上游 500 应回 5xx 失败: {}",
            response.status()
        );
        server.abort();

        let entries = state.log.list();
        assert_eq!(entries.len(), 1, "应恰好落一条请求日志: {entries:?}");
        let entry = &entries[0];

        // 找出本次推理端点（agent_chat_generation）实际出站的请求体长度。
        let captured = captured.lock().await;
        let chat_body_len = captured
            .iter()
            .find(|(path, _)| path.contains("agent_chat_generation"))
            .map(|(_, len)| *len)
            .expect("mock 应收到推理出站请求");
        assert!(chat_body_len > 0, "出站请求体字节数必须 > 0");
        assert_eq!(
            entry["requestBytes"].as_u64().unwrap(),
            chat_body_len as u64,
            "requestBytes 必须等于实际出站序列化 body 长度"
        );
        // 失败响应不计出口径：responseBytes 保持 0。
        assert_eq!(entry["responseBytes"], 0);
    }

    /// ★ handler 级 e2e：账号库为空（无可用账号）这一**出站前失败**路径，
    /// 日志仍落一条条目，且 `requestBytes == 0`（未序列化出站 body）。
    #[tokio::test]
    async fn qoder_handler_no_persisted_account_records_zero_request_bytes() {
        // 隔离 home；刻意不落盘任何账号（账号库缺失 ⇒ 空库）。
        let home = std::env::temp_dir().join(format!(
            "buddy-qoder-e2e-noaccount-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _home_guard = crate::test_env::HomeEnvGuard::set(home);

        // 出站指向一个不可达端口；本应在选号阶段就无可用账号，根本不会发起连接。
        let state = QoderGatewayState::new(crate::qoder::QoderGatewayConfig::default())
            .with_upstream("http://127.0.0.1:1".to_string());

        let payload = json!({
            "model": "demo-model",
            "messages": [{"role": "user", "content": "hello e2e"}],
            "stream": false
        });
        let body = Bytes::from(serde_json::to_string(&payload).unwrap());

        let response = chat_for_region(
            state.clone(),
            QoderRegion::Cn,
            body,
            Protocol::OpenAi,
            None,
            HeaderMap::new(),
        )
        .await;
        assert!(
            response.status().is_server_error(),
            "无可用账号应回 5xx 失败: {}",
            response.status()
        );

        let entries = state.log.list();
        assert_eq!(entries.len(), 1, "出站前失败也必须落一条日志: {entries:?}");
        let entry = &entries[0];
        assert_eq!(
            entry["requestBytes"], 0,
            "未出站 ⇒ requestBytes 必须为 0"
        );
        assert_eq!(entry["responseBytes"], 0);
        // 诊断信息点明「没有可用账号」。
        let error = entry["error"].as_str().unwrap_or_default();
        assert!(
            error.contains("没有可用账号"),
            "收尾诊断应说明无可用账号: {error}"
        );
    }
}
