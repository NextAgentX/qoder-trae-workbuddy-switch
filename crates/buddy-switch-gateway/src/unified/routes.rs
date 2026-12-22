//! 统一网关的处理器（当前挂 `/health`（兼容 `/healthz`）· `/status` · `/v1/models`）。
//!
//! # 不合并 router，只合并**入口**
//!
//! 两个既有网关的 `/v1/models`、`/v1/chat/completions` **逐字相同**，axum 同路径 `merge`
//! 会**运行期 panic**。故统一网关是**第三个独立端口上的 `GatewayProduct`**，
//! 自己挂自己的路径（见 [`super::UnifiedGateway::OWNED_PATHS`]）。
//!
//! # 聚合清单：为什么先做 `/v1/models`
//!
//! 它**不需要**动两条既有中继（不需要 P3 的 `relay_*` 抽取），却能完整验证命名空间设计：
//! 四段并列、id 带前缀、**每段单独标来源与原因**。「列得出来」先成立，「调得动」随后接。
//!
//! 未挂的业务端点（`/v1/chat/completions` / `/v1/messages` / `/v1/responses` / `/biz/*path`）
//! 要等 P3 抽 `pub(crate) relay_*` —— 见 `docs/specs/UNIFIED-GATEWAY-ARCH.md` §7。

use crate::GatewayProduct;
use async_stream::stream;
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;

use buddy_switch_core::modules::catalog::CatalogSource;
use buddy_switch_core::modules::gateway_namespace::{self, NamespaceSpec, RelayTarget};
use buddy_switch_core::modules::route_decision::{MiddlewareRecord, ModelFallback};

use super::apikey::UnifiedApiKeyRecord;
use super::config::{known_ids, UnifiedGatewayConfig};
use super::state::UnifiedGatewayState;
use crate::disabled_models::is_disabled;
use crate::model_binding::model_allowed;
use crate::routes::json_response;

/// `GET /health`：存活探针，**免鉴权**（与 WB 网关同名同义；`/healthz` 是兼容别名，
/// 两个路径由 [`crate::health_routes`] 挂到**同一个**处理器上）。
pub async fn health(State(state): State<UnifiedGatewayState>) -> Response {
    let config = state.config_snapshot().await;
    let keys = state.keys.list();
    json_response(
        StatusCode::OK,
        json!({
            "status": "ok",
            "service": "unified-gateway",
            "running": true,
            "enabled": config.enabled,
            "port": config.port,
            "namespaces": config.enabled_namespaces().iter().map(|s| s.id).collect::<Vec<_>>(),
            "keys": { "total": keys.len(), "active": keys.iter().filter(|k| k.is_active()).count() },
        }),
    )
}

/// `GET /status`：需鉴权（与两条既有网关一致 —— 状态里含端口/命名空间等部署信息）。
pub async fn status(State(state): State<UnifiedGatewayState>, headers: HeaderMap) -> Response {
    let record = match authenticate(&state, &headers).await {
        Ok(record) => record,
        Err(error) => return error,
    };
    let config = state.config_snapshot().await;
    // 只列**本 Key 可用**的命名空间（未授权的对它等于不存在）
    let available: Vec<&str> = config
        .enabled_namespaces()
        .iter()
        .filter(|spec| record.authorizes(spec.id))
        .map(|spec| spec.id)
        .collect();
    json_response(
        StatusCode::OK,
        json!({
            "status": "ok",
            "running": true,
            "started_at": state.started_at,
            "port": config.port,
            "bind_addr": config.bind_addr,
            "allow_non_loopback": config.allow_non_loopback,
            "default_namespace": config.default_namespace,
            "namespaces": available,
            "key": { "name": record.name, "prefix": record.prefix, "suffix": record.suffix },
        }),
    )
}

/// `GET /v1/models`：**聚合**该 Key 已授权且已启用的命名空间下的模型清单。
///
/// - id 一律带命名空间前缀（`wb-cn/deepseek-v4.1-flash`）⇒ 客户端**自动发现即可用**，
///   且同名模型不会再互相覆盖；
/// - 顶层 `namespaces` **逐段**给出 `source` / `fetched_at` / `note` ——
///   沿用「非实时必有原因」契约，一个总徽标糊过去是不允许的。
pub async fn models(State(state): State<UnifiedGatewayState>, headers: HeaderMap) -> Response {
    let record = match authenticate(&state, &headers).await {
        Ok(record) => record,
        Err(error) => return error,
    };
    let config = state.config_snapshot().await;
    // ★ 只列**有账号**的命名空间（`usable_namespaces`）：启用一个无账号的命名空间仍会
    //   让客户端把它当成可用来源刷进清单（见 `usable_namespaces` 文档）。
    let specs: Vec<&'static NamespaceSpec> = config
        .usable_namespaces()
        .into_iter()
        .filter(|spec| record.authorizes(spec.id))
        .collect();
    // 监听端口**不触发重识别**（`refresh = false`）：它给客户端用，不该由一次拉清单
    // 触发上游探测。「重新识别」只在管理面（`models_preview(true)`）。
    let mut entries = collect_namespace_models(&specs, false).await;
    // D3：按该 Key 的 `models` 清单过滤模型（空清单 = 不限）；裸名匹配口径与请求侧一致。
    filter_entries_by_binding(&mut entries, &record.models);
    json_response(StatusCode::OK, build_models_response(&entries))
}

/// 一次可诊断的请求错误（**协议无关** —— 出站时再按端点选形状）。
struct HttpError {
    status: StatusCode,
    /// 标准错误类型（`invalid_request_error` / `permission_error` / `authentication_error`）。
    kind: &'static str,
    /// 机器可读的具体代码（如 `namespace_prefix_required`），保留下来便于用户/日志精确定位。
    /// `String`：中间件 Reject 透传的机器码也是运行期取值。
    code: String,
    message: String,
}

/// 三个 LLM 端点 —— 差异**只有一处**：错误体形状。
///
/// | 端点 | 错误体形状 | 三条产品线 |
/// |:--|:--|:--|
/// | `/v1/chat/completions` | OpenAI | WB / Trae / Qoder 均支持 |
/// | `/v1/messages` | Anthropic | 同上 |
/// | `/v1/responses` | OpenAI | 同上（Trae 于 2026-10-22 补齐） |
///
/// 其余（鉴权 / 命名空间解析 / 启用与授权 / 改写 body / 分派）**三条共用一份** ——
/// 复制三遍必然漂移，而漂移点恰恰是「哪种情况该 400、哪种该 403」这类安全相关判定。
#[derive(Clone, Copy, PartialEq, Eq)]
enum LlmEndpoint {
    Chat,
    Messages,
    Responses,
}

impl LlmEndpoint {
    /// 本入口路径（与各产品线网关的路由同名）。
    fn path(self) -> &'static str {
        match self {
            Self::Chat => "/v1/chat/completions",
            Self::Messages => "/v1/messages",
            Self::Responses => "/v1/responses",
        }
    }

    /// 协议标签（中间件上下文用：`chat` / `messages` / `responses`）。
    fn protocol_label(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Messages => "messages",
            Self::Responses => "responses",
        }
    }
}

/// `POST /v1/chat/completions`。
pub async fn chat_completions(
    State(state): State<UnifiedGatewayState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    relay_llm(state, headers, body, LlmEndpoint::Chat).await
}

/// `POST /v1/messages`（Anthropic 协议 —— 错误体也是 Anthropic 形状）。
pub async fn messages(
    State(state): State<UnifiedGatewayState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    relay_llm(state, headers, body, LlmEndpoint::Messages).await
}

/// `POST /v1/responses`（OpenAI Responses API）。三条产品线都支持：Trae 于 2026-10-22 补齐
/// （入站 Responses → chat、出站 chat SSE → Responses 事件流），Qoder 内部同样翻译成 chat。
pub async fn responses(
    State(state): State<UnifiedGatewayState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    relay_llm(state, headers, body, LlmEndpoint::Responses).await
}

/// 三个 LLM 端点的**唯一分派实现**：鉴权 → 取模型名 → 命名空间把关 → 改写 body → 交给既有中继。
///
/// ★ 这里**没有一行转发实现**：「把请求可靠地送到上游」唯一实现在 `relay`；
/// 它外面那层（改写 / 停用 / 选号换号 / 降级重试 / 流式）唯一实现在
/// `chat_for_region` · `messages_for_region` · `responses_for_region` · `chat_for_variant` ·
/// `messages_for_variant`。统一入口一行都不复制。
async fn relay_llm(
    state: UnifiedGatewayState,
    headers: HeaderMap,
    body: Bytes,
    endpoint: LlmEndpoint,
) -> Response {
    let record = match authenticate(&state, &headers).await {
        Ok(record) => record,
        Err(error) => return error,
    };
    let config = state.config_snapshot().await;

    // ① 取模型名（解析失败 / 缺字段 ⇒ 与两条既有网关同款的 400，别让它走进中继）
    let raw = String::from_utf8_lossy(&body).to_string();
    let requested = match requested_model_of(&raw) {
        Ok(model) => model,
        Err(error) => return endpoint_error(endpoint, error),
    };

    // ② 命名空间把关（**唯一实现**：解析 → 非空 → 启用 → 授权）
    let (spec, bare) = match guard_namespace(&config, &record, &requested) {
        Ok(pair) => pair,
        Err(error) => return endpoint_error(endpoint, error),
    };

    // ②' D3：模型清单把关 —— 该 Key 的 `models` 非空时，请求模型必须落在清单内。
    // 与 `disabled_models` 同档：机器可读、按裸名判定；空清单 = 不限。
    if !model_allowed(&record.models, bare) {
        return endpoint_error(
            endpoint,
            HttpError {
                status: StatusCode::FORBIDDEN,
                kind: "permission_error",
                code: "model_not_allowed".to_string(),
                message: format!(
                    "模型 `{}` 不在该 API Key 允许的清单内（允许：{}）。",
                    bare,
                    if record.models.is_empty() {
                        "（不限）".to_string()
                    } else {
                        record.models.join("、")
                    }
                ),
            },
        );
    }

    // ① WP-A 中间件挂点 ·请求进入：鉴权 / 命名空间 / 模型清单把关之后、选号分派之前。
    // 链默认空 ⇒ 0 副作用（请求字节不变）；审计只记字段路径，不记正文（见 `crate::middleware`）。
    let middleware_chain = crate::middleware::current_chain();
    let request_body: String;
    let body_touched: bool;
    let mut effective_bare = bare.to_string();
    let mut effective_spec = spec;
    let mut middleware_records: Vec<MiddlewareRecord> = Vec::new();

    if middleware_chain.is_empty() {
        // 空链：不解析、不构造上下文，请求体逐字节透传（DoD1：关闭时旧行为字节不变）。
        request_body = raw;
        body_touched = false;
    } else {
        let mut middleware_request = crate::middleware::RequestCtx {
            protocol: endpoint.protocol_label().to_string(),
            client: record.client.clone(),
            namespace: Some(spec.id.to_string()),
            model: bare.to_string(),
            body: serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null),
            trace_id: None,
            body_touched: false,
        };
        let middleware_result = middleware_chain.run_request(&mut middleware_request).await;
        // 审计落盘：invoke / timeout / crash / deny 事件进 plugin_audit.jsonl（best-effort）。
        crate::middleware::audit::persist_host_audit(&middleware_result.audit);
        middleware_records = crate::middleware::audit::records_to_core(&middleware_result.audit);

        if let crate::middleware::MiddlewareOutcome::Reject { code, message } =
            middleware_result.outcome
        {
            let (status, kind) = crate::middleware::reject_status(&code);
            return endpoint_error(endpoint, HttpError { status, kind, code, message });
        }

        // 中间件改写了 body：从改写后的 body 重新解析模型，重跑命名空间 / 授权 / 清单复核；
        // 新模型非法 / 跨命名空间必须拒绝，不能沿用改写前的把关结果。
        if middleware_request.body_touched {
            let rewritten_model = middleware_request
                .body
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if !rewritten_model.is_empty() {
                match guard_namespace(&config, &record, &rewritten_model) {
                    Ok(rewritten) => {
                        if !model_allowed(&record.models, rewritten.1) {
                            return endpoint_error(
                                endpoint,
                                HttpError {
                                    status: StatusCode::FORBIDDEN,
                                    kind: "permission_error",
                                    code: "model_not_allowed".to_string(),
                                    message: format!(
                                        "模型 `{}` 不在该 API Key 允许的清单内。",
                                        rewritten.1
                                    ),
                                },
                            );
                        }
                        effective_spec = rewritten.0;
                        effective_bare = rewritten.1.to_string();
                    }
                    Err(error) => return endpoint_error(endpoint, error),
                }
            }
        }

        // 未触达 body ⇒ 原样透传 raw；确实改写后才序列化。
        body_touched = middleware_request.body_touched;
        request_body = middleware_request.resolve_body(&raw);
    }

    /* ③' ★ issue #76：把本网关的 Key 收敛成 `KeyActor`，**带进目标产品线的中继**。

    这一步是「统一网关双口径」的关键：中继层（`chat_for_region` / `chat_for_variant`）
    只认 `KeyActor`（id + 策略 + 账本），不认具体 Key 类型 ⇒ 第四套台账的 Key
    也能享受与三条产品线**完全相同**的配额判定、账号白名单与 token 记账。

    - 配额：`actor.policy` 是统一网关的 Key 的策略；`actor.usage` 是**统一网关的账本**
      （`gateway_unified_key_usage.json`）⇒ 用量记在这里，不会被算到产品线的 Key 上。
    - 白名单：`actor.policy.scope_accounts` 的 uid 按**目标产品线**的账号库展开 ——
      中继层展开时读的就是它要转发到的那条产品线的账号库，uid 空间自然对齐。
    - token：中继层的流式 / 非流式记账都会调 `actor.record_tokens` ⇒ **token 口径真生效**。 */
    let actor = std::sync::Arc::new(
        crate::apikey::KeyActor::new(
            record.id.clone(),
            record.policy(),
            state.key_usage.clone(),
            "unified",
        )
        .with_client(record.client.clone()),
    );

    // ④ D3：按绑定清单解析主备模型并执行「主模型先试一次 → 可重试失败仅回落一次」。
    //    `models[0]`=主、`models[1]`=备；`model_plan=="backup"` 首选 `models[1]` 且不再二次回落；
    //    空清单 / null / default 保持现状。出站接缝见 [`dispatch_with_fallback`]。
    // 决策台账：把本次请求的中间件审计写进统一作用域 `route_decisions.jsonl`（best-effort）。
    record_unified_selection(&record, &effective_bare, &middleware_records);

    let plan = plan_models(&record.models, &record.model_plan);
    dispatch_with_fallback(
        &plan,
        &config,
        &record,
        effective_spec,
        &effective_bare,
        &headers,
        endpoint,
        &request_body,
        body_touched,
        &actor,
        &RealUpstream,
    )
    .await
}

/// 写一条统一作用域决策台账（带中间件审计）；失败只记 warn，不击穿请求。
fn record_unified_selection(
    record: &UnifiedApiKeyRecord,
    model: &str,
    middleware: &[MiddlewareRecord],
) {
    let home = buddy_switch_core::modules::config::home_dir();
    let keep = buddy_switch_core::modules::route_decision::DEFAULT_ROUTE_LOG_KEEP;
    let log = crate::route_recording::open_log(&home, "unified", keep);
    let meta = crate::route_recording::SelectionRecord {
        trace_id: String::new(),
        ts: buddy_switch_core::modules::config::now_ms(),
        model: model.to_string(),
        policy: "unified".to_string(),
        sticky: false,
        chosen: None,
        failover: false,
        client: record.client.clone(),
        model_fallback: None,
        middleware: middleware.to_vec(),
    };
    if let Err(err) = crate::route_recording::record_selection(&log, meta, Vec::new()) {
        buddy_switch_core::modules::runtime_log::log(
            buddy_switch_core::modules::runtime_log::Level::Warn,
            "route-recording",
            &format!("写入统一网关决策台账失败：{err}"),
        );
    }
}

/// D3：绑定清单的主备模型角色映射。
struct PlanModels {
    /// 首选发送的模型（清单条目原样；空 = 跟随请求模型）。
    primary: Option<String>,
    /// 可回落的备用模型；`None` = 不回落。
    backup: Option<String>,
}

/// 按 `models` 有序白名单 + `model_plan` 解析主备角色。
///
/// - `model_plan == "backup"`：首选 `models[1]`，该失败不再二次回落；
/// - 其余（`primary` / `default` / `null` / 空清单）：`models[0]` 为主、`models[1]` 为备，
///   主备同名时不产生备用。
fn plan_models(models: &[String], plan: &Option<String>) -> PlanModels {
    if plan.as_deref() == Some("backup") {
        let primary = models.get(1).cloned();
        return PlanModels {
            primary,
            backup: None,
        };
    }
    let primary = models.first().cloned();
    let backup = models
        .get(1)
        .cloned()
        .filter(|backup| primary.as_deref() != Some(backup.as_str()));
    PlanModels { primary, backup }
}

/// 可重试的上游失败状态：429 / 500 / 502 / 503 / 504；不含 400/401/403/404 等请求 / 鉴权错误。
fn retryable_status(status: StatusCode) -> bool {
    matches!(status.as_u16(), 429 | 500 | 502 | 503 | 504)
}

/// 回落原因标签：HTTP 状态 ⇒ `status_<code>`。
fn fallback_reason(status: StatusCode) -> String {
    format!("status_{}", status.as_u16())
}

/// D3：判定首次响应是否触发一次回落 —— 有备用模型且状态可重试。
/// 回落只发生一次（外层无循环），故总尝试 ≤ 2。
fn should_fallback(plan: &PlanModels, first_status: StatusCode) -> bool {
    plan.backup.is_some() && retryable_status(first_status)
}

/// D3：单次上游出站的可注入缝。
///
/// 生产实现 [`RealUpstream`] 走 [`dispatch_one`]；测试注入计数器 mock，用来证明
/// 「主模型先试一次、可重试失败仅回落一次、总出站 ≤ 2、不第三跳」。
trait UpstreamSender: Send + Sync {
    /// 把一次（已改写模型的）请求发到目标中继，返回上游响应。
    fn send<'a>(
        &'a self,
        spec: &'static NamespaceSpec,
        body: Bytes,
        headers: &'a HeaderMap,
        endpoint: LlmEndpoint,
        actor: &'a std::sync::Arc<crate::apikey::KeyActor>,
    ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>>;
}

/// 生产出站：复用既有单次请求路径（不叠账号轮换循环）。
struct RealUpstream;

impl UpstreamSender for RealUpstream {
    fn send<'a>(
        &'a self,
        spec: &'static NamespaceSpec,
        body: Bytes,
        headers: &'a HeaderMap,
        endpoint: LlmEndpoint,
        actor: &'a std::sync::Arc<crate::apikey::KeyActor>,
    ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>> {
        Box::pin(dispatch_one(headers, endpoint, spec, body, actor))
    }
}

/// D3：主模型先试一次；可重试失败且有备用模型时，**仅回落一次**到备用模型（总尝试 ≤ 2）。
///
/// - 回落只走这一条分支，外层无循环 ⇒ 不会无限重试，也不与账号轮换叠加；
/// - `model_plan == "backup"` 由 [`plan_models`] 把 `backup` 置 `None`，故不再二次回落；
/// - 回落事件经 [`record_model_fallback`] best-effort 写进 unified 作用域决策台账。
async fn dispatch_with_fallback<S: UpstreamSender>(
    plan: &PlanModels,
    config: &UnifiedGatewayConfig,
    record: &UnifiedApiKeyRecord,
    primary_spec: &'static NamespaceSpec,
    primary_bare: &str,
    headers: &HeaderMap,
    endpoint: LlmEndpoint,
    raw: &str,
    body_touched: bool,
    actor: &std::sync::Arc<crate::apikey::KeyActor>,
    send: &S,
) -> Response {
    let first_bare = plan.primary.as_deref().unwrap_or(primary_bare);
    // 中间件改写过 body：保留改写后的模型 / 字段，不再强制回写到 plan 主模型；
    // 未触达（含空链）维持旧行为：按 plan 主模型规范 body。
    let first_body = if body_touched {
        Bytes::from(raw.to_string())
    } else {
        Bytes::from(crate::model_route::rewrite_body_model(raw, first_bare))
    };
    let mut response = send
        .send(primary_spec, first_body, headers, endpoint, actor)
        .await;
    let mut fallback: Option<ModelFallback> = None;

    if let Some(backup_model) = plan.backup.as_ref() {
        if should_fallback(plan, response.status()) {
            if let Ok((backup_spec, backup_bare)) =
                guard_namespace(config, record, backup_model.as_str())
            {
                let backup_body =
                    Bytes::from(crate::model_route::rewrite_body_model(raw, backup_bare));
                let backup_response = send
                    .send(backup_spec, backup_body, headers, endpoint, actor)
                    .await;
                fallback = Some(ModelFallback {
                    from: Some(first_bare.to_string()),
                    to: backup_bare.to_string(),
                    reason: fallback_reason(response.status()),
                });
                response = backup_response;
            }
        }
    }

    if let Some(fb) = fallback {
        record_model_fallback(record, fb);
    }

    // ③ WP-A 中间件挂点 ·响应收尾：主备回落记账之后、响应回包之前。
    // 空链 / 未声明 on_response ⇒ 不解析、字节 0 变化；SSE 流走 on_event 挂点，不在此解析。
    apply_response_middleware(response, endpoint).await
}

/// 响应 `on_response` 挂点：读取响应体 → 执行钩子 → 回写 / fail-closed 拒绝。
///
/// - 空链或未声明钩子：原样返回，零额外解析；
/// - SSE（`text/event-stream`）不解析，事件级改写走 `on_event` 流包装；
/// - 非 JSON / 二进制：原样透传，不破坏原文；
/// - `Reject` fail-closed：不把原响应发给客户端，返回映射后的错误信封。
async fn apply_response_middleware(response: Response, endpoint: LlmEndpoint) -> Response {
    let chain = crate::middleware::current_chain();
    if !chain.declares(crate::middleware::Hook::OnResponse) {
        return response;
    }

    let (mut parts, body) = response.into_parts();
    let bytes = match axum::body::to_bytes(body, usize::MAX).await {
        Ok(bytes) => bytes,
        // 读不出响应体：回退空体，不阻断请求。
        Err(_) => return Response::from_parts(parts, Body::from(Vec::new())),
    };

    let content_type = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if content_type.contains("text/event-stream") {
        return Response::from_parts(parts, Body::from(bytes));
    }

    // 仅对 JSON 响应体参与钩子；非 JSON 安全透传。
    let parsed: Option<Value> = serde_json::from_slice(&bytes).ok();
    let mut ctx = crate::middleware::ResponseCtx {
        protocol: endpoint.protocol_label().to_string(),
        status: parts.status.as_u16(),
        body: parsed.clone().unwrap_or(Value::Null),
    };
    let result = chain.run_response(&mut ctx).await;
    crate::middleware::audit::persist_host_audit(&result.audit);

    match result.outcome {
        crate::middleware::MiddlewareOutcome::Reject { code, message } => {
            // fail-closed：原响应不回发，按机器码映射状态码 / 信封类型。
            let (status, kind) = crate::middleware::reject_status(&code);
            endpoint_error(
                endpoint,
                HttpError { status, kind, code, message },
            )
        }
        crate::middleware::MiddlewareOutcome::Continue => {
            let changed = parsed.as_ref().map(|p| &ctx.body != p).unwrap_or(false);
            if changed {
                let rewritten = ctx.body.to_string();
                parts.headers.insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json"),
                );
                // 响应体长度已变：移除旧 Content-Length，交由框架按新体计算。
                parts.headers.remove(header::CONTENT_LENGTH);
                Response::from_parts(parts, Body::from(rewritten))
            } else {
                Response::from_parts(parts, Body::from(bytes))
            }
        }
    }
}

/// 分派一次请求到目标产品线中继（统一入口不复制选号 / 换号 / 流式实现）。
async fn dispatch_one(
    headers: &HeaderMap,
    endpoint: LlmEndpoint,
    spec: &'static NamespaceSpec,
    rewritten: Bytes,
    actor: &std::sync::Arc<crate::apikey::KeyActor>,
) -> Response {
    match gateway_namespace::relay_target_of(spec) {
        RelayTarget::Wb(region) => {
            use crate::routes::chat::PrefixPolicy::AlreadyResolved;
            let wb = <crate::WbGateway as crate::GatewayProduct>::shared_state();
            match endpoint {
                LlmEndpoint::Chat => {
                    crate::routes::chat::chat_for_region(
                        wb,
                        region,
                        headers.clone(),
                        rewritten,
                        AlreadyResolved,
                        // ★ 统一网关的 Key 带进去：配额 / 白名单 / 记账全生效。
                        Some(actor.clone()),
                    )
                    .await
                }
                LlmEndpoint::Messages => {
                    crate::routes::messages::messages_for_region(
                        wb,
                        region,
                        headers.clone(),
                        rewritten,
                        AlreadyResolved,
                        Some(actor.clone()),
                    )
                    .await
                }
                LlmEndpoint::Responses => {
                    crate::routes::responses::responses_for_region(
                        wb,
                        region,
                        headers.clone(),
                        rewritten,
                        AlreadyResolved,
                        Some(actor.clone()),
                    )
                    .await
                }
            }
        }
        RelayTarget::Trae(variant) => {
            let trae = <crate::trae::TraeGateway as crate::GatewayProduct>::shared_state();
            match endpoint {
                LlmEndpoint::Chat => {
                    crate::trae::routes::chat_for_variant(
                        trae,
                        variant,
                        rewritten,
                        Some(actor.clone()),
                        headers.clone(),
                    )
                    .await
                }
                LlmEndpoint::Messages => {
                    crate::trae::routes::messages_for_variant(
                        trae,
                        variant,
                        rewritten,
                        Some(actor.clone()),
                        headers.clone(),
                    )
                    .await
                }
                // Responses 入口：Trae 侧 2026-10-22 补齐（入站 Responses → chat、
                // 出站 chat SSE → Responses 事件流，中继与上面两条同一份）。
                LlmEndpoint::Responses => {
                    crate::trae::routes::responses_for_variant(
                        trae,
                        variant,
                        rewritten,
                        Some(actor.clone()),
                        headers.clone(),
                    )
                    .await
                }
            }
        }
        /* ★ Qoder 产品线（2026-10-15 接入）：与 WB / Trae 同一条中继纪律 ——
        复用 `qoder::routes::chat_for_region`（**认证之后的逻辑只有一份**），
        绝不在这里另写一套选号 / 换号 / 流式转发。 */
        RelayTarget::Qoder(region) => {
            let qoder = <crate::qoder::QoderGateway as crate::GatewayProduct>::shared_state();
            match endpoint {
                LlmEndpoint::Chat => {
                    crate::qoder::routes::chat_for_region(
                        qoder,
                        region,
                        rewritten,
                        crate::qoder::routes::Protocol::OpenAi,
                        Some(actor.clone()),
                        headers.clone(),
                    )
                    .await
                }
                LlmEndpoint::Messages => {
                    crate::qoder::routes::chat_for_region(
                        qoder,
                        region,
                        rewritten,
                        crate::qoder::routes::Protocol::Anthropic,
                        Some(actor.clone()),
                        headers.clone(),
                    )
                    .await
                }
                // `/v1/responses` 对 Qoder 分区同样成立（入站翻译成 chat、出站转 Responses
                // 事件流/对象，见 `qoder::routes::Protocol::Responses`）。
                LlmEndpoint::Responses => {
                    crate::qoder::routes::chat_for_region(
                        qoder,
                        region,
                        rewritten,
                        crate::qoder::routes::Protocol::Responses,
                        Some(actor.clone()),
                        headers.clone(),
                    )
                    .await
                }
            }
        }
        /* ★ 外部平台（豆包）：转发到它自己的本地网关。
        统一入口不重复实现豆包的选号 / 签名 / SSE 解析 —— 那些只在
        `external.rs` 里有一份；这里只做「认证 + 命名空间 + 配额」后转发。 */
        RelayTarget::External(provider) => {
            // 外部中继没有 `KeyActor` 记账钩子，请求数配额在这里判；
            // token 配额仍由外部网关自己的请求日志统计（见 EXTERNAL-CREDITS）。
            if let Some(message) =
                actor.check_quota_and_count(buddy_switch_core::modules::config::now_ms())
            {
                return endpoint_error(
                    endpoint,
                    HttpError {
                        status: StatusCode::TOO_MANY_REQUESTS,
                        kind: "rate_limit_error",
                        code: "key_quota_exceeded".to_string(),
                        message,
                    },
                );
            }
            let allowed = if matches!(actor.policy.scope_mode, crate::apikey::ScopeMode::Selected) {
                if !actor.policy.scope_accounts.is_empty() {
                    Some(actor.policy.scope_accounts.join(","))
                } else if !actor.policy.scope_groups.is_empty() {
                    // 外部平台账号没有 WorkBuddy 那种分组字段：白名单里只剩分组时
                    // **不能**退化成「全池可用」。传空名单让外部网关按
                    // `account_forbidden` fail-closed，与 Key 的「指定范围」语义一致。
                    Some(String::new())
                } else {
                    None
                }
            } else {
                None
            };
            forward_external(
                provider,
                endpoint,
                &headers,
                rewritten,
                allowed,
                Some(actor.clone()),
            )
            .await
        }
    }
}

/// D3：把一次模型回落写进 unified 作用域决策台账（best-effort，失败只记日志）。
fn record_model_fallback(record: &UnifiedApiKeyRecord, fb: ModelFallback) {
    let home = buddy_switch_core::modules::config::home_dir();
    let keep = buddy_switch_core::modules::route_decision::DEFAULT_ROUTE_LOG_KEEP;
    let log = crate::route_recording::open_log(&home, "unified", keep);
    let meta = crate::route_recording::SelectionRecord {
        trace_id: String::new(),
        ts: buddy_switch_core::modules::config::now_ms(),
        model: fb.to.clone(),
        policy: "model_fallback".to_string(),
        sticky: false,
        chosen: None,
        failover: true,
        client: record.client.clone(),
        model_fallback: Some(fb),
        middleware: Vec::new(),
    };
    if let Err(err) = crate::route_recording::record_selection(&log, meta, Vec::new()) {
        buddy_switch_core::modules::runtime_log::log(
            buddy_switch_core::modules::runtime_log::Level::Warn,
            "route-recording",
            &format!("写入统一网关回落台账失败：{err}"),
        );
    }
}

/// 把统一入口的请求转发给外部平台自己的本地网关。
///
/// - **不复制** Chat 协议：外部网关已经处理 OpenAI / Anthropic / Responses 三种入站；
/// - 自动拉起：外部网关没启动时先 `runtime().start()`，失败给出可操作提示；
/// - 流式：原样把上游 body 以 stream 返回，不做缓冲。
async fn forward_external(
    provider_id: &str,
    endpoint: LlmEndpoint,
    headers: &HeaderMap,
    body: Bytes,
    allowed_accounts: Option<String>,
    actor: Option<std::sync::Arc<crate::apikey::KeyActor>>,
) -> Response {
    let provider = match crate::external::Provider::parse(provider_id) {
        Ok(provider) => provider,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":{"message":format!("未知的外部平台：{provider_id}"),"type":"invalid_request_error"}})),
            )
                .into_response()
        }
    };
    if let Err(error) = crate::external::runtime().start(provider).await {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": {
                    "message": format!("豆包网关未就绪：{error}。请先在豆包「账号」里添加账号，或到「网关」页手动启动。"),
                    "type": "account_unavailable",
                }
            })),
        )
            .into_response();
    }
    let key = match crate::external::api_key(provider) {
        Ok(key) => key,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":{"message":error,"type":"server_error"}})),
            )
                .into_response()
        }
    };
    let client = match reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(std::time::Duration::from_secs(5))
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":{"message":format!("创建转发客户端失败：{error}"),"type":"server_error"}})),
            )
                .into_response()
        }
    };
    let url = format!("http://127.0.0.1:{}{}", provider.port(), endpoint.path());
    let mut request = client.post(url).bearer_auth(key).body(body);
    if let Some(allowed) = allowed_accounts {
        request = request.header("x-buddy-account-allow", allowed);
    }
    for name in [
        header::CONTENT_TYPE,
        header::ACCEPT,
        header::USER_AGENT,
        HeaderName::from_static("anthropic-version"),
        HeaderName::from_static("anthropic-beta"),
        HeaderName::from_static("x-stainless-lang"),
    ] {
        if let Some(value) = headers.get(&name) {
            request = request.header(name, value);
        }
    }
    let upstream = match request.send().await {
        Ok(response) => response,
        Err(error) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({"error":{"message":format!("转发到豆包网关失败：{error}"),"type":"upstream_error"}})),
            )
                .into_response()
        }
    };
    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let content_type = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .cloned()
        .unwrap_or(HeaderValue::from_static("application/json"));
    let is_sse = content_type
        .to_str()
        .map(|value| value.contains("text/event-stream"))
        .unwrap_or(false);

    /* 统一 Key 的 token 配额要和 WB / Trae / Qoder 同口径：
    非流式先取完 body 再回包（响应是 JSON；媒体生成不计 token，解析不到就不记）；
    流式边转发边扫描 `usage`，**不缓冲整条 SSE**，客户端看到的字节不变。 */
    let mut response = if is_sse {
        let usage_actor = actor.clone();
        let now = buddy_switch_core::modules::config::now_ms();
        let protocol = endpoint.protocol_label().to_string();
        let middleware_chain = crate::middleware::current_chain();
        // 空链 / 无 on_event 声明时，包装器恒等透传（不逐 chunk JSON 解析）；
        // 有钩子时按真实 SSE 帧解析、改写 / fail-closed 拒绝。
        let wrapped = crate::middleware::sse::wrap_event_stream(
            middleware_chain,
            &protocol,
            upstream.bytes_stream(),
        );
        let mut wrapped = wrapped;
        let stream = stream! {
            let mut tail = String::new();
            while let Some(item) = wrapped.next().await {
                match item {
                    Ok(chunk) => {
                        if usage_actor.is_some() {
                            tail.push_str(&String::from_utf8_lossy(&chunk));
                            if tail.len() > 128 * 1024 {
                                let keep_from = tail.len() - 64 * 1024;
                                tail.drain(..keep_from);
                            }
                        }
                        yield Ok::<Bytes, std::io::Error>(chunk);
                    }
                    Err(error) => {
                        yield Err(std::io::Error::other(error));
                        break;
                    }
                }
            }
            /* 流结束才记账：Anthropic 的 `message_start` 只有 input_tokens、
               `message_delta` 只有 output_tokens，中途记会把一段当成总量。 */
            if let Some(key) = usage_actor.as_ref() {
                if let Some(total) = usage_total_from_sse_tail(&tail) {
                    key.record_tokens(total, now);
                }
            }
        };
        Response::new(Body::from_stream(stream))
    } else {
        match upstream.bytes().await {
            Ok(bytes) => {
                if let Some(key) = actor.as_ref() {
                    if let Some(total) = usage_total_from_json(&bytes) {
                        key.record_tokens(
                            total,
                            buddy_switch_core::modules::config::now_ms(),
                        );
                    }
                }
                Response::new(Body::from(bytes))
            }
            Err(error) => {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({"error":{"message":format!("读取豆包网关响应失败：{error}"),"type":"upstream_error"}})),
                )
                    .into_response()
            }
        }
    };
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, content_type);
    response
}

/// 从 OpenAI / Anthropic / Responses 三种响应里取 `usage.total_tokens`。
fn usage_total_from_json(bytes: &[u8]) -> Option<u64> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    usage_total_of(&value)
}

fn usage_total_of(value: &Value) -> Option<u64> {
    let usage = value.get("usage")?;
    if let Some(total) = usage.get("total_tokens").and_then(Value::as_u64) {
        return Some(total);
    }
    let input = usage
        .get("input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output = usage
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    (input + output > 0).then_some(input + output)
}

/// SSE 流尾部的 token 用量明细（OpenAI chat / Responses / Anthropic 三形状归一）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SseUsageBreakdown {
    /// 输入 token：OpenAI `prompt_tokens` 或 Responses/Anthropic `input_tokens`。
    pub prompt: u64,
    /// 输出 token：OpenAI `completion_tokens` 或 Responses/Anthropic `output_tokens`。
    pub completion: u64,
    /// 缓存命中 token：`prompt_tokens_details.cached_tokens` /
    /// `input_tokens_details.cached_tokens`（兼容顶层 `cached_tokens`、Anthropic
    /// `cache_read_input_tokens`）；拿不到为 0。
    pub cached: u64,
    /// 总 token：显式 `total_tokens`，缺省用 `prompt + completion`。
    pub total: u64,
}

/// 从 SSE 尾部文本解析用量明细；整段没有任何 usage 事件时返回 `None`（不记 0）。
///
/// 外层 `tail` 会跨 chunk 累积，因此一行被 TCP 拆开也能在下一块拼回来。
/// **同一份 tail 里可能出现多段 usage**：OpenAI 在末帧给 `total_tokens`；
/// Anthropic 在 `message_start` 给 `input_tokens`、在 `message_delta` 给
/// `output_tokens`。这里分别取各字段的最大值，最后用「显式 total」或
/// 「prompt + completion」中的较大者作为 `total` —— 中途记会把一段当成总量。
pub fn usage_breakdown_from_sse_tail(tail: &str) -> Option<SseUsageBreakdown> {
    let mut prompt = 0u64;
    let mut completion = 0u64;
    let mut cached = 0u64;
    let mut explicit_total = 0u64;
    let mut saw_usage = false;

    for line in tail.lines() {
        let Some(data) = line.trim_start().strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        let Some(usage) = value.get("usage").or_else(|| {
            value
                .get("message")
                .and_then(|message| message.get("usage"))
                .or_else(|| {
                    value
                        .get("response")
                        .and_then(|response| response.get("usage"))
                })
        }) else {
            continue;
        };
        saw_usage = true;

        let prompt_tokens = usage
            .get("prompt_tokens")
            .and_then(Value::as_u64)
            .or_else(|| usage.get("input_tokens").and_then(Value::as_u64))
            .unwrap_or(0);
        prompt = prompt.max(prompt_tokens);

        let completion_tokens = usage
            .get("completion_tokens")
            .and_then(Value::as_u64)
            .or_else(|| usage.get("output_tokens").and_then(Value::as_u64))
            .unwrap_or(0);
        completion = completion.max(completion_tokens);

        let cached_tokens = usage
            .get("prompt_tokens_details")
            .and_then(|details| details.get("cached_tokens"))
            .and_then(Value::as_u64)
            .or_else(|| {
                usage
                    .get("input_tokens_details")
                    .and_then(|details| details.get("cached_tokens"))
                    .and_then(Value::as_u64)
            })
            .or_else(|| usage.get("cached_tokens").and_then(Value::as_u64))
            .or_else(|| usage.get("cache_read_input_tokens").and_then(Value::as_u64))
            .unwrap_or(0);
        cached = cached.max(cached_tokens);

        explicit_total = explicit_total.max(
            usage
                .get("total_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        );
    }

    if !saw_usage {
        return None;
    }
    let total = explicit_total.max(prompt.saturating_add(completion));
    if total == 0 && prompt == 0 && completion == 0 {
        return None;
    }
    Some(SseUsageBreakdown {
        prompt,
        completion,
        cached,
        total,
    })
}

/// 从 SSE 尾部取 `usage.total_tokens`（两宿主 dedicated_port 流末入账用）。
///
/// 等价于 [`usage_breakdown_from_sse_tail`] 取 `.total`；无 usage 返回 `None`。
pub fn usage_total_from_sse_tail(tail: &str) -> Option<u64> {
    usage_breakdown_from_sse_tail(tail).map(|breakdown| breakdown.total)
}

/// 从请求体取 `model`（解析失败 ⇒ 400 的**唯一实现**）。
///
/// 返回的可能为空串（如 `{"model":""}`）—— 那由 [`guard_namespace`] 报
/// `namespace_prefix_required`，**不在这里**判，避免两处各判一套。
fn requested_model_of(raw: &str) -> Result<String, HttpError> {
    let parsed: Value = serde_json::from_str(raw).map_err(|_| HttpError {
        status: StatusCode::BAD_REQUEST,
        kind: "invalid_request_error",
        code: "invalid_json".to_string(),
        message: "请求体不是合法 JSON。".to_string(),
    })?;
    Ok(parsed
        .get("model")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .trim()
        .to_string())
}

/// 命名空间把关 —— **鉴权之后、分派之前的唯一实现**。
///
/// 四道，顺序**不能换**：
/// 1. **必须在册**（整段精确匹配，禁前缀推断）⇒ 否则 400 并列出可用前缀；
/// 2. 前缀后不得为空（`wb-cn/` 与旧格式 `wb-cn:` 都是无效请求）；
/// 3. **本入口启用**（400）—— 与 Key 无关，换一把 Key 也没用，故**先于**授权判定；
/// 4. **该 Key 已授权**（403）。
///
/// 返回 `(spec, 裸模型名)`。
fn guard_namespace<'a>(
    config: &UnifiedGatewayConfig,
    record: &UnifiedApiKeyRecord,
    requested: &'a str,
) -> Result<(&'static NamespaceSpec, &'a str), HttpError> {
    let split = gateway_namespace::split(requested);
    // ★★ 安全审计 P2-9：`default_namespace` 此前是**死开关** —— 持久化、`validate()`
    // 校验、`/unified/config` 回显都做了，**唯独请求路径从不读它** ⇒ 设成 `"wb-cn"`
    // 之后发裸模型名仍然是 400 `namespace_prefix_required`。
    //
    // 现在：配置了默认命名空间（且在册）⇒ 裸模型名落到它；没配置 ⇒ 维持原来的
    // 明确拒绝（`None` = 不猜，这是模块头写死的安全默认）。
    let (spec, bare) = match split.spec {
        Some(spec) => (spec, split.bare),
        None => {
            let default_id = config
                .default_namespace
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty());
            match default_id.and_then(gateway_namespace::parse) {
                Some(spec) => (spec, split.bare),
                None => {
                    return Err(HttpError {
                        status: StatusCode::BAD_REQUEST,
                        kind: "invalid_request_error",
                        code: "namespace_prefix_required".to_string(),
                        message: format!(
                            "统一网关要求模型名带命名空间前缀。本入口启用的命名空间：{}。\
                             你填的是 `{requested}`，请改成 `{}/…` 这类形式（旧配置里的冒号格式仍兼容；用不了的命名空间会被明确拒绝，不会静默改路由）。\
                             若希望裸模型名可用，请在统一网关设置里指定「默认命名空间」。",
                            enabled_prefixes(config),
                            config
                                .enabled_namespaces()
                                .first()
                                .map(|spec| spec.id)
                                .unwrap_or("wb-cn")
                        ),
                    });
                }
            }
        }
    };
    if bare.trim().is_empty() {
        return Err(HttpError {
            status: StatusCode::BAD_REQUEST,
            kind: "invalid_request_error",
            code: "empty_model_name".to_string(),
            message: format!(
                "命名空间 `{}/` 或旧格式 `{}:` 后面缺少模型名。",
                spec.id, spec.id
            ),
        });
    }
    if !config.is_enabled(spec.id) {
        return Err(HttpError {
            status: StatusCode::BAD_REQUEST,
            kind: "invalid_request_error",
            code: "namespace_not_enabled".to_string(),
            message: format!(
                "命名空间 `{}` 未在本入口启用（统一网关设置里的「启用的命名空间」不含它）。",
                spec.id
            ),
        });
    }
    if !record.authorizes(spec.id) {
        return Err(HttpError {
            status: StatusCode::FORBIDDEN,
            kind: "permission_error",
            code: "namespace_forbidden".to_string(),
            message: format!(
                "该 API Key 未被授权使用命名空间 `{}`（它只授权了 {}）。",
                spec.id,
                if record.namespaces.is_empty() {
                    "（无）".to_string()
                } else {
                    record.namespaces.join("、")
                }
            ),
        });
    }
    Ok((spec, bare))
}

/// `POST /biz/*path`：**业务转发**（客户端把 base URL 指向本机时，本该发给上游的业务请求）。
///
/// # 命名空间从哪来（与三个 LLM 端点**不同**）
///
/// 业务请求**没有模型名** ⇒ 命名空间只能来自**统一 Key 的 `biz_namespace`**。理由：
/// - 不采用请求头：真实调用方是**客户端自身**，它加不了自定义头；
/// - 不隐式取「第一个 wb-*」：那与「裸模型名一律拒绝」的哲学相反（**不猜**）。
///
/// 白名单校验 / fail-closed 404 由 [`crate::routes::biz::biz_for_region`] 负责（既有唯一实现）。
pub async fn biz(
    State(state): State<UnifiedGatewayState>,
    Path(path): Path<String>,
    method: axum::http::Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let record = match authenticate(&state, &headers).await {
        Ok(record) => record,
        Err(error) => return error,
    };
    // ★ issue #76：收敛成 `KeyActor`（业务转发同样要判请求数配额）。
    let actor = std::sync::Arc::new(crate::apikey::KeyActor::new(
        record.id.clone(),
        record.policy(),
        state.key_usage.clone(),
        "unified",
    ));

    // ① 该 Key 必须显式指定业务转发命名空间
    let Some(namespace) = record.biz_namespace.clone() else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "biz_namespace_missing",
            format!(
                "该 API Key（「{}」）未指定业务转发命名空间，因此不能用 `/biz/*`。\
                 请到「统一入口 → 密钥」为它选择（业务转发只有 WorkBuddy 命名空间合法）。",
                record.name
            ),
        );
    };

    // ② 三道：在册 → 启用 → 授权。
    //    ⚠️ 「在册」虽然写 Key 时已校验过，但**手改台账能绕过** ⇒ 读取侧必须再查一遍
    //    （校验只在写入路径，不能当成读取路径的前提）。
    let Some(spec) = gateway_namespace::parse(&namespace) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "biz_namespace_unknown",
            format!(
                "该 API Key 指定的业务转发命名空间 `{namespace}` 不在册（改过台账？）。当前在册：{}",
                known_ids().join(" / ")
            ),
        );
    };
    let config = state.config_snapshot().await;
    if !config.is_enabled(spec.id) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "namespace_not_enabled",
            format!(
                "该 Key 的业务转发命名空间 `{}` 未在本入口启用（统一网关设置里的「启用的命名空间」不含它）。",
                spec.id
            ),
        );
    }
    if !record.authorizes(spec.id) {
        return error_response(
            StatusCode::FORBIDDEN,
            "permission_error",
            "namespace_forbidden",
            format!(
                "该 API Key 未被授权使用命名空间 `{}`（它只授权了 {}）。",
                spec.id,
                if record.namespaces.is_empty() {
                    "（无）".to_string()
                } else {
                    record.namespaces.join("、")
                }
            ),
        );
    }

    // ③ 业务转发**只有 WorkBuddy 有这条通道**（Trae 业务域不可配）
    let Some(region) = gateway_namespace::wb_region_of(spec) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "biz_namespace_not_workbuddy",
            format!(
                "业务转发只有 WorkBuddy 命名空间可用，而该 Key 指定的是 `{}`。请改选 wb-cn / wb-global。",
                spec.id
            ),
        );
    };

    // ④ 出站方法：**透传客户端的原方法**（白名单里 GET-only 与 POST-only 混在一起，
    //    一律 POST 出去会让 GET-only 的路径被上游回 `404 page not found`）。
    let Some(biz_method) = crate::routes::biz::biz_method_of(&method) else {
        return error_response(
            StatusCode::METHOD_NOT_ALLOWED,
            "invalid_request_error",
            "biz_method_not_allowed",
            format!("业务转发只接受 GET / POST，收到 {}。", method.as_str()),
        );
    };

    // ⑤ 分派（复用既有的白名单 + `relay` 治理层，**不另写轮换逻辑**）
    let wb = <crate::WbGateway as crate::GatewayProduct>::shared_state();
    // ★ 业务转发同样带 Key（**否则它是配额的绕过口**）。
    crate::routes::biz::biz_for_region(wb, region, path, body, biz_method, Some(actor)).await
}

/// 按端点选**错误体形状**：`/v1/messages` 用 Anthropic 形状，其余用 OpenAI 形状。
///
/// Anthropic 形状里保留一个非标准的 `code` 字段：Anthropic 客户端会忽略未知字段，
/// 而用户/日志能拿到精确代码 —— 只给一个笼统的 `invalid_request_error` 回答不了「怎么办」。
fn endpoint_error(endpoint: LlmEndpoint, error: HttpError) -> Response {
    if endpoint == LlmEndpoint::Messages {
        return (
            error.status,
            axum::Json(json!({
                "type": "error",
                "error": {
                    "type": error.kind,
                    "code": error.code,
                    "message": error.message,
                }
            })),
        )
            .into_response();
    }
    error_response(error.status, error.kind, error.code.as_str(), error.message)
}

/// 本入口已启用的命名空间前缀列表（错误文案用，避免用户对着空白猜）。
fn enabled_prefixes(config: &UnifiedGatewayConfig) -> String {
    config
        .enabled_namespaces()
        .iter()
        .map(|spec| format!("{}/", spec.id))
        .collect::<Vec<_>>()
        .join(" / ")
}

/// **管理面专用**：把「本入口已启用的命名空间 → 该段清单」聚合成 `/v1/models` 的形状。
///
/// ## ⚠️ 与 `/v1/models` 的差别，以及为什么它**不能挂在监听端口上**
///
/// 监听端口上的 `/v1/models` 会做 **Key 授权过滤**（只列这把 Key 能用的段）；
/// 本函数**不做** —— 管理面要看的是「本入口启用了哪些、每段现在什么状态」，
/// 与「某一把握钥的权限」无关。
/// ⇒ **它绕过鉴权**（不需要 Key），因此**只允许两处宿主的管理面调用**，
/// **绝不注册进 [`super::router`]**（那条由 e2e 用例逐条钉住实际挂载集合来守）。
///
/// ## `refresh = true`（管理面「重新识别全部」）
///
/// 绕过各产品线的**识别缓存**重取一次：
/// - WorkBuddy：走 [`crate::catalog_probe::probe_region`]（全仓**唯一**探测入口）——
///   重新向上游识别并写回目录缓存；失败静默（下面读到的仍是缓存 / 内置快照，
///   具体原因由 `CatalogStore::refresh` 写进 `note`）；
/// - Qoder：走 [`crate::qoder::QoderGatewayState::refresh_catalog`]（忽略 TTL 缓存）；
/// - Trae：**无缓存可绕** —— 清单直接读客户端文件（`read_client_model_list`），
///   本次读到的就是客户端那份最新的。
///
/// ⚠️ 监听端口上的 `/v1/models` **不走这条路**（`refresh = false`）：它给客户端用。
pub async fn models_preview(refresh: bool) -> Value {
    let config = super::state::shared_state().config_snapshot().await;
    let specs: Vec<&'static NamespaceSpec> = config.usable_namespaces();
    models_preview_for(&specs, refresh).await
}

/// 指定命名空间集合的模型预览（管理面 / §13.2 平台投影共用）。
///
/// `models_preview` 只覆盖「已启用且有账号」的命名空间（客户端 `/v1/models` 口径）；
/// Agent 绑定需要看到尚未启用但已有账号的平台（绑定后会自动启用命名空间），
/// 因此允许调用方显式传入全部命名空间。
pub(super) async fn models_preview_for(specs: &[&'static NamespaceSpec], refresh: bool) -> Value {
    let entries = collect_namespace_models(specs, refresh).await;
    build_models_response(&entries)
}

/// 一条命名空间的清单视图（`build_models_response` 的输入）。
#[derive(Debug, Clone)]
pub struct NamespaceModels {
    /// 命名空间 id。
    pub namespace: &'static str,
    /// 来源：`live` / `cached` / `builtin`（与两个既有网关、以及模型页**同一套词**）。
    pub source: &'static str,
    /// 识别时间（毫秒）；`builtin` 为 `None`。
    pub fetched_at: Option<i64>,
    /// **非实时必有原因**（契约：非 live ⇒ note 非空）。
    pub note: Option<String>,
    /// 该段的模型对象（`id` 为**裸名**，前缀由本函数加）。
    pub models: Vec<Value>,
}

/// 组装 `/v1/models` 响应体（**纯函数** —— 不起 HTTP 就能测）。
///
/// 做两件事：① 把每个模型的 `id` 改写成 `<命名空间>/<裸名>` 并补 `namespace` 字段；
/// ② 顶层给出**逐段**的来源与原因。
///
/// ⚠️ **不改写裸名以外的字段**：上游的 `context_window` / `credits` / `badges` 等原样透出，
/// 否则两段同名模型的真实差异（倍率、上下文窗口都不同）就看不见了。
///
/// 唯一的例外在各自的 `model_entry` 里已经做完：上下文窗口会被收窄到
/// [`crate::routes::models::CLIENT_SAFE_CONTEXT_WINDOW`]（客户端据此算压缩阈值，
/// 报满值会让它在越界之后才动手）。本函数**不做**这件事 —— 三条产品线各压一次，
/// 这里再压一遍就成了两套口径。
pub fn build_models_response(entries: &[NamespaceModels]) -> Value {
    let mut data: Vec<Value> = Vec::new();
    let mut namespaces = serde_json::Map::new();
    for entry in entries {
        for model in &entry.models {
            let mut model = model.clone();
            if let Some(object) = model.as_object_mut() {
                let bare = object
                    .get("id")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                object.insert(
                    "id".to_string(),
                    Value::String(gateway_namespace::compose(entry.namespace, bare)),
                );
                object.insert(
                    "namespace".to_string(),
                    Value::String(entry.namespace.to_string()),
                );
            }
            data.push(model);
        }
        namespaces.insert(
            entry.namespace.to_string(),
            json!({
                "source": entry.source,
                "fetched_at": entry.fetched_at,
                "note": entry.note,
            }),
        );
    }
    json!({ "object": "list", "data": data, "namespaces": Value::Object(namespaces) })
}

/// D3：按该 Key 的 `models` 清单过滤聚合清单（**纯函数**）。
///
/// - 清单**为空**（不限）⇒ 原样保留；
/// - 清单**非空** ⇒ 只保留裸名命中的模型；匹配口径与请求侧 [`model_allowed`] 完全一致。
/// 命名空间条目即使模型被滤空也保留（与既有「空段仍出现在 source map」行为一致）。
fn filter_entries_by_binding(entries: &mut [NamespaceModels], allowed: &[String]) {
    for entry in entries.iter_mut() {
        entry.models.retain(|model| {
            let bare = model
                .get("id")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            model_allowed(allowed, bare)
        });
    }
}

/// 逐命名空间取清单（WB 走目录缓存，Trae 走客户端清单）。
///
/// ★ 两个产品线的状态都是**进程内单例**，此处直接借用 ⇒ 「三个入口看到同一份池/清单」
/// 是结构性成立的，不靠同步逻辑维持。
///
/// `refresh = true` ⇒ 先绕过各产品线的识别缓存重取（WB 走唯一探测入口、Qoder 忽略 TTL），
/// 再按原路径读取；Trae 无缓存（直读客户端文件）。失败一律**静默降级**到缓存 / 内置，
/// 原因由各产品线自己的 `note` 如实给出（契约：非 `live` ⇒ note 非空）。
async fn collect_namespace_models(
    specs: &[&'static NamespaceSpec],
    refresh: bool,
) -> Vec<NamespaceModels> {
    if specs.is_empty() {
        return Vec::new();
    }
    let wb = <crate::WbGateway as crate::GatewayProduct>::shared_state();
    let trae = <crate::trae::TraeGateway as crate::GatewayProduct>::shared_state();
    // ⚠️ **取快照，不跨 await 持读锁**（本仓既有纪律）：循环里的 WB 探测 / Qoder 拉清单
    //    都是网络 IO，持锁会卡住「禁用模型」这类写操作（`set_model_disabled` 要写锁）。
    let wb_disabled = wb.disabled.read().await.clone();
    let trae_disabled = trae.disabled.read().await.clone();

    /* ⚠️ `Qoder` 分支需要 async 取数（清单要经账号凭据向官方拉取，带缓存）⇒
    这里用 for 循环逐项 await（`.map` 的闭包不是 async）。顺序保持不变。 */
    let mut collected: Vec<NamespaceModels> = Vec::with_capacity(specs.len());
    for spec in specs.iter() {
        collected.push(match gateway_namespace::relay_target_of(spec) {
            RelayTarget::Wb(region) => {
                if refresh {
                    // 管理面「重新识别」：唯一探测入口（内部只用该 region 自己的凭据）。
                    // 失败静默 —— 下面读到的仍是缓存 / 内置快照，并把原因写进 `note`。
                    let _ = crate::catalog_probe::probe_region(&wb, region).await;
                }
                let snapshot = wb.catalogs.current(region);
                let wb_max_context = wb.config.read().await.max_context;
                let models = snapshot
                    .models
                    .iter()
                    // ★ 出口 ① 与调用路径读**同一份** `disabled`（`is_disabled` 是唯一判断点）
                    .filter(|model| {
                        !is_disabled(
                            &wb_disabled,
                            buddy_switch_core::modules::product::scope_of_wb_region(region),
                            &model.id,
                        )
                    })
                    .map(|model| {
                        let mut entry = crate::routes::models::model_entry(
                            model,
                            wb_max_context,
                            buddy_switch_core::modules::product::scope_of_wb_region(region),
                        );
                        if let Some(object) = entry.as_object_mut() {
                            object.insert("namespace".into(), json!(spec.id));
                        }
                        entry
                    })
                    .collect();
                NamespaceModels {
                    namespace: spec.id,
                    source: catalog_source_str(snapshot.source),
                    fetched_at: snapshot.fetched_at,
                    note: snapshot.note.clone(),
                    models,
                }
            }
            RelayTarget::Trae(variant) => {
                if buddy_switch_core::modules::trae::model_list_upstream::is_supported(variant) {
                    if refresh {
                        let _ =
                            buddy_switch_core::modules::trae::model_list_upstream::refresh(variant)
                                .await;
                    } else {
                        buddy_switch_core::modules::trae::model_list_upstream::ensure_fresh(
                            variant,
                        )
                        .await;
                    }
                    crate::trae::catalog::sync_from_upstream_cache(variant);
                }
                // 官方目录（逐模型 dev/max）：过期先同步；失败静默沿用旧缓存。
                crate::trae::catalog::ensure_fresh(variant).await;
                let list =
                    buddy_switch_core::modules::trae::model_list::read_client_model_list(variant);
                let max_mode = crate::trae::TraeGateway::shared_state().max_mode_now();
                let models = crate::trae::payload::models_response_for(
                    variant,
                    trae_disabled.get(buddy_switch_core::modules::product::scope_of_trae_region(
                        variant.region(),
                    )),
                    max_mode,
                )
                .get("data")
                .and_then(|data| data.as_array())
                .cloned()
                .unwrap_or_default();
                let (source, note) = if models.is_empty() {
                    (
                        "unavailable",
                        Some(list.note.unwrap_or_else(|| {
                            "暂无可用模型，请点击「从上游拉取」或启动一次 Trae 客户端".to_string()
                        })),
                    )
                } else if list.source
                    == buddy_switch_core::modules::trae::model_list_upstream::SOURCE_UPSTREAM
                {
                    ("live", list.note)
                } else {
                    ("cached", list.note)
                };
                NamespaceModels {
                    namespace: spec.id,
                    source,
                    fetched_at: Some(list.read_at),
                    note,
                    models,
                }
            }
            /* Qoder 产品线（2026-10-15 接入）：清单来自官方接口（需账号凭据），
            带缓存；拉不到时**空清单 + 可读 note**（契约：非 `live` ⇒ note 非空）。 */
            RelayTarget::Qoder(region) => {
                let qoder = <crate::qoder::QoderGateway as crate::GatewayProduct>::shared_state();
                // `refresh` ⇒ 忽略 TTL 强制重拉（失败仍退回上次成功的结果 + note）。
                let catalog = if refresh {
                    qoder.refresh_catalog(region).await
                } else {
                    qoder.catalog_for(region).await
                };
                let scope = buddy_switch_core::modules::product::scope_of_qoder_region(region);
                let disabled_store = crate::disabled_models::shared();
                let disabled = disabled_store.read().await;
                let models = crate::qoder::payload::models_response(
                    &catalog.models,
                    disabled.get(scope),
                    qoder.max_context_now(),
                    scope,
                )
                .get("data")
                .and_then(|data| data.as_array())
                .cloned()
                .unwrap_or_default();
                drop(disabled);
                NamespaceModels {
                    namespace: spec.id,
                    source: if catalog.models.is_empty() {
                        "unavailable"
                    } else {
                        "live"
                    },
                    fetched_at: Some(buddy_switch_core::modules::config::now_ms()),
                    note: catalog.note,
                    models,
                }
            }
            RelayTarget::External(id) => {
                let provider = crate::external::Provider::parse(id).ok();
                let ids = provider.map(crate::external::chat_model_ids).unwrap_or(&[]);
                let models = ids
                    .iter()
                    .map(|model| {
                        json!({
                            "id": format!("{}/{}", spec.id, model),
                            "object": "model",
                            "owned_by": id,
                            "namespace": spec.id,
                        })
                    })
                    .collect::<Vec<_>>();
                NamespaceModels {
                    namespace: spec.id,
                    source: if models.is_empty() {
                        "unavailable"
                    } else {
                        "builtin"
                    },
                    fetched_at: None,
                    note: models
                        .is_empty()
                        .then(|| "该外部平台尚未接入统一网关".to_string()),
                    models,
                }
            }
        });
    }
    collected
}

/* `qoder_not_wired` 已于 2026-10-15 删除：Qoder 产品线正式接入统一网关，
501/`namespace_product_line_not_wired` 不再是任何路径的出口（不保留死代码）。 */

/// 目录来源 → 稳定字符串（供 `/v1/models` 的 `namespaces[].source`）。
///
/// **穷举、无 `_ =>`**：`CatalogSource` 新增取值时编译失败，而不是静默透出一个陌生来源名。
fn catalog_source_str(source: CatalogSource) -> &'static str {
    match source {
        CatalogSource::Live => "live",
        CatalogSource::Cached => "cached",
        CatalogSource::Builtin => "builtin",
    }
}

/// 从请求头取明文 Key：**`x-api-key` 优先，其次 `Authorization: Bearer`**。
///
/// 与 WB 网关同一规则（Trae 侧只认 Bearer）。统一入口**接受两者** —— 它是一个新入口，
/// 不继承任何一侧的历史包袱；但**绝不按认证头反推产品线**（归属只由命名空间决定）。
fn presented_key(headers: &HeaderMap) -> Option<&str> {
    if let Some(value) = headers
        .get("x-api-key")
        .and_then(|value| value.to_str().ok())
    {
        let value = value.trim();
        if !value.is_empty() {
            return Some(value);
        }
    }
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let raw = raw.trim();
    let token = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))?;
    let token = token.trim();
    if token.is_empty() {
        None
    } else {
        Some(token)
    }
}

#[allow(clippy::result_large_err)]
// `RelayFailure` 承载完整上游响应与诊断上下文，装箱会丢掉「一次就能定位」的可读性。
/// 鉴权：失败时返回**已经构造好**的错误响应（调用方 `return` 即可）。
async fn authenticate(
    state: &UnifiedGatewayState,
    headers: &HeaderMap,
) -> Result<UnifiedApiKeyRecord, Response> {
    let Some(presented) = presented_key(headers) else {
        return Err(error_response(
            StatusCode::UNAUTHORIZED,
            "invalid_request_error",
            "missing_credentials",
            "缺少凭据：请用 `Authorization: Bearer sk-uni-…` 或 `x-api-key: sk-uni-…` 提供统一网关的密钥。",
        ));
    };
    match state.keys.verify(presented) {
        Some(record) => {
            state.keys.touch(&record.id);
            Ok(record)
        }
        // 无效 / 已吊销 / 拿的是两个既有网关的 Key —— 文案要覆盖最后这种最常见的误用
        None => Err(error_response(
            StatusCode::UNAUTHORIZED,
            "invalid_request_error",
            "invalid_api_key",
            "密钥无效或已吊销。注意：统一入口用**独立的**密钥库（`sk-uni-` 开头）——\
             两个既有网关的 `sk-wb-` / `sk-trae-` 密钥不能在这里使用。",
        )),
    }
}

/// OpenAI 形状的错误体（与两条既有网关**同形**，让同一个客户端三处都能读懂）。
fn error_response(
    status: StatusCode,
    kind: &str,
    code: &str,
    message: impl Into<String>,
) -> Response {
    (
        status,
        axum::Json(json!({
            "error": { "message": message.into(), "type": kind, "code": code }
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn record_authorized(namespaces: &[&str]) -> crate::unified::apikey::UnifiedApiKeyRecord {
        crate::unified::apikey::UnifiedApiKeyRecord {
            id: "k1".into(),
            name: "test".into(),
            prefix: "sk-uni-test".into(),
            suffix: "0000".into(),
            hash: "0".repeat(64),
            plaintext: None,
            namespaces: namespaces.iter().map(|v| v.to_string()).collect(),
            biz_namespace: None,
            created_at: 0,
            revoked_at: None,
            last_used_at: None,
            quota_mode: crate::apikey::QuotaMode::Unlimited,
            quota_limit: 0,
            quota_unit: crate::apikey::QuotaUnit::Request,
            quota_period: crate::apikey::QuotaPeriod::None,
            scope_mode: crate::apikey::ScopeMode::All,
            scope_accounts: Vec::new(),
            scope_groups: Vec::new(),
            budget_usd_daily: None,
            budget_usd_monthly: None,
            concurrency: None,
            client: None,
            model_plan: None,
            models: Vec::new(),
        }
    }

    /// `guard_namespace` 的错误没有 `Debug`（它是 HTTP 错误体）⇒ 断言用这个取出来。
    fn expect_guard<'a>(
        config: &UnifiedGatewayConfig,
        record: &crate::unified::apikey::UnifiedApiKeyRecord,
        requested: &'a str,
    ) -> Result<(&'static gateway_namespace::NamespaceSpec, &'a str), HttpError> {
        guard_namespace(config, record, requested)
    }

    /// ★ 豆包：外部命名空间走同一套「在册 → 启用 → 授权」关卡。
    #[test]
    fn doubao_namespace_is_guarded_like_a_derived_namespace() {
        let record = record_authorized(&["doubao"]);
        let enabled = UnifiedGatewayConfig {
            namespaces: vec!["doubao".into()],
            ..Default::default()
        };
        let (spec, bare) = expect_guard(&enabled, &record, "doubao/doubao-pro")
            .unwrap_or_else(|error| panic!("doubao 前缀应被接受：{}", error.message));
        assert_eq!(spec.id, "doubao");
        assert_eq!(bare, "doubao-pro");
        assert_eq!(
            gateway_namespace::relay_target_of(spec),
            RelayTarget::External("doubao")
        );

        // 未启用 ⇒ 明确拒绝，不静默落到默认命名空间。
        let disabled = UnifiedGatewayConfig::default();
        let error = expect_guard(&disabled, &record, "doubao/doubao-pro")
            .expect_err("未启用的外部命名空间必须被拒绝");
        assert_eq!(error.code, "namespace_not_enabled");

        // Key 未授权 ⇒ 403。
        let unauthorized = record_authorized(&["wb-cn"]);
        let error = expect_guard(&enabled, &unauthorized, "doubao/doubao-pro")
            .expect_err("未授权的外部命名空间必须被拒绝");
        assert_eq!(error.code, "namespace_forbidden");
    }

    /// 统一 Key 的 token 记账：OpenAI / Anthropic / Responses 三种 usage 都要取到。
    #[test]
    fn external_usage_parses_all_three_protocols() {
        assert_eq!(
            usage_total_from_json(br#"{"usage":{"total_tokens":42}}"#),
            Some(42)
        );
        assert_eq!(
            usage_total_from_json(br#"{"usage":{"input_tokens":11,"output_tokens":7}}"#),
            Some(18)
        );
        assert_eq!(
            usage_total_from_json(
                br#"{"usage":{"input_tokens":11,"output_tokens":7,"total_tokens":30}}"#
            ),
            Some(30)
        );
        assert_eq!(usage_total_from_json(br#"{"id":"no-usage"}"#), None);
    }

    /// SSE：OpenAI 末帧给 total；Anthropic 的 input 在 start、output 在 delta，
    /// 必须按「两段最大值相加」而不是中途记第一段。
    #[test]
    fn external_usage_survives_split_sse_and_anthropic_two_phase_usage() {
        let openai = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
            "data: {\"usage\":{\"total_tokens\":42}}\n\n",
            "data: [DONE]\n\n"
        );
        assert_eq!(usage_total_from_sse_tail(openai), Some(42));

        let anthropic = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":11,\"output_tokens\":0}}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":7}}\n\n"
        );
        assert_eq!(usage_total_from_sse_tail(anthropic), Some(18));
        assert_eq!(
            usage_total_from_sse_tail(
                "data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":3,\"output_tokens\":4}}}\n\n"
            ),
            Some(7)
        );
        assert_eq!(usage_total_from_sse_tail("data: [DONE]\n\n"), None);
    }

    /// 任务1/B2：SSE 用量明细 breakdown —— OpenAI chat、Responses、跨 chunk 拼接、无 usage。
    #[test]
    fn sse_usage_breakdown_openai_responses_split_and_none() {
        // ① OpenAI chat 标准末帧：prompt/completion + cached details + 显式 total。
        let openai = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
            "data: {\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":5,",
            "\"prompt_tokens_details\":{\"cached_tokens\":2},\"total_tokens\":15}}\n\n",
            "data: [DONE]\n\n"
        );
        let breakdown = usage_breakdown_from_sse_tail(openai).expect("OpenAI usage 应解析");
        assert_eq!(
            breakdown,
            SseUsageBreakdown {
                prompt: 10,
                completion: 5,
                cached: 2,
                total: 15,
            }
        );
        assert_eq!(usage_total_from_sse_tail(openai), Some(15));

        // ② Responses API：input/output + input_tokens_details.cached_tokens + total。
        let responses = concat!(
            "event: response.completed\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"usage\":{",
            "\"input_tokens\":8,\"output_tokens\":3,",
            "\"input_tokens_details\":{\"cached_tokens\":1},\"total_tokens\":11}}}\n\n"
        );
        let breakdown = usage_breakdown_from_sse_tail(responses).expect("Responses usage 应解析");
        assert_eq!(breakdown.prompt, 8);
        assert_eq!(breakdown.completion, 3);
        assert_eq!(breakdown.cached, 1);
        assert_eq!(breakdown.total, 11);

        // total 缺省时用 prompt + completion（cached 仍可单独取到）。
        let no_total =
            "data: {\"usage\":{\"prompt_tokens\":4,\"completion_tokens\":6,\"prompt_tokens_details\":{\"cached_tokens\":1}}}\n\n";
        let breakdown = usage_breakdown_from_sse_tail(no_total).unwrap();
        assert_eq!(breakdown.total, 10);
        assert_eq!(breakdown.cached, 1);
        assert_eq!(usage_total_from_sse_tail(no_total), Some(10));

        // ③ 跨 chunk：单行 JSON 被 TCP 拆开，tail 累积拼接后仍可解析。
        let joined = format!(
            "{} {}",
            "data: {\"usage\":{\"prompt_tokens\":7,\"completion_tokens\":2,\"total_tokens\":",
            "9}}\n\n"
        );
        let breakdown = usage_breakdown_from_sse_tail(&joined).expect("拼接后应解析");
        assert_eq!(breakdown.prompt, 7);
        assert_eq!(breakdown.completion, 2);
        assert_eq!(breakdown.total, 9);

        // ④ 无 usage → None（不记 0）。
        assert_eq!(usage_breakdown_from_sse_tail("data: [DONE]\n\n"), None);
        assert_eq!(
            usage_breakdown_from_sse_tail("data: {\"choices\":[]}\n\n"),
            None
        );
        assert_eq!(usage_total_from_sse_tail(""), None);
    }

    /// ★★ 安全审计 P2-9：`default_namespace` 必须是**能生效**的开关。
    ///
    /// 改造前它只被持久化、被 `validate()` 校验、被 `/unified/config` 回显，
    /// **请求路径从不读它** —— 设了之后裸模型名仍然是 400 `namespace_prefix_required`。
    #[test]
    fn default_namespace_lets_a_bare_model_name_through() {
        let record = record_authorized(&["wb-cn"]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["wb-cn".into()],
            default_namespace: Some("wb-cn".into()),
            ..Default::default()
        };
        let (spec, bare) = expect_guard(&config, &record, "glm-5.3")
            .unwrap_or_else(|error| panic!("裸名应当被接受：{}", error.message));
        assert_eq!(spec.id, "wb-cn");
        assert_eq!(bare, "glm-5.3", "裸名要原样作为模型名往下传");

        // 带前缀时前缀优先，默认值不参与。
        let (spec, bare) = expect_guard(&config, &record, "wb-cn:glm-5.3")
            .unwrap_or_else(|error| panic!("带前缀也通：{}", error.message));
        assert_eq!(spec.id, "wb-cn");
        assert_eq!(bare, "glm-5.3");
    }

    /// 没配默认命名空间 ⇒ 维持原来的**明确拒绝**（`None` = 不猜）。
    #[test]
    fn bare_model_name_is_still_rejected_without_a_default_namespace() {
        let record = record_authorized(&["wb-cn"]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["wb-cn".into()],
            default_namespace: None,
            ..Default::default()
        };
        let error = expect_guard(&config, &record, "glm-5.3").expect_err("必须拒绝");
        assert_eq!(error.code, "namespace_prefix_required");
        assert!(
            error.message.contains("默认命名空间"),
            "文案要告诉用户「怎么才能让裸名可用」: {}",
            error.message
        );
    }

    /// 默认命名空间指向一个**未启用**的命名空间 ⇒ 仍按「未启用」拒绝，不静默改路由。
    #[test]
    fn default_namespace_must_also_be_enabled() {
        let record = record_authorized(&["wb-cn", "trae-global"]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["wb-cn".into()],
            default_namespace: Some("trae-global".into()),
            ..Default::default()
        };
        let error = expect_guard(&config, &record, "glm-5.3").expect_err("必须拒绝");
        assert_eq!(error.code, "namespace_not_enabled");

        // 该 Key 没被授权同一命名空间时同样是 403（授权判定不能被默认值绕过）。
        let narrow = record_authorized(&["wb-cn"]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["wb-cn".into()],
            default_namespace: Some("trae-global".into()),
            ..Default::default()
        };
        let error = expect_guard(&config, &narrow, "glm-5.3").expect_err("必须拒绝");
        assert_eq!(error.code, "namespace_not_enabled", "先判启用，再判授权");
    }
    use crate::unified::UnifiedApiKeyStore;

    fn entry(namespace: &'static str, source: &'static str, models: &[&str]) -> NamespaceModels {
        NamespaceModels {
            namespace,
            source,
            fetched_at: Some(1_760_400_000_000),
            note: None,
            models: models
                .iter()
                .map(|id| json!({ "id": id, "object": "model" }))
                .collect(),
        }
    }

    /// D3：`models` 清单非空时只保留命中模型；大小写不敏感、trim 后比较。
    #[test]
    fn binding_filter_keeps_only_allowed_models() {
        let mut entries = vec![entry(
            "wb-cn",
            "live",
            &["glm-5.3", "deepseek-v4-flash", "Kimi-K2"],
        )];
        let allowed = vec!["  GLM-5.3  ".to_string(), "kimi-k2".to_string()];
        filter_entries_by_binding(&mut entries, &allowed);
        let kept: Vec<&str> = entries[0]
            .models
            .iter()
            .map(|m| m["id"].as_str().unwrap())
            .collect();
        assert_eq!(kept, vec!["glm-5.3", "Kimi-K2"]);
        assert!(!kept.contains(&"deepseek-v4-flash"), "未命中的必须滤掉");
    }

    /// D3：空清单 = 不限，聚合清单原样保留。
    #[test]
    fn empty_binding_allowlist_keeps_all_models() {
        let mut entries = vec![entry("wb-cn", "live", &["glm-5.3", "deepseek-v4-flash"])];
        filter_entries_by_binding(&mut entries, &[]);
        assert_eq!(entries[0].models.len(), 2);
    }

    /// D3：请求侧越权模型命中 `model_not_allowed` 判定（裸名不允许即拒绝）。
    #[test]
    fn request_model_miss_is_marked_not_allowed() {
        let allowed = vec!["glm-5.3".to_string()];
        assert!(!model_allowed(&allowed, "deepseek-v4-flash"));
        assert!(model_allowed(&allowed, "GLM-5.3"));
        assert!(model_allowed(&[], "any-model"));
    }

    /// D3：actor 带上绑定客户端，鉴权 / 记账 / 决策侧可读。
    #[test]
    fn actor_carries_bound_client() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-uni-actor-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let usage =
            std::sync::Arc::new(crate::key_usage::KeyUsageStore::new(dir.join("usage.json")));
        let record = record_authorized(&["wb-cn"]);
        let actor = crate::apikey::KeyActor::new(
            record.id.clone(),
            record.policy(),
            usage.clone(),
            "unified",
        )
        .with_client(Some("claude-code".into()));
        assert_eq!(actor.client.as_deref(), Some("claude-code"));

        let generic =
            crate::apikey::KeyActor::new(record.id.clone(), record.policy(), usage, "unified");
        assert!(generic.client.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// ★ id 必须被改写成 `<命名空间>/<裸名>`，且补上 `namespace` 字段。
    #[test]
    fn ids_are_prefixed_and_tagged() {
        let response = build_models_response(&[entry("wb-cn", "live", &["deepseek-v4.1-flash"])]);
        assert_eq!(response["object"], "list");
        assert_eq!(response["data"][0]["id"], "wb-cn/deepseek-v4.1-flash");
        assert_eq!(response["data"][0]["namespace"], "wb-cn");
        assert_eq!(
            response["data"][0]["object"], "model",
            "其余字段必须原样保留"
        );
    }

    /// ★★ 同名模型来自两个命名空间 ⇒ **两条并列**，正是本需求要的结果（不再互相覆盖）。
    #[test]
    fn the_same_model_from_two_namespaces_coexists() {
        let response = build_models_response(&[
            entry("wb-cn", "live", &["deepseek-v4.1-flash"]),
            entry("wb-global", "cached", &["deepseek-v4.1-flash"]),
        ]);
        let ids: Vec<&str> = response["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|model| model["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            vec!["wb-cn/deepseek-v4.1-flash", "wb-global/deepseek-v4.1-flash"]
        );
        assert_ne!(ids[0], ids[1], "两条 id 必须不同，否则客户端仍会按 id 去重");
    }

    /// ★ 逐段来源与原因：顶层 `namespaces` 必须**每段一条**，未实时的那段 note 非空。
    #[test]
    fn each_namespace_carries_its_own_source_and_reason() {
        let with_reason = NamespaceModels {
            namespace: "trae-cn",
            source: "builtin",
            fetched_at: None,
            note: Some("客户端未拉取过模型清单".to_string()),
            models: vec![],
        };
        let response = build_models_response(&[
            entry("wb-cn", "live", &["a"]),
            entry("wb-global", "cached", &["b"]),
            with_reason,
        ]);
        let namespaces = response["namespaces"].as_object().unwrap();
        assert_eq!(namespaces.len(), 3, "每段都要有自己的来源条目");
        assert_eq!(namespaces["wb-cn"]["source"], "live");
        assert_eq!(namespaces["wb-cn"]["note"], Value::Null, "live 不需要解释");
        assert_eq!(namespaces["wb-global"]["source"], "cached");
        assert_eq!(namespaces["trae-cn"]["source"], "builtin");
        assert_eq!(namespaces["trae-cn"]["fetched_at"], Value::Null);
        assert!(
            !namespaces["trae-cn"]["note"]
                .as_str()
                .unwrap()
                .trim()
                .is_empty(),
            "非实时必须有原因（恒非空契约）"
        );
    }

    /// 空命名空间集 ⇒ 空清单 + 空 `namespaces`（不是 `null`、不是 500）。
    #[test]
    fn empty_input_yields_an_empty_but_well_formed_body() {
        let response = build_models_response(&[]);
        assert_eq!(response["data"].as_array().unwrap().len(), 0);
        assert_eq!(response["namespaces"].as_object().unwrap().len(), 0);
        assert_eq!(response["object"], "list");
    }

    /// 一段里没有模型（例如全部被禁用）⇒ 该段仍在 `namespaces` 里出现（**能被看见**），
    /// 但 `data` 里没有它的行 —— 否则用户分不清「这段没有模型」还是「这段没启用」。
    #[test]
    fn a_namespace_with_no_models_still_appears_in_the_source_map() {
        let response = build_models_response(&[entry("wb-cn", "live", &[])]);
        assert!(response["data"].as_array().unwrap().is_empty());
        assert_eq!(response["namespaces"].as_object().unwrap().len(), 1);
        assert_eq!(response["namespaces"]["wb-cn"]["source"], "live");
    }

    /// 缺 `id` 的脏条目不得 panic（上游字段会变；脏值不能让整条请求 500）。
    #[test]
    fn a_model_without_an_id_does_not_panic() {
        let dirty = NamespaceModels {
            namespace: "wb-cn",
            source: "live",
            fetched_at: None,
            note: None,
            models: vec![json!({ "object": "model" })],
        };
        let response = build_models_response(&[dirty]);
        assert_eq!(
            response["data"][0]["id"], "wb-cn/",
            "裸名缺失时只留前缀，不 panic"
        );
    }

    /// 取 Key 的规则：`x-api-key` 优先；`Bearer`（大小写 b 都认）；都没有 ⇒ `None`。
    #[test]
    fn key_extraction_prefers_x_api_key_and_accepts_bearer() {
        let mut headers = HeaderMap::new();
        assert!(presented_key(&headers).is_none(), "空头必须返回 None");

        headers.insert("x-api-key", "sk-uni-aaaa".parse().unwrap());
        assert_eq!(presented_key(&headers), Some("sk-uni-aaaa"));

        headers.insert(header::AUTHORIZATION, "Bearer sk-uni-bbbb".parse().unwrap());
        assert_eq!(
            presented_key(&headers),
            Some("sk-uni-aaaa"),
            "x-api-key 优先"
        );

        headers.remove("x-api-key");
        assert_eq!(presented_key(&headers), Some("sk-uni-bbbb"));

        headers.insert(header::AUTHORIZATION, "bearer sk-uni-cccc".parse().unwrap());
        assert_eq!(
            presented_key(&headers),
            Some("sk-uni-cccc"),
            "小写 bearer 也要认"
        );

        headers.insert(header::AUTHORIZATION, "  sk-uni-dddd  ".parse().unwrap());
        assert_eq!(presented_key(&headers), None, "无 Bearer 前缀的裸值不认");

        headers.insert(header::AUTHORIZATION, "Bearer    ".parse().unwrap());
        assert_eq!(presented_key(&headers), None, "空 token 不认");
    }

    // ─────────────── `/v1/chat/completions` 的命名空间把关（全部发生在**分派之前**）───────────────

    /// 建一把 Key 并拿到已构建好的 router。
    ///
    /// ★ 这些用例**只走「分派之前」的拒绝路径**，因此**不会碰真实账号池 / 日志 / 账本** ——
    /// 不会在用户的 `~/.buddy-switch/` 下留任何痕迹（转发成功的那条路必须有账号才能跑，不放在单测里）。
    async fn app_with_key(namespaces: &[&str]) -> (axum::Router, std::path::PathBuf, String) {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-unified-chat-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let state = UnifiedGatewayState::with_keys(
            UnifiedGatewayConfig::default(),
            UnifiedApiKeyStore::new(dir.join("keys.json")),
        );
        let owner = state.clone();
        let (_record, plaintext) = owner
            .keys
            .create(
                "测试".to_string(),
                namespaces.iter().map(|id| id.to_string()).collect(),
                None,
            )
            .unwrap();
        let app = super::super::router(state);
        (app, dir, plaintext)
    }

    /// 发一条 POST 到 `/v1/chat/completions` 并取 (状态码, JSON 体)。
    async fn post(app: &axum::Router, auth: Option<&str>, body: &str) -> (StatusCode, Value) {
        post_to(app, "/v1/chat/completions", auth, body).await
    }

    /// 发一条 POST 到指定路径并取 (状态码, JSON 体)。
    async fn post_to(
        app: &axum::Router,
        path: &str,
        auth: Option<&str>,
        body: &str,
    ) -> (StatusCode, Value) {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;

        let mut builder = Request::builder()
            .method("POST")
            .uri(path)
            .header("content-type", "application/json");
        if let Some(token) = auth {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        let response = app
            .clone()
            .oneshot(builder.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, json)
    }

    /// ★ 裸模型名被拒，且错误文案**列出本入口启用的前缀**（用户一次就能改对）。
    #[tokio::test]
    async fn bare_model_name_is_rejected_with_the_enabled_prefixes() {
        let (app, dir, key) = app_with_key(&["wb-cn"]).await;
        let (status, body) = post(&app, Some(&key), r#"{"model":"deepseek-v4.1-flash"}"#).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "namespace_prefix_required");
        let message = body["error"]["message"].as_str().unwrap();
        assert!(message.contains("wb-cn/"), "应列出可用前缀：{message}");
        assert!(
            message.contains("trae-global/"),
            "应列出全部启用项：{message}"
        );
        assert!(
            message.contains("deepseek-v4.1-flash"),
            "应回显用户填的名字：{message}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ 未授权的命名空间 ⇒ 403（且点名「这把 Key 有什么」）。
    #[tokio::test]
    async fn unauthorized_namespace_is_forbidden() {
        let (app, dir, key) = app_with_key(&["wb-cn"]).await;
        let (status, body) = post(
            &app,
            Some(&key),
            r#"{"model":"trae-cn:deepseek-v4.1-flash"}"#,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "namespace_forbidden");
        let message = body["error"]["message"].as_str().unwrap();
        assert!(message.contains("trae-cn"), "{message}");
        assert!(
            message.contains("wb-cn"),
            "应说明这把 Key 只授权了什么：{message}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ 退役的命名空间必须在**鉴权之前**就被拒（issue #28 收敛后的等价判据）。
    ///
    /// ## 为什么换掉了原来那条用例
    ///
    /// 原用例拿 `traecode-cn`（扩展层、`default_on: false`）验「在册但未启用 ⇒ 400」。
    /// 收敛后 Trae 的四条扩展层命名空间随程序位一并退役、扩展层**清空**，
    /// 全表只剩 6 条派生层且**全部 `default_on: true`** ⇒ 「在册但未启用」这个状态
    /// 在本仓**不再存在**，原用例的前提消失。
    ///
    /// 收敛后的等价风险是「**已退役的 id 仍被当成合法命名空间**」—— 那会让用户给
    /// 一个已卸载的客户端发流量，得到的是更难排查的 503/空池而不是 400。
    /// ⇒ 这里改验「退役 id fail-closed」。
    #[tokio::test]
    async fn retired_namespace_is_rejected_before_the_authorization_check() {
        let (app, dir, key) = app_with_key(&["wb-cn"]).await;
        for retired in [
            "traework-cn",
            "traework-global",
            "traecode-cn",
            "traecode-global",
        ] {
            let (status, body) = post(
                &app,
                Some(&key),
                &format!(r#"{{"model":"{retired}:glm-5.3"}}"#),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "退役命名空间 {retired} 必须 400（而不是放行去打上游）"
            );
            assert_ne!(
                body["error"]["code"], "namespace_not_enabled",
                "{retired} 已不在册，不该报「未启用」"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 缺凭据 ⇒ 401；且文案说明「统一入口用独立的 `sk-uni-` 库」（最常见的误用）。
    #[tokio::test]
    async fn missing_or_wrong_credentials_are_actionable() {
        let (app, dir, _key) = app_with_key(&["wb-cn"]).await;

        let (status, body) = post(&app, None, r#"{"model":"wb-cn:x"}"#).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "missing_credentials");

        // 拿两个既有网关的 Key 来用（最常见误用）
        let (status, body) = post(&app, Some("sk-wb-deadbeef"), r#"{"model":"wb-cn:x"}"#).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "invalid_api_key");
        let message = body["error"]["message"].as_str().unwrap();
        assert!(
            message.contains("sk-uni-"),
            "要点明统一入口的 Key 前缀：{message}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// `wb-cn:` 后面没有模型名 ⇒ 400（不是把它当合法请求送去上游）。
    #[tokio::test]
    async fn empty_model_name_after_the_prefix_is_rejected() {
        let (app, dir, key) = app_with_key(&["wb-cn"]).await;
        let (status, body) = post(&app, Some(&key), r#"{"model":"wb-cn:"}"#).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "empty_model_name");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 非法 JSON ⇒ 400（与两条既有网关同款），**不进中继**。
    #[tokio::test]
    async fn invalid_json_is_rejected() {
        let (app, dir, key) = app_with_key(&["wb-cn"]).await;
        let (status, body) = post(&app, Some(&key), "not json").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "invalid_json");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ Trae 命名空间在**分派之前**的把关同样成立（未授权 ⇒ 403，不会被偷偷转发到别处）。
    ///
    /// ⚠️ **不在这里测「已授权的 Trae 请求真的转发」**：那一跳会用到**真实的** Trae 账号池与落盘路径
    /// （冷却 / 账本 / 日志），跑一次就会在用户 `~/.buddy-switch/trae/` 下留痕迹。
    /// 该路径由「直接调 `chat_for_variant` 的既有 Trae e2e（自带隔离状态与假上游）」间接覆盖。
    #[tokio::test]
    async fn trae_namespace_is_guarded_before_dispatch() {
        let (app, dir, key) = app_with_key(&["wb-cn"]).await;
        let (status, body) = post(&app, Some(&key), r#"{"model":"trae-global:glm-5.3"}"#).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "未授权的 Trae 命名空间必须被拦住"
        );
        assert_eq!(body["error"]["code"], "namespace_forbidden");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ `trae_namespace_is_guarded_before_dispatch` 的对应断言 + 两个新端点的设计点。
    ///
    /// ⚠️ 与 Trae 转发同款：**只测分派之前**（`/v1/responses` + Trae 那条在触碰账号池之前就返回）。
    #[tokio::test]
    async fn messages_endpoint_uses_the_anthropic_error_shape() {
        let (app, dir, key) = app_with_key(&["wb-cn"]).await;
        let (status, body) = post_to(
            &app,
            "/v1/messages",
            Some(&key),
            r#"{"model":"deepseek-v4.1-flash","max_tokens":16}"#,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        // Anthropic 形状：顶层 `type: "error"`；`code` 是非标准字段，客户端会忽略但日志能用
        assert_eq!(body["type"], "error");
        assert_eq!(body["error"]["code"], "namespace_prefix_required");
        assert_eq!(body["error"]["type"], "invalid_request_error");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★★ `/v1/responses` + Trae 命名空间 ⇒ **进入 Trae 中继**（2026-10-22 补齐）。
    ///
    /// 断言「不再是 501、不再报端点不支持」——这两条才是本次改动的契约。
    /// 刻意**不**断言具体状态码：隔离环境里 Trae 账号池为空 ⇒ 中继回 503
    /// `no_healthy_account`，而真机若凑巧有账号就会走得更远；把状态码钉死等于
    /// 让用例依赖运行环境。
    #[tokio::test]
    async fn responses_endpoint_dispatches_trae_namespaces() {
        let (app, dir, key) = app_with_key(&["trae-cn"]).await;
        let (status, body) = post_to(
            &app,
            "/v1/responses",
            Some(&key),
            r#"{"model":"trae-cn:deepseek-v4.1-flash"}"#,
        )
        .await;
        assert_ne!(
            status,
            StatusCode::NOT_IMPLEMENTED,
            "Trae 已支持 /v1/responses，不得再回 501：{body}"
        );
        assert_ne!(
            body["error"]["code"], "endpoint_not_supported_for_namespace",
            "该错误码已随 501 路径一起移除：{body}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 三个 LLM 端点**共用同一份**把关：裸名在任一端点都被同样地拒绝。
    ///
    /// 可证伪：若有人给某个端点另写一份判断而漏掉某道 ⇒ 本用例在该端点变红。
    #[tokio::test]
    async fn all_three_llm_endpoints_share_the_same_guard() {
        let (app, dir, key) = app_with_key(&["wb-cn"]).await;
        for path in ["/v1/chat/completions", "/v1/messages", "/v1/responses"] {
            let (status, body) = post_to(&app, path, Some(&key), r#"{"model":"glm-5.3"}"#).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
            assert_eq!(body["error"]["code"], "namespace_prefix_required", "{path}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// D3：绑定清单主备角色映射 —— `models[0]` 主、`models[1]` 备；
    /// `backup` 方案首选 `models[1]` 且不再二次回落。
    #[test]
    fn plan_models_resolves_primary_backup_roles() {
        let models = vec!["glm-5.3".to_string(), "deepseek-v4".to_string()];
        let plan = plan_models(&models, &None);
        assert_eq!(plan.primary.as_deref(), Some("glm-5.3"));
        assert_eq!(plan.backup.as_deref(), Some("deepseek-v4"));

        // backup 方案：首选 models[1]，备份为 None（不再二次回落）。
        let backup = plan_models(&models, &Some("backup".to_string()));
        assert_eq!(backup.primary.as_deref(), Some("deepseek-v4"));
        assert!(backup.backup.is_none());

        // 主备同名 ⇒ 不产生备用。
        let same = plan_models(&["x".to_string(), "x".to_string()], &None);
        assert!(same.backup.is_none());

        // 空清单 ⇒ 跟随请求模型，不回落。
        let empty = plan_models(&[], &None);
        assert!(empty.primary.is_none() && empty.backup.is_none());
    }

    /// D3：可重试状态白名单；400/401/403/404 等请求 / 鉴权错误不触发回落。
    #[test]
    fn retryable_status_covers_only_transient_upstream() {
        for code in [429, 500, 502, 503, 504] {
            assert!(
                retryable_status(StatusCode::from_u16(code).unwrap()),
                "{code}"
            );
        }
        for code in [400, 401, 403, 404] {
            assert!(
                !retryable_status(StatusCode::from_u16(code).unwrap()),
                "{code}"
            );
        }
    }

    /// D3：回落判定 —— 无备份不回落；503 有备份回落；401 不回落；backup 方案不二次回落。
    /// 回落只走一次分支（外层无循环），故总尝试 ≤ 2，backup 再失败也不会第 3 次出站。
    #[test]
    fn fallback_only_once_with_a_backup_on_retryable() {
        let models = vec!["a".to_string(), "b".to_string()];
        let primary_plan = plan_models(&models, &None);
        assert!(should_fallback(
            &primary_plan,
            StatusCode::SERVICE_UNAVAILABLE
        ));
        assert!(!should_fallback(&primary_plan, StatusCode::UNAUTHORIZED));

        let no_backup = plan_models(&["a".to_string()], &None);
        assert!(!should_fallback(
            &no_backup,
            StatusCode::SERVICE_UNAVAILABLE
        ));

        let backup_plan = plan_models(&models, &Some("backup".to_string()));
        assert!(!should_fallback(
            &backup_plan,
            StatusCode::SERVICE_UNAVAILABLE
        ));

        assert_eq!(
            fallback_reason(StatusCode::SERVICE_UNAVAILABLE),
            "status_503"
        );
    }

    // ── D3 端到端 mock 出站断言（R4-3b）──────────────────────────────────────
    //
    // 用可注入发送器 [`MockUpstream`] 代替真实上游，计数器记录每次出站的模型与状态，
    // 验证回落编排：主模型可重试失败仅回落一次、总出站 ≤ 2、备份再失败不第三跳；
    // 非可重试错误不回落；`backup` 方案不二次回落；回落事件进 `route_decisions.jsonl` 可读回。

    #[derive(Clone, Debug)]
    struct MockAttempt {
        model: String,
    }

    /// 计数器 mock 上游：按尝试序号返回编排好的状态，并记录每次出站的模型。
    struct MockUpstream {
        attempts: std::sync::Arc<std::sync::Mutex<Vec<MockAttempt>>>,
        responses: Vec<StatusCode>,
    }

    impl MockUpstream {
        fn new(responses: Vec<StatusCode>) -> Self {
            Self {
                attempts: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
                responses,
            }
        }
    }

    impl UpstreamSender for MockUpstream {
        fn send<'a>(
            &'a self,
            _spec: &'static NamespaceSpec,
            body: Bytes,
            _headers: &'a HeaderMap,
            _endpoint: LlmEndpoint,
            _actor: &'a std::sync::Arc<crate::apikey::KeyActor>,
        ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>> {
            let attempts = self.attempts.clone();
            let idx = attempts.lock().unwrap().len();
            let status = self
                .responses
                .get(idx)
                .copied()
                .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            let model = serde_json::from_slice::<Value>(&body)
                .ok()
                .and_then(|v| v.get("model").and_then(|m| m.as_str()).map(String::from))
                .unwrap_or_default();
            attempts.lock().unwrap().push(MockAttempt { model });
            Box::pin(async move { (status, Json(json!({"ok": true}))).into_response() })
        }
    }

    fn record_with_binding(
        namespaces: &[&str],
        model_plan: Option<&str>,
        models: Vec<String>,
    ) -> UnifiedApiKeyRecord {
        let mut record = record_authorized(namespaces);
        record.model_plan = model_plan.map(String::from);
        record.models = models;
        record
    }

    /// 跑一次回落编排，返回 (最终状态码, 出站尝试序列, 最后一条回落记录)。
    ///
    /// 台账在守卫存活期内读回：守卫 drop 会清理隔离目录，故不能回到调用方再读。
    async fn run_fallback_case(
        record: &UnifiedApiKeyRecord,
        requested: &str,
        responses: Vec<StatusCode>,
    ) -> (StatusCode, Vec<MockAttempt>, Option<ModelFallback>) {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-d3-fallback-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _guard = crate::test_env::HomeEnvGuard::set(dir.clone());
        let usage =
            std::sync::Arc::new(crate::key_usage::KeyUsageStore::new(dir.join("usage.json")));
        let actor = std::sync::Arc::new(
            crate::apikey::KeyActor::new(record.id.clone(), record.policy(), usage, "unified")
                .with_client(record.client.clone()),
        );
        let config = UnifiedGatewayConfig::default();
        let (spec, bare) = match guard_namespace(&config, record, requested) {
            Ok(pair) => pair,
            Err(error) => panic!("主模型命名空间应通过把关：{}", error.message),
        };
        let raw = serde_json::to_string(&json!({"model": requested})).unwrap();
        let plan = plan_models(&record.models, &record.model_plan);
        let mock = MockUpstream::new(responses);
        let response = dispatch_with_fallback(
            &plan,
            &config,
            record,
            spec,
            bare,
            &HeaderMap::new(),
            LlmEndpoint::Chat,
            &raw,
            false,
            &actor,
            &mock,
        )
        .await;
        let attempts = mock.attempts.lock().unwrap().clone();
        let fallback = crate::route_recording::read_recent(&dir, "unified", 10)
            .into_iter()
            .last()
            .and_then(|record| record.model_fallback);
        (response.status(), attempts, fallback)
    }

    // ── WP-A 请求 / 响应挂点语义测试 ──────────────────────────────────────

    #[derive(Clone)]
    enum TestChainAction {
        // 保留变体供后续请求改写测试；当前测试路径未构造，显式放行避免 test 构建 warning。
        #[allow(dead_code)]
        RewriteRequestModel { to: String },
        RejectRequest { code: String, message: String },
        RewriteResponse { key: String, value: Value },
        RejectResponse { code: String, message: String },
    }

    /// 测试用中间件：按动作声明请求 / 响应钩子，复用链执行器与审计接线。
    struct TestChainMw {
        meta: crate::middleware::MiddlewareMeta,
        action: TestChainAction,
    }

    impl TestChainMw {
        fn new(id: &str, action: TestChainAction) -> Arc<dyn crate::middleware::Middleware> {
            let hooks = match action {
                TestChainAction::RewriteRequestModel { .. }
                | TestChainAction::RejectRequest { .. } => vec![crate::middleware::Hook::OnRequest],
                TestChainAction::RewriteResponse { .. }
                | TestChainAction::RejectResponse { .. } => vec![crate::middleware::Hook::OnResponse],
            };
            Arc::new(Self {
                meta: crate::middleware::MiddlewareMeta {
                    id: id.to_string(),
                    order: 10,
                    hooks,
                    on_error: crate::middleware::OnError::Keep,
                    timeout_ms: crate::middleware::DEFAULT_TIMEOUT_MS,
                },
                action,
            })
        }
    }

    impl crate::middleware::Middleware for TestChainMw {
        fn meta(&self) -> &crate::middleware::MiddlewareMeta {
            &self.meta
        }

        fn on_request(
            &self,
            ctx: &mut crate::middleware::RequestCtx,
        ) -> crate::middleware::MiddlewareInvoke {
            match &self.action {
                TestChainAction::RewriteRequestModel { to } => {
                    ctx.body["model"] = json!(to);
                    crate::middleware::MiddlewareInvoke {
                        outcome: crate::middleware::MiddlewareOutcome::Continue,
                        fields: vec!["model".into()],
                    }
                }
                TestChainAction::RejectRequest { code, message } => {
                    crate::middleware::MiddlewareInvoke {
                        outcome: crate::middleware::MiddlewareOutcome::Reject {
                            code: code.clone(),
                            message: message.clone(),
                        },
                        fields: Vec::new(),
                    }
                }
                _ => crate::middleware::MiddlewareInvoke::default(),
            }
        }

        fn on_response(
            &self,
            ctx: &mut crate::middleware::ResponseCtx,
        ) -> crate::middleware::MiddlewareInvoke {
            match &self.action {
                TestChainAction::RewriteResponse { key, value } => {
                    ctx.body[key.clone()] = value.clone();
                    crate::middleware::MiddlewareInvoke {
                        outcome: crate::middleware::MiddlewareOutcome::Continue,
                        fields: vec![key.clone()],
                    }
                }
                TestChainAction::RejectResponse { code, message } => {
                    crate::middleware::MiddlewareInvoke {
                        outcome: crate::middleware::MiddlewareOutcome::Reject {
                            code: code.clone(),
                            message: message.clone(),
                        },
                        fields: Vec::new(),
                    }
                }
                _ => crate::middleware::MiddlewareInvoke::default(),
            }
        }
    }

    /// 复位进程链快照，避免测试间串扰。
    fn reset_chain() {
        crate::middleware::set_chain(Arc::new(crate::middleware::MiddlewareChain::empty()));
    }

    /// 为直连编排测试准备隔离 home / 账本 / actor。
    async fn fallback_actor(
        record: &UnifiedApiKeyRecord,
    ) -> (std::path::PathBuf, Arc<crate::apikey::KeyActor>) {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-mw-{}-{}",
            uuid::Uuid::new_v4().simple(),
            std::process::id()
        ));
        let _guard = crate::test_env::HomeEnvGuard::set(dir.clone());
        let usage =
            std::sync::Arc::new(crate::key_usage::KeyUsageStore::new(dir.join("usage.json")));
        let actor = std::sync::Arc::new(
            crate::apikey::KeyActor::new(record.id.clone(), record.policy(), usage, "unified")
                .with_client(record.client.clone()),
        );
        (dir, actor)
    }

    /// 中间件改写后的模型必须被上游采用，不得被编排层改回原模型。
    #[tokio::test]
    async fn request_middleware_rewritten_model_is_adopted_by_upstream() {
        let record = record_with_binding(
            &["wb-cn"],
            None,
            vec!["wb-cn:model-a".into(), "wb-cn:model-b".into()],
        );
        let (_dir, actor) = fallback_actor(&record).await;
        let config = UnifiedGatewayConfig::default();
        let (spec, bare) = match guard_namespace(&config, &record, "wb-cn:model-b") {
            Ok(pair) => pair,
            Err(error) => panic!("改写模型命名空间应通过把关：{}", error.message),
        };
        // 已被中间件改写的 body（model-b）；编排层不得再强制回写 plan 主模型 model-a。
        let raw = serde_json::to_string(&json!({"model": "wb-cn:model-b", "messages": []}))
            .unwrap();
        let plan = plan_models(&record.models, &record.model_plan);
        let mock = MockUpstream::new(vec![StatusCode::OK]);
        let response = dispatch_with_fallback(
            &plan,
            &config,
            &record,
            spec,
            bare,
            &HeaderMap::new(),
            LlmEndpoint::Chat,
            &raw,
            true,
            &actor,
            &mock,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let attempts = mock.attempts.lock().unwrap().clone();
        assert_eq!(attempts.len(), 1);
        assert_eq!(
            attempts[0].model, "wb-cn:model-b",
            "上游必须收到改写后的模型，不得被改回 model-a"
        );
    }

    /// 请求 Reject：隐私 `block` 映射 422 `permission_error`，错误机器码透传。
    #[tokio::test]
    async fn request_reject_privacy_blocked_maps_to_422() {
        let (app, _dir, key) = app_with_key(&["wb-cn"]).await;
        let mw = TestChainMw::new(
            "mw-block",
            TestChainAction::RejectRequest {
                code: "err.privacy.blocked".into(),
                message: "命中敏感词".into(),
            },
        );
        crate::middleware::set_chain(Arc::new(crate::middleware::MiddlewareChain::from_items(vec![
            mw,
        ])));
        let (status, body) = post(
            &app,
            Some(&key),
            r#"{"model":"wb-cn:model-a","messages":[]}"#,
        )
        .await;
        reset_chain();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["error"]["code"], "err.privacy.blocked");
        assert_eq!(body["error"]["type"], "permission_error");
    }

    /// 请求 Reject：超时 / 崩溃映射 503 `server_error`。
    #[tokio::test]
    async fn request_reject_plugin_timeout_maps_to_503() {
        let (app, _dir, key) = app_with_key(&["wb-cn"]).await;
        let mw = TestChainMw::new(
            "mw-timeout",
            TestChainAction::RejectRequest {
                code: "err.plugin.timeout".into(),
                message: "中间件执行超时".into(),
            },
        );
        crate::middleware::set_chain(Arc::new(crate::middleware::MiddlewareChain::from_items(vec![
            mw,
        ])));
        let (status, body) = post(
            &app,
            Some(&key),
            r#"{"model":"wb-cn:model-a","messages":[]}"#,
        )
        .await;
        reset_chain();
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["error"]["code"], "err.plugin.timeout");
        assert_eq!(body["error"]["type"], "server_error");
    }

    /// 响应钩子改写体：改写必须回写并随响应发给客户端。
    #[tokio::test]
    async fn response_middleware_rewrite_is_flushed_to_client() {
        let record = record_with_binding(
            &["wb-cn"],
            None,
            vec!["wb-cn:model-a".into()],
        );
        let (_dir, actor) = fallback_actor(&record).await;
        let config = UnifiedGatewayConfig::default();
        let (spec, bare) = match guard_namespace(&config, &record, "wb-cn:model-a") {
            Ok(pair) => pair,
            Err(error) => panic!("主模型命名空间应通过把关：{}", error.message),
        };
        let raw = serde_json::to_string(&json!({"model": "wb-cn:model-a", "messages": []}))
            .unwrap();
        let mw = TestChainMw::new(
            "mw-mask",
            TestChainAction::RewriteResponse {
                key: "masked".into(),
                value: json!(true),
            },
        );
        crate::middleware::set_chain(Arc::new(crate::middleware::MiddlewareChain::from_items(vec![
            mw,
        ])));
        let plan = plan_models(&record.models, &record.model_plan);
        let mock = MockUpstream::new(vec![StatusCode::OK]);
        let response = dispatch_with_fallback(
            &plan,
            &config,
            &record,
            spec,
            bare,
            &HeaderMap::new(),
            LlmEndpoint::Chat,
            &raw,
            false,
            &actor,
            &mock,
        )
        .await;
        reset_chain();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let json: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["masked"], json!(true), "响应改写必须回写客户端");
    }

    /// 响应 Reject：fail-closed，原响应不得回发，返回映射后的错误信封。
    #[tokio::test]
    async fn response_reject_fails_closed_and_drops_original() {
        let record = record_with_binding(
            &["wb-cn"],
            None,
            vec!["wb-cn:model-a".into()],
        );
        let (_dir, actor) = fallback_actor(&record).await;
        let config = UnifiedGatewayConfig::default();
        let (spec, bare) = match guard_namespace(&config, &record, "wb-cn:model-a") {
            Ok(pair) => pair,
            Err(error) => panic!("主模型命名空间应通过把关：{}", error.message),
        };
        let raw = serde_json::to_string(&json!({"model": "wb-cn:model-a", "messages": []}))
            .unwrap();
        let mw = TestChainMw::new(
            "mw-block",
            TestChainAction::RejectResponse {
                code: "err.privacy.blocked".into(),
                message: "响应命中敏感词".into(),
            },
        );
        crate::middleware::set_chain(Arc::new(crate::middleware::MiddlewareChain::from_items(vec![
            mw,
        ])));
        let plan = plan_models(&record.models, &record.model_plan);
        let mock = MockUpstream::new(vec![StatusCode::OK]);
        let response = dispatch_with_fallback(
            &plan,
            &config,
            &record,
            spec,
            bare,
            &HeaderMap::new(),
            LlmEndpoint::Chat,
            &raw,
            false,
            &actor,
            &mock,
        )
        .await;
        reset_chain();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert!(text.contains("err.privacy.blocked"), "错误信封必须带机器码");
        assert!(!text.contains("\"ok\":true"), "原响应体不得回发客户端");
    }

    /// 请求链审计同时落进 `route_decisions.middleware` 与 `plugin_audit.jsonl`。
    #[tokio::test]
    async fn request_middleware_audit_lands_in_decision_row_and_host_audit() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-mw-audit-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _guard = crate::test_env::HomeEnvGuard::set(dir.clone());
        let record = record_authorized(&["wb-cn"]);
        let records = vec![MiddlewareRecord {
            id: "mw-block".into(),
            hook: "on_request".into(),
            ms: 3,
            fields: vec!["model".into()],
        }];

        // 决策台账行：middleware 数组带中间件记录。
        record_unified_selection(&record, "wb-cn:model-a", &records);
        let rows = crate::route_recording::read_recent(&dir, "unified", 10);
        let row = rows.last().expect("决策台账应有一行");
        assert_eq!(row.middleware[0].id, "mw-block");
        assert_eq!(row.middleware[0].hook, "on_request");
        assert_eq!(row.middleware[0].fields, vec!["model"]);

        // host 台账：请求链审计追加到 plugin_audit.jsonl（invoke/deny 事件）。
        crate::middleware::audit::persist_host_audit(&[
            crate::middleware::MiddlewareAuditRecord {
                id: "mw-block".into(),
                hook: crate::middleware::Hook::OnRequest,
                ms: 3,
                fields: vec!["model".into()],
                status: crate::middleware::MiddlewareAuditStatus::Rejected {
                    code: "err.privacy.blocked".into(),
                },
            },
        ]);
        let audit_path = buddy_switch_core::modules::config::store_dir()
            .join(crate::middleware::audit::AUDIT_FILE_NAME);
        let raw = std::fs::read_to_string(audit_path).expect("host 审计台账应落盘");
        assert!(raw.contains("mw-block"));
        assert!(raw.contains("deny"));
        assert!(raw.contains("err.privacy.blocked"));
    }

    /// 503 可重试失败 ⇒ 回落一次到 `models[1]`，总出站 2 次，台账含回落事件。
    #[tokio::test]
    async fn fallback_to_backup_once_on_retryable_503() {
        let record = record_with_binding(
            &["wb-cn"],
            None,
            vec!["wb-cn:model-a".into(), "wb-cn:model-b".into()],
        );
        let (status, attempts, fallback) = run_fallback_case(
            &record,
            "wb-cn:model-a",
            vec![StatusCode::SERVICE_UNAVAILABLE, StatusCode::OK],
        )
        .await;

        assert_eq!(attempts.len(), 2, "主 503 + 备份成功 ⇒ 恰好两次出站");
        assert_eq!(attempts[0].model, "wb-cn:model-a");
        assert_eq!(attempts[1].model, "model-b");
        assert_eq!(status, StatusCode::OK);

        let fb = fallback.expect("应写入回落台账");
        assert_eq!(fb.from.as_deref(), Some("wb-cn:model-a"));
        assert_eq!(fb.to, "model-b");
        assert_eq!(fb.reason, "status_503");
    }

    /// 备份再失败 ⇒ 返回错误，**不再第三跳**（计数器证明只发了两次）。
    #[tokio::test]
    async fn backup_failure_does_not_trigger_a_third_attempt() {
        let record = record_with_binding(
            &["wb-cn"],
            None,
            vec!["wb-cn:model-a".into(), "wb-cn:model-b".into()],
        );
        let (status, attempts, fallback) = run_fallback_case(
            &record,
            "wb-cn:model-a",
            vec![
                StatusCode::SERVICE_UNAVAILABLE,
                StatusCode::INTERNAL_SERVER_ERROR,
            ],
        )
        .await;

        assert_eq!(attempts.len(), 2, "备份 500 后不得第三次出站");
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        let fb = fallback.expect("回落事件仍应入账");
        assert_eq!(fb.from.as_deref(), Some("wb-cn:model-a"));
        assert_eq!(fb.to, "model-b");
        assert_eq!(fb.reason, "status_503");
    }

    /// 可重试白名单（429/500/502/503/504）都触发一次回落；非可重试（400/401/403/404）不回落。
    #[tokio::test]
    async fn retryable_codes_fallback_once_but_request_errors_do_not() {
        for code in [429, 500, 502, 503, 504] {
            let record = record_with_binding(
                &["wb-cn"],
                None,
                vec!["wb-cn:model-a".into(), "wb-cn:model-b".into()],
            );
            let (status, attempts, fallback) = run_fallback_case(
                &record,
                "wb-cn:model-a",
                vec![StatusCode::from_u16(code).unwrap(), StatusCode::OK],
            )
            .await;
            assert_eq!(attempts.len(), 2, "可重试 {code} 应回落一次");
            assert_eq!(status, StatusCode::OK);
            let fb = fallback.expect("可重试 {code} 应入账");
            assert_eq!(fb.reason, format!("status_{code}"));
        }

        for code in [400, 401, 403, 404] {
            let record = record_with_binding(
                &["wb-cn"],
                None,
                vec!["wb-cn:model-a".into(), "wb-cn:model-b".into()],
            );
            let (status, attempts, fallback) = run_fallback_case(
                &record,
                "wb-cn:model-a",
                vec![StatusCode::from_u16(code).unwrap()],
            )
            .await;
            assert_eq!(attempts.len(), 1, "请求/鉴权错误 {code} 不得回落");
            assert_eq!(status, StatusCode::from_u16(code).unwrap());
            assert!(fallback.is_none(), "非可重试 {code} 不应写回落台账");
        }
    }

    /// `model_plan == "backup"` 首选 `models[1]`，即使失败也**不二次回落**。
    #[tokio::test]
    async fn backup_plan_does_not_secondarily_fallback() {
        let record = record_with_binding(
            &["wb-cn"],
            Some("backup"),
            vec!["wb-cn:model-a".into(), "wb-cn:model-b".into()],
        );
        let (status, attempts, fallback) = run_fallback_case(
            &record,
            "wb-cn:model-b",
            vec![StatusCode::SERVICE_UNAVAILABLE],
        )
        .await;

        assert_eq!(attempts.len(), 1, "backup 方案不得二次回落");
        assert_eq!(attempts[0].model, "wb-cn:model-b");
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(fallback.is_none(), "backup 方案无回落事件");
    }

    /// 无备用模型（清单仅一条）⇒ 主模型失败只尝试一次，不写回落台账。
    #[tokio::test]
    async fn no_backup_list_only_attempts_primary_once() {
        let record = record_with_binding(&["wb-cn"], None, vec!["wb-cn:model-a".into()]);
        let (status, attempts, fallback) = run_fallback_case(
            &record,
            "wb-cn:model-a",
            vec![StatusCode::SERVICE_UNAVAILABLE],
        )
        .await;

        assert_eq!(attempts.len(), 1, "无备份清单不得回落");
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(fallback.is_none());
    }
}
