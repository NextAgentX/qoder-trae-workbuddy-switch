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
use buddy_switch_core::modules::gateway_namespace::{self, RelayTarget};
use buddy_switch_core::modules::gateway_sources::{self, SourceKind, SourceRef, SourceSpec};
use buddy_switch_core::modules::providers::{self, ProviderRuntime};
use buddy_switch_core::modules::route_decision::{MiddlewareRecord, ModelFallback};

use super::apikey::UnifiedApiKeyRecord;
use super::config::{known_ids, UnifiedGatewayConfig};
use super::state::UnifiedGatewayState;
use crate::disabled_models::is_disabled;
use crate::model_binding::{model_allowed_extended, resolve_model_alias};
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
            "namespaces": config.enabled_namespaces().iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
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
    let available: Vec<String> = config
        .enabled_namespaces()
        .iter()
        .filter(|spec| record.authorizes(&spec.id))
        .map(|spec| spec.id.clone())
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
    let specs: Vec<SourceSpec> = config
        .usable_namespaces()
        .into_iter()
        .filter(|spec| record.authorizes(&spec.id))
        .collect();
    // 监听端口**不触发重识别**（`refresh = false`）：它给客户端用，不该由一次拉清单
    // 触发上游探测。「重新识别」只在管理面（`models_preview(true)`）。
    let mut entries = collect_namespace_models(&specs, false).await;
    // D3/P5：按该 Key 的 `models` + `model_patterns` 过滤模型（都空 = 不限）；裸名匹配口径与请求侧一致。
    filter_entries_by_binding(&mut entries, &record.models, &record.model_patterns);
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

    /// 入站协议（driver 层口径）。
    fn inbound(self) -> crate::sources::InboundProtocol {
        match self {
            Self::Chat => crate::sources::InboundProtocol::Chat,
            Self::Messages => crate::sources::InboundProtocol::Messages,
            Self::Responses => crate::sources::InboundProtocol::Responses,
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
    if let Some(error) = reject_read_only(&record) {
        return error;
    }
    let config = state.config_snapshot().await;

    // ① 取模型名（解析失败 / 缺字段 ⇒ 与两条既有网关同款的 400，别让它走进中继）
    let raw = String::from_utf8_lossy(&body).to_string();
    let requested = match requested_model_of(&raw) {
        Ok(model) => model,
        Err(error) => return endpoint_error(endpoint, error),
    };

    // ② 命名空间把关 + P5 虚拟来源（group/auto）/ 别名 / 显式降级链解析
    let resolved = match resolve_route_target(&config, &record, &requested) {
        Ok(resolved) => resolved,
        Err(error) => return endpoint_error(endpoint, error),
    };
    let spec = resolved.spec.clone();
    let bare = resolved.bare.clone();
    let mut extra_fallbacks = resolved.fallbacks;

    // ②' D3/P5：模型清单 / 模式化授权把关 —— 精确清单与 `model_patterns` 取并集；都空 = 不限。
    if !model_allowed_extended(&record.models, &record.model_patterns, &spec.id, &bare) {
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
            namespace: Some(effective_spec.id.clone()),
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
                match resolve_route_target(&config, &record, &rewritten_model) {
                    Ok(rewritten) => {
                        if !model_allowed_extended(
                            &record.models,
                            &record.model_patterns,
                            &rewritten.spec.id,
                            &rewritten.bare,
                        ) {
                            return endpoint_error(
                                endpoint,
                                HttpError {
                                    status: StatusCode::FORBIDDEN,
                                    kind: "permission_error",
                                    code: "model_not_allowed".to_string(),
                                    message: format!(
                                        "模型 `{}` 不在该 API Key 允许的清单内。",
                                        rewritten.bare
                                    ),
                                },
                            );
                        }
                        effective_spec = rewritten.spec;
                        effective_bare = rewritten.bare;
                        extra_fallbacks = rewritten.fallbacks;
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
        .with_client(record.client.clone())
        .with_budget_windows(record.budget_windows.clone())
        .with_routing(record.routing.clone())
        .with_source(
            Some(effective_spec.id.clone()),
            Some(crate::sources::source_kind_str(effective_spec.kind)),
        )
        // 低 8：trace id 与中间件审计随 actor 带进 driver 完成点的单条决策记录。
        .with_request_context(trace_id_from_headers(&headers), middleware_records.clone()),
    );

    // ④ D3：按绑定清单解析主备模型并执行「主模型先试一次 → 可重试失败仅回落一次」。
    //    `models[0]`=主、`models[1]`=备；`model_plan=="backup"` 首选 `models[1]` 且不再二次回落；
    //    空清单 / null / default 保持现状。出站接缝见 [`dispatch_with_fallback`]。
    // 低 8：Driver 源（外部 / 上游 / 供应商）的决策记录归并到 driver 完成点（由 driver 写一次，
    // 带 actor 上的 trace/middleware/fallback）；平台源仍在此写统一作用域审计。
    if matches!(effective_spec.kind, SourceKind::Platform) {
        record_unified_selection(&record, &effective_bare, &middleware_records);
    }

    let plan = plan_models(&record.models, &record.model_plan);
    dispatch_with_fallback(
        &plan,
        &state,
        &config,
        &record,
        &effective_spec,
        &effective_bare,
        &extra_fallbacks,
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

/// B5：候选链去重（来源 + 模型）并按熔断器过滤 Open 来源；全部 Open 时 fail-open 返回原链。
fn effective_targets(
    targets: Vec<(SourceSpec, String)>,
    breaker: &crate::circuit_breaker::CircuitBreakerConfig,
) -> Vec<(SourceSpec, String)> {
    let mut seen: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
    let deduped: Vec<(SourceSpec, String)> = targets
        .into_iter()
        .filter(|(spec, bare)| seen.insert((spec.id.clone(), bare.clone())))
        .collect();
    let now = crate::circuit_breaker::now_ms();
    let allowed: Vec<(SourceSpec, String)> = deduped
        .iter()
        .filter(|(spec, _)| crate::circuit_breaker::allow(&spec.id, now, breaker))
        .cloned()
        .collect();
    if allowed.is_empty() {
        deduped
    } else {
        allowed
    }
}

/// B5：把一次出站结果喂给熔断器（2xx = 成功；可重试状态 = 失败；其余忽略）。
fn record_breaker_outcome(
    source_id: &str,
    status: StatusCode,
    config: &crate::circuit_breaker::CircuitBreakerConfig,
) {
    if status.is_success() {
        crate::circuit_breaker::record_success(source_id, config);
    } else if retryable_status(status) {
        crate::circuit_breaker::record_failure(
            source_id,
            crate::circuit_breaker::now_ms(),
            config,
        );
    }
}

/// 回落原因标签：HTTP 状态 ⇒ `status_<code>`。
fn fallback_reason(status: StatusCode) -> String {
    format!("status_{}", status.as_u16())
}

/// D3：判定首次响应是否触发一次回落 —— 有备用模型且状态可重试。
/// 回落只发生一次（外层无循环），故总尝试 ≤ 2。
#[cfg(test)]
fn should_fallback(plan: &PlanModels, first_status: StatusCode) -> bool {
    plan.backup.is_some() && retryable_status(first_status)
}

/// D3：单次上游出站的可注入缝。
///
/// 生产实现 [`RealUpstream`] 走 [`dispatch_one`]；测试注入计数器 mock，用来证明
/// 「主模型先试一次、可重试失败仅回落一次、总出站 ≤ 2、不第三跳」。
trait UpstreamSender: Send + Sync {
    /// 把一次（已改写模型的）请求发到目标中继，返回上游响应。
    #[allow(clippy::too_many_arguments)]
    fn send<'a>(
        &'a self,
        state: &'a UnifiedGatewayState,
        config: &'a UnifiedGatewayConfig,
        spec: &'a SourceSpec,
        body: Bytes,
        headers: &'a HeaderMap,
        endpoint: LlmEndpoint,
        bare: &'a str,
        gated: bool,
        actor: &'a std::sync::Arc<crate::apikey::KeyActor>,
    ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>>;
}

/// 生产出站：复用既有单次请求路径（不叠账号轮换循环）。
struct RealUpstream;

impl UpstreamSender for RealUpstream {
    fn send<'a>(
        &'a self,
        state: &'a UnifiedGatewayState,
        config: &'a UnifiedGatewayConfig,
        spec: &'a SourceSpec,
        body: Bytes,
        headers: &'a HeaderMap,
        endpoint: LlmEndpoint,
        bare: &'a str,
        gated: bool,
        actor: &'a std::sync::Arc<crate::apikey::KeyActor>,
    ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>> {
        Box::pin(dispatch_one(
            state, config, headers, endpoint, spec, body, bare, gated, actor,
        ))
    }
}

/// D3：主模型先试一次；可重试失败且有备用模型时，**仅回落一次**到备用模型（总尝试 ≤ 2）。
///
/// - 回落只走这一条分支，外层无循环 ⇒ 不会无限重试，也不与账号轮换叠加；
/// - `model_plan == "backup"` 由 [`plan_models`] 把 `backup` 置 `None`，故不再二次回落；
/// - 回落事件经 [`record_model_fallback`] best-effort 写进 unified 作用域决策台账。
#[allow(clippy::too_many_arguments)]
async fn dispatch_with_fallback<S: UpstreamSender>(
    plan: &PlanModels,
    state: &UnifiedGatewayState,
    config: &UnifiedGatewayConfig,
    record: &UnifiedApiKeyRecord,
    primary_spec: &SourceSpec,
    primary_bare: &str,
    extra_fallbacks: &[(SourceSpec, String)],
    headers: &HeaderMap,
    endpoint: LlmEndpoint,
    raw: &str,
    body_touched: bool,
    actor: &std::sync::Arc<crate::apikey::KeyActor>,
    send: &S,
) -> Response {
    let planned_first = plan.primary.as_deref().unwrap_or(primary_bare);
    // 候选链：主目标 → 模型主备（仅一次）→ 显式跨来源 / group / auto 备用链（按顺序，首字节前换）。
    let mut targets: Vec<(SourceSpec, String)> =
        vec![(primary_spec.clone(), planned_first.to_string())];
    if let Some(backup_model) = plan.backup.as_ref() {
        if let Ok((backup_spec, backup_bare)) =
            guard_namespace(config, record, backup_model.as_str())
        {
            targets.push((backup_spec, backup_bare.to_string()));
        }
    }
    targets.extend(extra_fallbacks.iter().cloned());

    // B5：候选链去重 + 熔断过滤（全部熔断时 fail-open 保留原链）。
    let targets = effective_targets(targets, &config.circuit_breaker);

    // 统一并发 / 预算闸只在这里执行一次（不再在每个 driver 分支重复执行）：
    // 只要链上有一跳是 Driver 源（External / Upstream / Provider），整条请求就占一次槽、记一次请求数；
    // `GatePermit` 持有到本函数返回（含所有回落尝试）后 drop 自动归还。
    let needs_gate = targets.iter().any(|(spec, _)| !matches!(spec.kind, SourceKind::Platform));
    let _gate_permit = if needs_gate {
        match crate::sources::gate_before_request(actor, state) {
            Ok(permit) => Some(permit),
            Err(rejected) => {
                return endpoint_error(
                    endpoint,
                    HttpError {
                        status: rejected.status,
                        kind: rejected.kind,
                        code: rejected.code.to_string(),
                        message: rejected.message,
                    },
                );
            }
        }
    } else {
        None
    };

    // B5：熔断过滤已由 `effective_targets` 完成；全部熔断时 fail-open 仍按原链尝试，
    // 避免一个陈旧的熔断状态让网关整体不可用。
    let breaker = &config.circuit_breaker;
    let effective = targets;
    let first_spec = &effective[0].0;
    let first_bare = effective[0].1.clone();

    // 中间件改写过 body：保留改写后的模型 / 字段，不再强制回写到 plan 主模型；
    // 未触达（含空链）维持旧行为：按 plan 主模型规范 body。
    let first_body = if body_touched {
        Bytes::from(raw.to_string())
    } else {
        Bytes::from(crate::model_route::rewrite_body_model(raw, &first_bare))
    };
    // request.pass_errors：主来源 Provider 要求错误透传时，其错误响应（非 2xx）
    // 不再尝试降级链 / 组内下一个成员，直接把该响应返回调用方。
    // 熔断跳过主来源时，透传语义只属于主来源，不得套到备用来源上。
    let primary_passthrough_errors =
        first_spec.id == primary_spec.id && primary_passthrough_errors(primary_spec);
    let mut response = send
        .send(
            state,
            config,
            first_spec,
            first_body,
            headers,
            endpoint,
            &first_bare,
            needs_gate,
            actor,
        )
        .await;
    record_breaker_outcome(&first_spec.id, response.status(), breaker);
    let mut fallback: Option<ModelFallback> = None;

    for (backup_spec, backup_bare) in effective.iter().skip(1) {
        // pass_errors：主来源错误响应直接透传，不进入降级链。
        if primary_passthrough_errors && !response.status().is_success() {
            break;
        }
        if !retryable_status(response.status()) {
            break;
        }
        // 回落可能跨命名空间（A 源主模型 → B 源备用模型）：日志 / 配额归因要换成备用来源，
        // 不能继续沿用主来源的 namespace / sourceKind。
        let backup_actor = if backup_spec.id != first_spec.id
            || backup_spec.kind != first_spec.kind
        {
            std::sync::Arc::new((**actor).clone().with_source(
                Some(backup_spec.id.clone()),
                Some(crate::sources::source_kind_str(backup_spec.kind)),
            ))
        } else {
            actor.clone()
        };
        let backup_body = if body_touched {
            Bytes::from(raw.to_string())
        } else {
            Bytes::from(crate::model_route::rewrite_body_model(raw, backup_bare))
        };
        fallback = Some(ModelFallback {
            from: Some(first_bare.clone()),
            to: backup_bare.clone(),
            reason: fallback_reason(response.status()),
        });
        response = send
            .send(
                state,
                config,
                backup_spec,
                backup_body,
                headers,
                endpoint,
                backup_bare.as_str(),
                needs_gate,
                &backup_actor,
            )
            .await;
        record_breaker_outcome(&backup_spec.id, response.status(), breaker);
    }

    if let Some(fb) = fallback.clone() {
        actor.set_model_fallback(Some(fb.clone()));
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

/// §5.5：统一入口 driver（外部 / 上游 / 供应商）逐请求日志上下文。
///
/// 写入 WB 日志环（`get_unified_gateway_logs` 的聚合来源之一），带 `keyScope=unified` +
/// `namespace` + `sourceKind` + `account`；平台来源的这几项由各产品线中继从 `KeyActor` 透传。
///
/// 观测时机：非流式在读完响应体后解析 `usage` 再落日志；流式在 SSE 结束时从尾部解析
/// usage 帧再落日志（与产品线中继同口径），避免「拿到响应头就记 0 token」。
/// 非流式响应体 → 统一 usage 口径（JSON 解析失败 / 无 usage ⇒ 全 0）。
fn source_usage_from_response_bytes(bytes: &[u8]) -> crate::sources::UsageTokens {
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .as_ref()
        .and_then(crate::sources::usage_from_json)
        .unwrap_or_default()
}

/// 低 8：调用方 trace id（`x-trace-id` 优先，其次 `x-request-id`）。
fn trace_id_from_headers(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-trace-id")
        .or_else(|| headers.get("x-request-id"))
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// 低 8：从 driver 响应内部头取出尝试摘要与选择原因（取后即删，不泄漏给客户端）。
fn take_decision_headers(
    headers: &mut HeaderMap,
    fallback_member: &str,
    fallback_reason: &str,
) -> (Vec<Value>, Option<String>) {
    let attempts = headers
        .remove(crate::sources::INTERNAL_ATTEMPTS_HEADER)
        .and_then(|value| value.to_str().ok().map(str::to_string))
        .and_then(|text| serde_json::from_str::<Vec<Value>>(&text).ok())
        .filter(|list| !list.is_empty())
        .unwrap_or_else(|| {
            vec![json!({
                "member": fallback_member,
                "reason": fallback_reason,
                "chosen": true,
            })]
        });
    let selection_reason = headers
        .remove(crate::sources::INTERNAL_SELECTION_REASON_HEADER)
        .and_then(|value| value.to_str().ok().map(str::to_string))
        .or_else(|| Some(fallback_reason.to_string()));
    (attempts, selection_reason)
}

#[derive(Clone)]
struct SourceLogContext {
    spec_id: String,
    source_kind: &'static str,
    endpoint: &'static str,
    label: &'static str,
    model: String,
    stream: bool,
    started: std::time::Instant,
    key_id: String,
    key_scope: &'static str,
    account: String,
    status: u16,
    error: Option<String>,
    /// 低 8：driver 完成点回填摘要（尝试列表 / 选择原因 / trace id）。
    attempts: Vec<Value>,
    selection_reason: Option<String>,
    trace_id: Option<String>,
    /// 请求体字节数（未读到 / 失败路径记 0）。
    request_bytes: u64,
    /// 响应体字节数（流式累计；未读到 / 失败路径记 0）。
    response_bytes: u64,
    /// SSE 事件条数（`data:` 帧计数；非流式记 0）。
    sse_events: u64,
    /// 流式分块数（收到的 chunk 条数；非流式记 0）。
    stream_chunks: u64,
    /// C4：会话标识（仅 `log_session_id` 开启且请求带会话头 / body 字段时）。
    session_id: Option<String>,
    /// 出站阶段耗时（driver 挂在响应扩展上；缺失 = 未采集，不写 0 冒充）。
    timing: Option<crate::timing::UpstreamTiming>,
    /// 请求进入统一入口 → 收到上游响应头的耗时（毫秒）。
    head_ms: Option<f64>,
}

impl SourceLogContext {
    fn new(
        spec: &SourceSpec,
        endpoint: LlmEndpoint,
        label: &'static str,
        model: &str,
        stream: bool,
        started: std::time::Instant,
        actor: &crate::apikey::KeyActor,
        session_id: Option<String>,
    ) -> Self {
        Self {
            timing: None,
            head_ms: None,
            spec_id: spec.id.clone(),
            source_kind: crate::sources::source_kind_str(spec.kind),
            endpoint: endpoint.path(),
            label,
            model: model.to_string(),
            stream,
            started,
            key_id: actor.key_id.clone(),
            key_scope: actor.scope,
            account: String::new(),
            status: 0,
            error: None,
            attempts: Vec::new(),
            selection_reason: None,
            trace_id: None,
            request_bytes: 0,
            response_bytes: 0,
            sse_events: 0,
            stream_chunks: 0,
            session_id,
        }
    }

    /// 回填请求体字节数（未读到 / 失败路径保持 0）。
    fn with_request_bytes(mut self, request_bytes: u64) -> Self {
        self.request_bytes = request_bytes;
        self
    }

    fn with_decision(
        mut self,
        attempts: Vec<Value>,
        selection_reason: Option<String>,
        trace_id: Option<String>,
    ) -> Self {
        self.attempts = attempts;
        self.selection_reason = selection_reason;
        self.trace_id = trace_id;
        self
    }

    fn with_outcome(mut self, account: impl Into<String>, status: u16, error: Option<String>) -> Self {
        self.account = account.into();
        self.status = status;
        self.error = error;
        self
    }

    fn to_meta(&self, usage: crate::sources::UsageTokens, elapsed_ms: i64) -> crate::logging::RequestMeta {
        crate::logging::RequestMeta {
            endpoint: self.endpoint,
            method: "POST",
            region: buddy_switch_core::modules::region::Region::Cn,
            account: self.account.clone(),
            account_uid: self.account.clone(),
            key_id: Some(self.key_id.clone()),
            key_scope: Some(self.key_scope),
            namespace: Some(self.spec_id.clone()),
            source_kind: Some(self.source_kind),
            model: self.model.clone(),
            status: self.status,
            latency_ms: elapsed_ms,
            total_ms: elapsed_ms,
            prompt_tokens: usage.input,
            completion_tokens: usage.output,
            cached_tokens: (usage.cached > 0).then_some(usage.cached),
            credit: 0.0,
            stream: self.stream,
            error: self.error.clone(),
            attempts: self.attempts.clone(),
            selection_reason: self.selection_reason.clone(),
            trace_id: self.trace_id.clone(),
            request_bytes: self.request_bytes,
            response_bytes: self.response_bytes,
            sse_events: self.sse_events,
            stream_chunks: self.stream_chunks,
            socket_write_bytes: None,
            socket_write_scope: None,
        }
    }

    fn record_now(&self, usage: crate::sources::UsageTokens) {
        let elapsed = self.started.elapsed().as_millis() as i64;
        let wb = <crate::WbGateway as crate::GatewayProduct>::shared_state();
        let mut entry = self.to_meta(usage, elapsed).to_value();
        // C4：会话标识只在隐私开关开启时由 `dispatch_one` 传入；不记正文。
        crate::logging::attach_session_id(&mut entry, self.session_id.as_deref());
        // 出站耗时拆解（仅上游账本 / API Key 供应商两条来源会挂扩展；其余不写键）。
        if let (Some(timing), Some(head_ms)) = (self.timing.as_ref(), self.head_ms) {
            entry["timing"] =
                crate::timing::log_value(timing, head_ms, self.started.elapsed().as_secs_f64() * 1000.0);
        }
        wb.log.record(entry);
    }


    /// 观测一次 driver 响应：非流式读完整包解析 usage；流式包装 body 在结束时解析。
    async fn observe(mut self, mut response: Response) -> Response {
        // 收到响应头的时刻 = TTFB 口径；阶段耗时扩展由 driver 挂上，取出后不再透传。
        self.head_ms = Some(self.started.elapsed().as_secs_f64() * 1000.0);
        self.timing = crate::timing::take(&mut response);
        let status = response.status();
        self.status = status.as_u16();
        if !status.is_success() && self.error.is_none() {
            self.error = Some(format!("{}返回 HTTP {}", self.label, self.status));
        }
        let (parts, body) = response.into_parts();
        let is_sse = self.stream
            && parts
                .headers
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .map(|value| value.contains("text/event-stream"))
                .unwrap_or(false);
        if !is_sse {
            let bytes = match axum::body::to_bytes(body, 32 * 1024 * 1024).await {
                Ok(bytes) => bytes,
                Err(error) => {
                    let mut ctx = self;
                    ctx.status = StatusCode::BAD_GATEWAY.as_u16();
                    ctx.error = Some(format!("读取响应体失败：{error}"));
                    ctx.record_now(crate::sources::UsageTokens::default());
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(json!({"error":{"message":"读取上游响应体失败","type":"api_error"}})),
                    )
                        .into_response();
                }
            };
            let usage = source_usage_from_response_bytes(&bytes);
            self.response_bytes = bytes.len() as u64;
            self.record_now(usage);
            return Response::from_parts(parts, Body::from(bytes));
        }

        let ctx = self;
        let stream_ctx = ctx.clone();
        let stream_stats = std::sync::Arc::new(crate::logging::SharedStreamStats::default());
        let stream = async_stream::stream! {
            let mut body = body.into_data_stream();
            let mut tail = String::new();
            while let Some(item) = body.next().await {
                match item {
                    Ok(chunk) => {
                        // 响应字节 / chunk 数 / SSE 事件按行缓冲解析累计（跨 chunk 拼行）。
                        stream_stats.push_chunk(&chunk);
                        tail.push_str(&String::from_utf8_lossy(&chunk));
                        if tail.len() > 128 * 1024 {
                            let keep = tail.len() - 64 * 1024;
                            tail.drain(..keep);
                        }
                        yield Ok::<Bytes, axum::Error>(chunk);
                    }
                    Err(error) => {
                        let (response_bytes, sse_events, stream_chunks) =
                            stream_stats.snapshot();
                        let mut failed = stream_ctx.clone();
                        failed.response_bytes = response_bytes;
                        failed.sse_events = sse_events;
                        failed.stream_chunks = stream_chunks;
                        failed.error = Some(format!("读取响应流失败：{error}"));
                        failed.record_now(crate::sources::UsageTokens::default());
                        yield Err(error);
                        return;
                    }
                }
            }
            let usage = usage_breakdown_from_sse_tail(&tail)
                .map(|breakdown| crate::sources::UsageTokens {
                    input: breakdown.prompt,
                    output: breakdown.completion,
                    cached: breakdown.cached,
                })
                .unwrap_or_default();
            let (response_bytes, sse_events, stream_chunks) = stream_stats.snapshot();
            let mut finished = stream_ctx;
            finished.response_bytes = response_bytes;
            finished.sse_events = sse_events;
            finished.stream_chunks = stream_chunks;
            finished.record_now(usage);
        };
        Response::from_parts(parts, Body::from_stream(stream))
    }
}
fn request_is_stream(body: &Bytes) -> bool {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| value.get("stream").and_then(Value::as_bool))
        .unwrap_or(false)
}

/// 分派一次请求到目标中继 / driver（统一入口不复制选号 / 换号 / 流式实现）。
#[allow(clippy::too_many_arguments)]
async fn dispatch_one(
    state: &UnifiedGatewayState,
    config: &UnifiedGatewayConfig,
    headers: &HeaderMap,
    endpoint: LlmEndpoint,
    spec: &SourceSpec,
    rewritten: Bytes,
    bare: &str,
    gated: bool,
    actor: &std::sync::Arc<crate::apikey::KeyActor>,
) -> Response {
    let started = std::time::Instant::now();
    let stream = request_is_stream(&rewritten);
    // 请求体字节数（`rewritten` 随后被 move 进中继，先在此留快照）。
    let request_bytes = rewritten.len() as u64;
    // C4：会话标识只在隐私开关开启时解析（默认关；不记正文，仅用于按 session 聚合）。
    let log_session_id = if config.log_session_id {
        serde_json::from_slice::<Value>(&rewritten)
            .ok()
            .and_then(|body| crate::session_headers::session_key_of(&body, headers))
    } else {
        None
    };
    match spec.relay_target() {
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
            // 外部中继没有 `KeyActor` 记账钩子：请求数配额 + 预算闸在这里统一判；
            // token 配额仍由外部网关自己的请求日志统计（见 EXTERNAL-CREDITS）。
            let _permit = if gated {
                None
            } else {
                match crate::sources::gate_before_request(actor, state) {
                    Ok(permit) => Some(permit),
                    Err(rejected) => {
                        return endpoint_error(
                            endpoint,
                            HttpError {
                                status: rejected.status,
                                kind: rejected.kind,
                                code: rejected.code.to_string(),
                                message: rejected.message,
                            },
                        );
                    }
                }
            };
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
            let trace_id = trace_id_from_headers(headers);
            let response = forward_external(
                provider,
                endpoint,
                headers,
                rewritten,
                allowed,
                Some(actor.clone()),
                state,
                bare,
            )
            .await;
            let status = response.status().as_u16();
            // 下游本地网关通过可选响应头回传实际命中的账号 id；未回传时退回来源 id。
            let account = response
                .headers()
                .get(crate::external::ACCOUNT_RESPONSE_HEADER)
                .and_then(|value| value.to_str().ok())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| spec.id.clone());
            // 低 8：External 源在完成点写一条来源决策（带 trace/middleware）。
            crate::sources::record_source_decision(
                spec,
                bare,
                &[(account.clone(), "external")],
                (status < 400).then_some(account.as_str()),
                Some(actor),
            );
            let attempts = crate::sources::attempts_summary_json(
                &[(account.clone(), "external")],
                (status < 400).then_some(account.as_str()),
            );
            SourceLogContext::new(
                spec,
                endpoint,
                "外部平台",
                bare,
                stream,
                started,
                actor,
                log_session_id.clone(),
            )
                .with_request_bytes(request_bytes)
                .with_outcome(account, status, None)
                .with_decision(attempts, Some("external".to_string()), trace_id)
                .observe(response)
                .await
        }
        /* ★ 上游账本（P2）：多账号选号 + 冷却 + 三协议入站，唯一实现在 `sources::upstream`。 */
        RelayTarget::Upstream(_agent_id) => {
            let _permit = if gated {
                None
            } else {
                match crate::sources::gate_before_request(actor, state) {
                    Ok(permit) => Some(permit),
                    Err(rejected) => {
                        return endpoint_error(
                            endpoint,
                            HttpError {
                                status: rejected.status,
                                kind: rejected.kind,
                                code: rejected.code.to_string(),
                                message: rejected.message,
                            },
                        );
                    }
                }
            };
            let options = crate::sources::upstream::RelayOptions {
                fixed_account: None,
                account_whitelist: crate::sources::upstream_account_whitelist(actor),
                max_rotate: config.max_rotate.max(1),
                sticky_ttl_ms: config.sticky_ttl_ms,
            };
            match crate::sources::upstream::relay(
                state,
                spec,
                endpoint.inbound(),
                headers,
                rewritten,
                bare,
                actor,
                options,
            )
            .await
            {
                Ok(mut response) => {
                    let account = response
                        .headers_mut()
                        .remove(crate::sources::upstream::ACCOUNT_HEADER)
                        .and_then(|value| value.to_str().ok().map(str::to_string))
                        .unwrap_or_default();
                    let status = response.status().as_u16();
                    let (attempts, selection_reason) = take_decision_headers(
                        response.headers_mut(),
                        &account,
                        "upstream",
                    );
                    SourceLogContext::new(
                        spec,
                        endpoint,
                        "上游",
                        bare,
                        stream,
                        started,
                        actor,
                        log_session_id.clone(),
                    )
                        .with_request_bytes(request_bytes)
                        .with_outcome(account, status, None)
                        .with_decision(attempts, selection_reason, trace_id_from_headers(headers))
                        .observe(response)
                        .await
                }
                Err(error) => {
                    let account = error.account.clone().unwrap_or_default();
                    let attempts = vec![json!({
                        "member": account,
                        "reason": "upstream_error",
                        "chosen": false,
                    })];
                    let http = source_error_to_http(error);
                    let status = http.status.as_u16();
                    let message = http.message.clone();
                    SourceLogContext::new(
                        spec,
                        endpoint,
                        "上游",
                        bare,
                        stream,
                        started,
                        actor,
                        log_session_id.clone(),
                    )
                        .with_request_bytes(request_bytes)
                        .with_outcome(account, status, Some(message))
                        .with_decision(
                            attempts,
                            Some("upstream_error".to_string()),
                            trace_id_from_headers(headers),
                        )
                        .record_now(crate::sources::UsageTokens::default());
                    endpoint_error(endpoint, http)
                }
            }
        }
        /* ★ API Key 供应商（P3）：协议选择 / 映射 / 代理 / SSE / usage，唯一实现在 `sources::provider`。 */
        RelayTarget::Provider(_provider_id) => {
            let _permit = if gated {
                None
            } else {
                match crate::sources::gate_before_request(actor, state) {
                    Ok(permit) => Some(permit),
                    Err(rejected) => {
                        return endpoint_error(
                            endpoint,
                            HttpError {
                                status: rejected.status,
                                kind: rejected.kind,
                                code: rejected.code.to_string(),
                                message: rejected.message,
                            },
                        );
                    }
                }
            };
            match crate::sources::provider::relay(
                state,
                spec,
                endpoint.inbound(),
                headers,
                rewritten,
                bare,
                actor,
            )
            .await
            {
                Ok(mut response) => {
                    let status = response.status().as_u16();
                    let (attempts, selection_reason) = take_decision_headers(
                        response.headers_mut(),
                        &spec.id,
                        "single",
                    );
                    SourceLogContext::new(
                        spec,
                        endpoint,
                        "供应商",
                        bare,
                        stream,
                        started,
                        actor,
                        log_session_id.clone(),
                    )
                        .with_request_bytes(request_bytes)
                        .with_outcome(spec.id.clone(), status, None)
                        .with_decision(attempts, selection_reason, trace_id_from_headers(headers))
                        .observe(response)
                        .await
                }
                Err(error) => {
                    let account = error
                        .account
                        .clone()
                        .unwrap_or_else(|| spec.id.clone());
                    let attempts = vec![json!({
                        "member": account,
                        "reason": "single",
                        "chosen": false,
                    })];
                    let http = source_error_to_http(error);
                    let status = http.status.as_u16();
                    let message = http.message.clone();
                    SourceLogContext::new(
                        spec,
                        endpoint,
                        "供应商",
                        bare,
                        stream,
                        started,
                        actor,
                        log_session_id.clone(),
                    )
                        .with_request_bytes(request_bytes)
                        .with_outcome(account, status, Some(message))
                        .with_decision(
                            attempts,
                            Some("single".to_string()),
                            trace_id_from_headers(headers),
                        )
                        .record_now(crate::sources::UsageTokens::default());
                    endpoint_error(endpoint, http)
                }
            }
        }
    }
}

/// driver 错误 → 统一入口的错误体（按端点选信封形状由 `endpoint_error` 完成）。
fn source_error_to_http(error: crate::sources::SourceError) -> HttpError {
    let (status, kind, code, message) = crate::sources::normalize_source_error(
        error.status,
        error.kind,
        &error.code,
        &error.message,
    );
    HttpError {
        status,
        kind,
        code: if code == "dynamic" { error.code } else { code.to_string() },
        message,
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
#[allow(clippy::too_many_arguments)]
async fn forward_external(
    provider_id: &str,
    endpoint: LlmEndpoint,
    headers: &HeaderMap,
    body: Bytes,
    allowed_accounts: Option<String>,
    actor: Option<std::sync::Arc<crate::apikey::KeyActor>>,
    state: &UnifiedGatewayState,
    model: &str,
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
    // 上游响应头（request-id / cache-control 等）除逐跳与长度/编码头外原样回传；
    // body 已被本层重新封装（非流式读完 / 流式重包装），content-length 与 content-encoding 已不可信。
    let passthrough_headers: Vec<(HeaderName, HeaderValue)> = upstream
        .headers()
        .iter()
        .filter(|(name, _)| {
            !matches!(
                name.as_str(),
                "content-type"
                    | "content-length"
                    | "content-encoding"
                    | "transfer-encoding"
                    | "connection"
                    | "keep-alive"
                    | "upgrade"
                    | "trailer"
            )
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();

    /* 统一 Key 的 token 配额要和 WB / Trae / Qoder 同口径：
    非流式先取完 body 再回包（响应是 JSON；媒体生成不计 token，解析不到就不记）；
    流式边转发边扫描 `usage`，**不缓冲整条 SSE**，客户端看到的字节不变。
    记账走 bill_after_response：同时记 prompt/completion/cached token 与日/月 USD 预算。 */
    let mut response = if is_sse {
        let usage_actor = actor.clone();
        let usage_state = state.clone();
        let usage_model = model.to_string();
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
                if let Some(breakdown) = usage_breakdown_from_sse_tail(&tail) {
                    let usage = crate::sources::UsageTokens {
                        input: breakdown.prompt,
                        output: breakdown.completion,
                        cached: breakdown.cached,
                    };
                    crate::sources::bill_after_response(
                        key,
                        &usage_state,
                        &usage_model,
                        usage,
                        now,
                    );
                }
            }
        };
        Response::new(Body::from_stream(stream))
    } else {
        match upstream.bytes().await {
            Ok(bytes) => {
                if let Some(key) = actor.as_ref() {
                    let usage = source_usage_from_response_bytes(&bytes);
                    if usage.total() > 0 {
                        crate::sources::bill_after_response(
                            key,
                            state,
                            model,
                            usage,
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
    for (name, value) in passthrough_headers {
        response.headers_mut().insert(name, value);
    }
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, content_type);
    response
}

/// 从 OpenAI / Anthropic / Responses 三种响应里取 `usage.total_tokens`。
#[cfg(test)]
fn usage_total_from_json(bytes: &[u8]) -> Option<u64> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    usage_total_of(&value)
}

#[cfg(test)]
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

/// P5：解析后的路由目标（真实来源 + 裸模型 + 首字节前可切换的显式备用链）。
struct ResolvedRoute {
    spec: SourceSpec,
    bare: String,
    fallbacks: Vec<(SourceSpec, String)>,
}

/// P5 改名史：来源是否启用（当前 id 或任一旧 id 在 `config.namespaces` 里）。
fn source_enabled_with_aliases(config: &UnifiedGatewayConfig, source_id: &str) -> bool {
    if config.is_enabled(source_id) {
        return true;
    }
    gateway_sources::aliases_of(source_id)
        .iter()
        .any(|old| config.namespaces.iter().any(|entry| entry == old))
}

/// P5 改名史：Key 是否授权该来源（当前 id 或任一旧 id；`*` 仍最高优先）。
fn record_authorizes_with_aliases(record: &UnifiedApiKeyRecord, source_id: &str) -> bool {
    if record.authorizes(source_id) {
        return true;
    }
    gateway_sources::aliases_of(source_id)
        .iter()
        .any(|old| record.authorizes(old))
}

/// 取来源对应的供应商运行时（仅 Provider 来源返回 `Some`；台账读不到也返回 `None`）。
fn provider_runtime_of(spec: &SourceSpec) -> Option<ProviderRuntime> {
    match &spec.source {
        SourceRef::Provider { provider_id } => providers::runtime(provider_id),
        _ => None,
    }
}

/// 主来源的 `failover.*` 策略快照（只读；主来源不是 Provider ⇒ `None`）。
struct PrimaryFailover {
    /// `failover.fallback` 显式降级链（`{sourceId}/model` 或 `{sourceId}/*`）。
    fallback: Vec<String>,
    /// `failover.sink`：链尾追加模式（`{sourceId}/model` 或 `{sourceId}/*`）。
    sink: Option<String>,
    /// 主来源自身是否标记 `no_stand_in`。
    no_stand_in: bool,
}

fn primary_failover(spec: &SourceSpec) -> Option<PrimaryFailover> {
    let rt = provider_runtime_of(spec)?;
    let fo = rt.failover?;
    Some(PrimaryFailover {
        fallback: fo.fallback,
        sink: fo.sink,
        no_stand_in: fo.no_stand_in == Some(true),
    })
}

/// `failover.no_stand_in` 约束：候选是 Provider 且标记 `no_stand_in == Some(true)`，
/// 而主来源未标记（或主来源不是 Provider）⇒ 该候选不得作为替补，跳过；主来源也标记 ⇒ 允许。
fn candidate_stand_in_allowed(candidate: &SourceSpec, primary_no_stand_in: bool) -> bool {
    match &candidate.source {
        SourceRef::Provider { provider_id } => {
            if primary_no_stand_in {
                return true;
            }
            providers::runtime(provider_id)
                .and_then(|rt| rt.failover)
                .and_then(|fo| fo.no_stand_in)
                != Some(true)
        }
        _ => true,
    }
}

/// `failover.use_first`：`auto` / `group` 候选中标记 `use_first == Some(true)` 的 Provider
/// 稳定排到前面，其余候选保持原有相对顺序（`sort_by_key` 为稳定排序）。
fn sort_use_first(candidates: &mut [(SourceSpec, String)]) {
    candidates.sort_by_key(|(spec, _)| {
        !matches!(&spec.source, SourceRef::Provider { provider_id }
            if providers::runtime(provider_id)
                .and_then(|rt| rt.failover)
                .and_then(|fo| fo.use_first) == Some(true))
    });
}

/// `request.pass_errors`：主来源 Provider 记录 `pass_errors == Some(true)` 时，
/// 其错误响应（非 2xx）不再触发降级链 / 组内下一个成员。
fn primary_passthrough_errors(spec: &SourceSpec) -> bool {
    match &spec.source {
        SourceRef::Provider { provider_id } => providers::runtime(provider_id)
            .and_then(|rt| rt.request)
            .and_then(|r| r.pass_errors) == Some(true),
        _ => false,
    }
}

/// 把配置里的成员模式（`{sourceId}/{model}` 或 `{sourceId}/*`）解析成 `(spec, bare)`。
fn expand_source_pattern(
    config: &UnifiedGatewayConfig,
    record: &UnifiedApiKeyRecord,
    pattern: &str,
    requested_model: &str,
) -> Option<(SourceSpec, String)> {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return None;
    }
    let (source_id, bare) = match pattern.split_once('/') {
        Some((source_id, model)) => {
            let model = model.trim();
            if model == "*" {
                (source_id.trim(), requested_model.trim())
            } else {
                (source_id.trim(), model)
            }
        }
        None => (pattern, requested_model.trim()),
    };
    if source_id.is_empty() || bare.is_empty() {
        return None;
    }
    let spec = gateway_sources::resolve(source_id)?;
    if !source_enabled_with_aliases(config, &spec.id)
        || !record_authorizes_with_aliases(record, &spec.id)
    {
        return None;
    }
    if !model_allowed_extended(&record.models, &record.model_patterns, &spec.id, bare) {
        return None;
    }
    Some((spec, bare.to_string()))
}

/// P5：`group/<id>/<model>` 虚拟来源、`auto/<model>` 自动来源、别名与显式跨来源降级链的统一解析。
///
/// - 普通 `{sourceId}/{model}`：先按 Key 别名表改写，再走既有 `guard_namespace`；
/// - `group/<id>/<model>`：按配置 `groups[id]` 顺序展开成候选链（仅首字节前换）；
/// - `auto/<model>`：在已启用且该 Key 已授权的来源中按顺序自动选（首个可用为主，其余为备）；
/// - 主来源可带 `fallback_chains[sourceId]` 显式备用链；总链路最多 5 跳。
fn resolve_route_target(
    config: &UnifiedGatewayConfig,
    record: &UnifiedApiKeyRecord,
    requested: &str,
) -> Result<ResolvedRoute, HttpError> {
    let requested = resolve_model_alias(&record.model_aliases, requested);
    let requested = requested.trim();

    if let Some(rest) = requested.strip_prefix("group/") {
        let (group_id, requested_model) = match rest.split_once('/') {
            Some((gid, model)) => (gid.trim(), model.trim()),
            None => (rest.trim(), ""),
        };
        if !record.authorizes("group") && !record.authorizes(&format!("group/{group_id}")) {
            return Err(HttpError {
                status: StatusCode::FORBIDDEN,
                kind: "permission_error",
                code: "namespace_forbidden".to_string(),
                message: format!(
                    "该 API Key 未被授权使用虚拟来源 `group/{group_id}`（需授权 `group/{group_id}` 或通配 `*`）。"
                ),
            });
        }
        let Some(members) = config.groups.get(group_id) else {
            return Err(HttpError {
                status: StatusCode::BAD_REQUEST,
                kind: "invalid_request_error",
                code: "group_not_found".to_string(),
                message: format!("虚拟来源 `group/{group_id}` 未在配置中定义（groups）。"),
            });
        };
        let mut resolved: Vec<(SourceSpec, String)> = members
            .iter()
            .filter_map(|m| expand_source_pattern(config, record, m, requested_model))
            .collect();
        // failover.use_first：标记的 Provider 成员稳定排到前面（保持其余相对顺序）。
        sort_use_first(&mut resolved);
        if resolved.is_empty() {
            return Err(HttpError {
                status: StatusCode::FORBIDDEN,
                kind: "permission_error",
                code: "model_not_allowed".to_string(),
                message: format!(
                    "虚拟来源 `group/{group_id}` 没有该 Key 可用的成员（检查成员启用 / 授权 / 模型模式）。"
                ),
            });
        }
        let (spec, bare) = resolved.remove(0);
        // 主来源先定，其余组成员按主来源的 no_stand_in 约束过滤。
        let primary_no_stand_in = primary_failover(&spec)
            .map(|p| p.no_stand_in)
            .unwrap_or(false);
        let mut fallbacks: Vec<(SourceSpec, String)> = resolved
            .into_iter()
            .filter(|candidate| candidate_stand_in_allowed(&candidate.0, primary_no_stand_in))
            .collect();
        append_chain_fallbacks(config, record, &spec, &bare, &mut fallbacks);
        fallbacks.truncate(4);
        return Ok(ResolvedRoute {
            spec,
            bare,
            fallbacks,
        });
    }

    if let Some(bare) = requested.strip_prefix("auto/") {
        let bare = bare.trim();
        if bare.is_empty() {
            return Err(HttpError {
                status: StatusCode::BAD_REQUEST,
                kind: "invalid_request_error",
                code: "empty_model_name".to_string(),
                message: "`auto/<model>` 缺少模型名。".to_string(),
            });
        }
        let mut candidates: Vec<(SourceSpec, String)> = config
            .enabled_namespaces()
            .into_iter()
            .filter(|spec| record_authorizes_with_aliases(record, &spec.id))
            .filter(|spec| {
                model_allowed_extended(&record.models, &record.model_patterns, &spec.id, bare)
            })
            .map(|spec| (spec, bare.to_string()))
            .collect();
        // failover.use_first：标记的 Provider 稳定排到前面（保持其余相对顺序）。
        sort_use_first(&mut candidates);
        if candidates.is_empty() {
            return Err(HttpError {
                status: StatusCode::FORBIDDEN,
                kind: "permission_error",
                code: "model_not_allowed".to_string(),
                message: format!("`auto/{bare}` 找不到已启用且该 Key 可用的来源。"),
            });
        }
        let (spec, bare) = candidates.remove(0);
        // 主来源先定，其余候选按主来源的 no_stand_in 约束过滤。
        let primary_no_stand_in = primary_failover(&spec)
            .map(|p| p.no_stand_in)
            .unwrap_or(false);
        let mut fallbacks: Vec<(SourceSpec, String)> = candidates
            .into_iter()
            .filter(|candidate| candidate_stand_in_allowed(&candidate.0, primary_no_stand_in))
            .collect();
        append_chain_fallbacks(config, record, &spec, &bare, &mut fallbacks);
        fallbacks.truncate(4);
        return Ok(ResolvedRoute {
            spec,
            bare,
            fallbacks,
        });
    }

    let (spec, bare) = guard_namespace(config, record, requested)?;
    let bare = bare.to_string();
    let mut fallbacks = Vec::new();
    append_chain_fallbacks(config, record, &spec, &bare, &mut fallbacks);
    fallbacks.truncate(4);
    Ok(ResolvedRoute {
        spec,
        bare,
        fallbacks,
    })
}

/// 展开主来源的显式降级链（含 `failover.fallback` / `failover.sink` / 全局 `fallback_chains`）。
///
/// - `failover.fallback` 非空 ⇒ **替换** `config.fallback_chains[source_id]`（不是追加）；空 ⇒ 沿用全局链；
/// - `failover.sink` 非空 ⇒ 把其模式展开追加到链尾（去重）；
/// - 展开复用 [`expand_source_pattern`]（只保留启用 / 授权 / 模型放行的目标，去重）；
/// - 所有候选都受 `failover.no_stand_in` 约束（主来源标记时放行，否则跳过标记的替补 Provider）。
fn append_chain_fallbacks(
    config: &UnifiedGatewayConfig,
    record: &UnifiedApiKeyRecord,
    primary: &SourceSpec,
    bare: &str,
    out: &mut Vec<(SourceSpec, String)>,
) {
    let primary_policy = primary_failover(primary);
    let primary_no_stand_in = primary_policy
        .as_ref()
        .map(|p| p.no_stand_in)
        .unwrap_or(false);

    // failover.fallback 非空 ⇒ 用它替换全局链；空 ⇒ 沿用 config.fallback_chains[source_id]。
    let chain_entries: Vec<&String> = match &primary_policy {
        Some(policy) if !policy.fallback.is_empty() => policy.fallback.iter().collect(),
        _ => config
            .fallback_chains
            .get(&primary.id)
            .into_iter()
            .flatten()
            .collect(),
    };
    for entry in chain_entries {
        if let Some(target) = expand_source_pattern(config, record, entry, bare) {
            if !candidate_stand_in_allowed(&target.0, primary_no_stand_in) {
                continue;
            }
            if target.0.id == primary.id && target.1 == bare {
                continue;
            }
            if out
                .iter()
                .any(|(spec, model)| spec.id == target.0.id && *model == target.1)
            {
                continue;
            }
            out.push(target);
        }
    }

    // failover.sink：主 Provider 把 sink 模式展开追加到链尾（去重；同样受 no_stand_in 约束）。
    if let Some(policy) = &primary_policy {
        if let Some(pattern) = &policy.sink {
            if let Some(target) = expand_source_pattern(config, record, pattern, bare) {
                if candidate_stand_in_allowed(&target.0, primary_no_stand_in)
                    && !(target.0.id == primary.id && target.1 == bare)
                    && !out
                        .iter()
                        .any(|(spec, model)| spec.id == target.0.id && *model == target.1)
                {
                    out.push(target);
                }
            }
        }
    }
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
) -> Result<(SourceSpec, &'a str), HttpError> {
    let split = gateway_sources::split(requested);
    // 冲突让路的供应商：模型前缀命中它时明确报 `provider_namespace_conflict`，
    // 不静默走错源（§4.3）。
    if let Some(conflict_id) = split.conflict.clone() {
        return Err(HttpError {
            status: StatusCode::BAD_REQUEST,
            kind: "invalid_request_error",
            code: "provider_namespace_conflict".to_string(),
            message: format!(
                "供应商命名空间 `{conflict_id}` 与内置命名空间冲突，已让路、不可经统一入口调用。请到供应商页复制为新的 id。"
            ),
        });
    }
    // ★★ 安全审计 P2-9：`default_namespace` 此前是**死开关** —— 持久化、`validate()`
    // 校验、`/unified/config` 回显都做了，**唯独请求路径从不读它** ⇒ 设成 `"wb-cn"`
    // 之后发裸模型名仍然是 400 `namespace_prefix_required`。
    //
    // 现在：配置了默认命名空间（且在册）⇒ 裸模型名落到它；没配置 ⇒ 维持原来的
    // 明确拒绝（`None` = 不猜，这是模块头写死的安全默认）。
    let (spec, mut bare) = match split.source {
        Some(spec) => (spec, split.bare),
        None => {
            let default_id = config
                .default_namespace
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty());
            match default_id.and_then(gateway_sources::resolve) {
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
                                .map(|spec| spec.id.clone())
                                .unwrap_or_else(|| "wb-cn".to_string())
                        ),
                    });
                }
            }
        }
    };
    // 兼容旧 `/v1/models` 曾对外广播的双前缀（`doubao/doubao/doubao-pro`）：
    // 外部命名空间的裸名里若还带重复 `<id>/` 前缀，这里剥到单层，路由仍落在同一外部源。
    if matches!(spec.kind, buddy_switch_core::modules::gateway_sources::SourceKind::External) {
        let prefix = format!("{}/", spec.id);
        while let Some(rest) = bare.strip_prefix(&prefix) {
            bare = rest;
        }
    }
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
    if !source_enabled_with_aliases(config, &spec.id) {
        if spec.kind == SourceKind::Provider {
            return Err(HttpError {
                status: StatusCode::BAD_REQUEST,
                kind: "invalid_request_error",
                code: "provider_disabled".to_string(),
                message: format!(
                    "供应商 `{}` 未启用（请到供应商页开启；启用会自动同步到统一网关命名空间）。",
                    spec.id
                ),
            });
        }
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
    if !record_authorizes_with_aliases(record, &spec.id) {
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
    if let Some(error) = reject_read_only(&record) {
        return error;
    }
    // ★ issue #76：收敛成 `KeyActor`（业务转发同样要判请求数配额）。
    let actor = std::sync::Arc::new(
        crate::apikey::KeyActor::new(
            record.id.clone(),
            record.policy(),
            state.key_usage.clone(),
            "unified",
        )
        .with_budget_windows(record.budget_windows.clone()),
    );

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
    let source_id = spec.id;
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
    // ★ 业务转发同样带 Key（**否则它是配额的绕过口**）；来源归因与 LLM 端点一致。
    let actor =
        std::sync::Arc::new((*actor).clone().with_source(Some(source_id.to_string()), Some("platform")));
    crate::routes::biz::biz_for_region(wb, region, path, body, biz_method, Some(actor)).await
}

/// 按端点选**错误体形状**：`/v1/messages` 用 Anthropic 形状，其余用 OpenAI 形状。
///
/// Anthropic 形状里保留一个非标准的 `code` 字段：Anthropic 客户端会忽略未知字段，
/// 而用户/日志能拿到精确代码 —— 只给一个笼统的 `invalid_request_error` 回答不了「怎么办」。
/// 按入站协议整形错误信封（P5）：
/// - `/v1/messages`（Anthropic）：`{"type":"error","error":{"type","message","code"}}`；
/// - `/v1/chat/completions`（OpenAI Chat）：`{"error":{"message","type","code","param":null}}`；
/// - `/v1/responses`（OpenAI Responses）：与 OpenAI 错误体同形（含 `param` 键，客户端按固定键集解析）。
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
    let specs: Vec<SourceSpec> = config.usable_namespaces();
    models_preview_for(&specs, refresh).await
}

/// 指定命名空间集合的模型预览（管理面 / §13.2 平台投影共用）。
///
/// `models_preview` 只覆盖「已启用且有账号」的命名空间（客户端 `/v1/models` 口径）；
/// Agent 绑定需要看到尚未启用但已有账号的平台（绑定后会自动启用命名空间），
/// 因此允许调用方显式传入全部命名空间。
pub(super) async fn models_preview_for(specs: &[SourceSpec], refresh: bool) -> Value {
    let entries = collect_namespace_models(specs, refresh).await;
    build_models_response(&entries)
}

/// 一条命名空间的清单视图（`build_models_response` 的输入）。
#[derive(Debug, Clone)]
pub struct NamespaceModels {
    /// 命名空间 id。
    pub namespace: String,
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
                    Value::String(gateway_namespace::compose(&entry.namespace, bare)),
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
///
/// 命名空间条目即使模型被滤空也保留（与既有「空段仍出现在 source map」行为一致）。
fn filter_entries_by_binding(entries: &mut [NamespaceModels], allowed: &[String], patterns: &[String]) {
    for entry in entries.iter_mut() {
        entry.models.retain(|model| {
            let bare = model
                .get("id")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            model_allowed_extended(allowed, patterns, &entry.namespace, bare)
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
    specs: &[SourceSpec],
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
        collected.push(match spec.relay_target() {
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
                    namespace: spec.id.clone(),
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
                    namespace: spec.id.clone(),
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
                    namespace: spec.id.clone(),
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
                let catalog = match crate::external::Provider::parse(id) {
                    Ok(provider) => crate::external::models_catalog(provider, refresh).await,
                    Err(_) => crate::external::ExternalCatalog {
                        ids: None,
                        source: "unavailable",
                        fetched_at: None,
                        note: Some(format!("未知外部平台：{id}")),
                    },
                };
                let models = catalog
                    .ids
                    .unwrap_or_default()
                    .iter()
                    .map(|model| {
                        json!({
                            "id": model,
                            "object": "model",
                            "owned_by": id,
                            "namespace": spec.id,
                        })
                    })
                    .collect::<Vec<_>>();
                let source = if models.is_empty() && catalog.source != "unavailable" {
                    "unavailable"
                } else {
                    catalog.source
                };
                let note = catalog.note.or_else(|| {
                    models
                        .is_empty()
                        .then(|| "该外部平台暂无可用模型（拉取失败或未提供目录）".to_string())
                });
                NamespaceModels {
                    namespace: spec.id.clone(),
                    source,
                    fetched_at: catalog.fetched_at,
                    note,
                    models,
                }
            }
            /* P2 上游账本：`/models` 探测（10min 缓存 + 60s 负缓存），拿不到给空清单+note。 */
            RelayTarget::Upstream(agent_id) => {
                let catalog = crate::sources::upstream::models(&spec.id).await;
                match catalog.ids {
                    Some(ids) if !ids.is_empty() => {
                        let models = ids
                            .iter()
                            .map(|model| {
                                json!({
                                    "id": model,
                                    "object": "model",
                                    "owned_by": agent_id,
                                    "namespace": spec.id,
                                })
                            })
                            .collect::<Vec<_>>();
                        NamespaceModels {
                            namespace: spec.id.clone(),
                            source: catalog.source,
                            fetched_at: catalog.fetched_at,
                            note: catalog.note,
                            models,
                        }
                    }
                    _ => NamespaceModels {
                        namespace: spec.id.clone(),
                        source: "unavailable",
                        fetched_at: None,
                        note: catalog.note.or_else(|| {
                            Some("上游模型清单不可用（上游未提供 /models 或适配器未就绪）".to_string())
                        }),
                        models: Vec::new(),
                    },
                }
            }
            /* P3 供应商：静态 `models` 经过滤映射（别名优先）；动态清单见 `models_catalog`。 */
            RelayTarget::Provider(_provider_id) => {
                let catalog = crate::sources::provider::models_catalog(spec).await;
                let ids = catalog.ids.unwrap_or_default();
                let models = ids
                    .iter()
                    .map(|model| {
                        json!({
                            "id": model,
                            "object": "model",
                            "owned_by": spec.id,
                            "namespace": spec.id,
                        })
                    })
                    .collect::<Vec<_>>();
                if models.is_empty() {
                    NamespaceModels {
                        namespace: spec.id.clone(),
                        source: "unavailable",
                        fetched_at: None,
                        note: catalog.note.or_else(|| {
                            Some("供应商未提供模型清单（请在供应商页填写模型列表并刷新）".to_string())
                        }),
                        models,
                    }
                } else {
                    NamespaceModels {
                        namespace: spec.id.clone(),
                        source: catalog.source,
                        fetched_at: catalog.fetched_at,
                        note: catalog.note,
                        models,
                    }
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
            if record.is_expired(buddy_switch_core::modules::config::now_ms()) {
                return Err(error_response(
                    StatusCode::UNAUTHORIZED,
                    "invalid_request_error",
                    "key_expired",
                    format!(
                        "该 API Key（「{}」）已过期，请联系管理员延长有效期或创建新密钥。",
                        record.name
                    ),
                ));
            }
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

/// 只读 Key 守卫（移植 magpie `gateway/readonly.go`）：`read_only` 只能读元数据端点
/// （`/status`、`/v1/models`），模型调用与业务转发一律 403 `gateway_key_read_only`。
fn reject_read_only(record: &UnifiedApiKeyRecord) -> Option<Response> {
    if !record.read_only {
        return None;
    }
    Some(error_response(
        StatusCode::FORBIDDEN,
        "permission_error",
        "gateway_key_read_only",
        "该 API Key 是只读密钥（read_only）：仅可读取网关状态与模型清单，不能调用模型或转发业务请求。",
    ))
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
            "error": { "message": message.into(), "type": kind, "code": code, "param": null }
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_binding::model_allowed;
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
            model_patterns: Vec::new(),
            model_aliases: std::collections::BTreeMap::new(),
            budget_windows: Vec::new(),
            expires_at: None,
            read_only: false,
            routing: None,
        }
    }

    /// 只读 Key：中继 / 业务转发一律 403 `gateway_key_read_only`；非只读不受影响。
    #[tokio::test]
    async fn read_only_key_is_rejected_with_read_only_code() {
        let mut record = record_authorized(&["wb-cn"]);
        record.read_only = true;
        let response = reject_read_only(&record).expect("只读 Key 必须被守卫拦下");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["error"]["code"], "gateway_key_read_only");
        assert_eq!(body["error"]["type"], "permission_error");

        record.read_only = false;
        assert!(reject_read_only(&record).is_none());
    }

    /// 过期判定（`expires_at <= now`）与 masked 的 `expired` 字段一致。
    #[test]
    fn expired_record_is_reported_in_masked_view() {
        let mut record = record_authorized(&["wb-cn"]);
        let now = buddy_switch_core::modules::config::now_ms();
        record.expires_at = Some(now + 60_000);
        assert!(!record.is_expired(now));
        assert_eq!(record.masked()["expired"], false);
        record.expires_at = Some(now - 1);
        assert!(record.is_expired(now));
        assert_eq!(record.masked()["expired"], true);
        record.expires_at = None;
        assert!(!record.is_expired(now));
        assert_eq!(record.masked()["expired"], false);
    }

    /// `guard_namespace` 的错误没有 `Debug`（它是 HTTP 错误体）⇒ 断言用这个取出来。
    fn expect_guard<'a>(
        config: &UnifiedGatewayConfig,
        record: &crate::unified::apikey::UnifiedApiKeyRecord,
        requested: &'a str,
    ) -> Result<(SourceSpec, &'a str), HttpError> {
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
            spec.relay_target(),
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

    #[test]
    fn external_models_get_single_namespace_prefix_and_legacy_double_prefix_still_routes() {
        let entries = vec![NamespaceModels {
            namespace: "doubao".into(),
            source: "builtin",
            fetched_at: None,
            note: None,
            models: vec![json!({ "id": "doubao-pro", "object": "model", "owned_by": "doubao" })],
        }];
        let response = build_models_response(&entries);
        assert_eq!(response["data"][0]["id"], "doubao/doubao-pro");
        assert_eq!(response["data"][0]["namespace"], "doubao");

        let record = record_authorized(&["doubao"]);
        let enabled = UnifiedGatewayConfig {
            namespaces: vec!["doubao".into()],
            ..Default::default()
        };
        let (spec, bare) = expect_guard(&enabled, &record, "doubao/doubao/doubao-pro")
            .unwrap_or_else(|error| panic!("旧双前缀应兼容：{}", error.message));
        assert_eq!(spec.id, "doubao");
        assert_eq!(bare, "doubao-pro");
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
            namespace: namespace.to_string(),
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
        filter_entries_by_binding(&mut entries, &allowed, &[]);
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
        filter_entries_by_binding(&mut entries, &[], &[]);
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
            namespace: "trae-cn".to_string(),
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
            namespace: "wb-cn".to_string(),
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

    /// B5：候选链去重（来源 + 模型）；熔断开启时跳过 Open 来源；全部 Open 时 fail-open。
    #[test]
    fn breaker_dedupes_chain_and_filters_open_sources() {
        use buddy_switch_core::modules::gateway_sources::{SourceKind, SourceRef, SourceSpec};
        let spec = |id: &str| SourceSpec {
            id: id.to_string(),
            kind: SourceKind::Provider,
            source: SourceRef::Provider {
                provider_id: id.to_string(),
            },
            label_key: std::borrow::Cow::Borrowed("test"),
            protocols: Vec::new(),
            default_on: false,
            order: 0,
            conflict: false,
        };
        crate::circuit_breaker::reset_for_tests();
        let a = spec("cb-test-a");
        let b = spec("cb-test-b");
        let chain = vec![
            (a.clone(), "m".to_string()),
            (a.clone(), "m".to_string()), // 重复：必须去重
            (b.clone(), "m".to_string()),
        ];

        // 关闭态（默认）：只去重，不筛来源。
        let off = crate::circuit_breaker::CircuitBreakerConfig::default();
        let effective = effective_targets(chain.clone(), &off);
        assert_eq!(effective.len(), 2, "同来源同模型必须去重");
        assert_eq!(effective[0].0.id, "cb-test-a");
        assert_eq!(effective[1].0.id, "cb-test-b");

        // 打开 cb-test-a：只剩 cb-test-b。
        let on = crate::circuit_breaker::CircuitBreakerConfig {
            enabled: true,
            ..Default::default()
        };
        let now = crate::circuit_breaker::now_ms();
        for index in 0..4 {
            crate::circuit_breaker::record_failure("cb-test-a", now + index, &on);
        }
        let effective = effective_targets(chain.clone(), &on);
        assert_eq!(effective.len(), 1);
        assert_eq!(effective[0].0.id, "cb-test-b", "Open 来源必须跳过");

        // 全部打开：fail-open 保留（去重后的）原链，避免网关整体不可用。
        for index in 0..4 {
            crate::circuit_breaker::record_failure("cb-test-b", now + index, &on);
        }
        let effective = effective_targets(chain, &on);
        assert_eq!(effective.len(), 2, "全部熔断时必须 fail-open");
        crate::circuit_breaker::reset_for_tests();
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
        namespace: Option<String>,
        source_kind: Option<&'static str>,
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
            _state: &'a UnifiedGatewayState,
            _config: &'a UnifiedGatewayConfig,
            _spec: &'a SourceSpec,
            body: Bytes,
            _headers: &'a HeaderMap,
            _endpoint: LlmEndpoint,
            _bare: &'a str,
            _gated: bool,
            actor: &'a std::sync::Arc<crate::apikey::KeyActor>,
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
            attempts.lock().unwrap().push(MockAttempt {
                model,
                namespace: actor.namespace.clone(),
                source_kind: actor.source_kind,
            });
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
        let config = UnifiedGatewayConfig::default();
        let (spec, bare) = match guard_namespace(&config, record, requested) {
            Ok(pair) => pair,
            Err(error) => panic!("主模型命名空间应通过把关：{}", error.message),
        };
        let actor = std::sync::Arc::new(
            crate::apikey::KeyActor::new(record.id.clone(), record.policy(), usage, "unified")
                .with_client(record.client.clone())
                .with_source(
                    Some(spec.id.clone()),
                    Some(crate::sources::source_kind_str(spec.kind)),
                ),
        );
        let raw = serde_json::to_string(&json!({"model": requested})).unwrap();
        let plan = plan_models(&record.models, &record.model_plan);
        let mock = MockUpstream::new(responses);
        let response = dispatch_with_fallback(
            &plan,
            crate::unified::state::shared_state(),
            &config,
            record,
            &spec,
            bare,
            &[],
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
        #[allow(clippy::new_ret_no_self)]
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
            crate::unified::state::shared_state(),
            &config,
            &record,
            &spec,
            bare,
            &[],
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
            crate::unified::state::shared_state(),
            &config,
            &record,
            &spec,
            bare,
            &[],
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
            crate::unified::state::shared_state(),
            &config,
            &record,
            &spec,
            bare,
            &[],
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

    /// 回落跨命名空间（wb-cn → trae-cn）时，第二次出站的 actor 必须换成备用来源的
    /// namespace / sourceKind，不能沿用主来源（否则日志归因写错源）。
    #[tokio::test]
    async fn fallback_to_backup_in_another_namespace_switches_actor_source() {
        let record = record_with_binding(
            &["wb-cn", "trae-cn"],
            None,
            vec!["wb-cn:model-a".into(), "trae-cn:model-b".into()],
        );
        let (status, attempts, fallback) = run_fallback_case(
            &record,
            "wb-cn:model-a",
            vec![StatusCode::SERVICE_UNAVAILABLE, StatusCode::OK],
        )
        .await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[0].model, "wb-cn:model-a");
        assert_eq!(attempts[0].namespace.as_deref(), Some("wb-cn"));
        assert_eq!(attempts[0].source_kind, Some("platform"));
        assert_eq!(attempts[1].model, "model-b");
        assert_eq!(attempts[1].namespace.as_deref(), Some("trae-cn"));
        assert_eq!(
            attempts[1].source_kind,
            Some("platform"),
            "跨命名空间回落必须更新 actor 来源归因"
        );
        let fb = fallback.expect("应写入回落台账");
        assert_eq!(fb.to, "model-b");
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

    /// §5.5：统一 driver 日志在响应观测后落点，token 用量与失败账号不再恒为 0 / 空。
    #[test]
    fn source_log_context_carries_usage_account_and_source_fields() {
        let ctx = SourceLogContext {
            spec_id: "p-openai".into(),
            source_kind: "provider",
            endpoint: LlmEndpoint::Chat.path(),
            label: "供应商",
            model: "gpt-x".into(),
            stream: false,
            started: std::time::Instant::now(),
            key_id: "k1".into(),
            key_scope: "unified",
            account: "acct-1".into(),
            status: 200,
            error: None,
            attempts: Vec::new(),
            selection_reason: None,
            trace_id: None,
            request_bytes: 0,
            response_bytes: 0,
            sse_events: 0,
            stream_chunks: 0,
            session_id: None,
            timing: None,
            head_ms: None,
        };
        let value = ctx
            .to_meta(
                crate::sources::UsageTokens {
                    input: 12,
                    output: 7,
                    cached: 3,
                },
                42,
            )
            .to_value();
        assert_eq!(value["namespace"], "p-openai");
        assert_eq!(value["sourceKind"], "provider");
        assert_eq!(value["account"], "acct-1");
        assert_eq!(value["promptTokens"], 12);
        assert_eq!(value["completionTokens"], 7);
        assert_eq!(value["cachedTokens"], 3);
        assert_eq!(value["totalMs"], 42);
        // 字节级统计随日志条目透出（camelCase）。
        assert_eq!(value["requestBytes"], 0);
        assert_eq!(value["responseBytes"], 0);
        assert_eq!(value["sseEvents"], 0);
        assert_eq!(value["streamChunks"], 0);
        let ctx = SourceLogContext {
            request_bytes: 512,
            response_bytes: 1024,
            sse_events: 5,
            stream_chunks: 8,
            ..ctx
        };
        let value = ctx
            .to_meta(crate::sources::UsageTokens::default(), 42)
            .to_value();
        assert_eq!(value["requestBytes"], 512);
        assert_eq!(value["responseBytes"], 1024);
        assert_eq!(value["sseEvents"], 5);
        assert_eq!(value["streamChunks"], 8);
    }

    #[test]
    fn source_usage_from_response_bytes_reads_json_usage() {
        let openai = br#"{"usage":{"prompt_tokens":5,"completion_tokens":3,"prompt_tokens_details":{"cached_tokens":2}}}"#;
        let usage = source_usage_from_response_bytes(openai);
        assert_eq!((usage.input, usage.output, usage.cached), (5, 3, 2));

        let anthropic = br#"{"usage":{"input_tokens":9,"output_tokens":4,"cache_read_input_tokens":6}}"#;
        let usage = source_usage_from_response_bytes(anthropic);
        assert_eq!((usage.input, usage.output, usage.cached), (9, 4, 6));

        assert_eq!(
            source_usage_from_response_bytes(b"not-json"),
            crate::sources::UsageTokens::default()
        );
    }

    /// §5.5：上游全失败时错误携带最后尝试的账号，统一日志不再记空 account。
    #[test]
    fn source_error_with_account_preserves_observation_account() {
        let error = crate::sources::SourceError::new(
            StatusCode::BAD_GATEWAY,
            "api_error",
            "upstream_all_accounts_failed",
            "boom",
        )
        .with_account(Some("acct-last".into()));
        assert_eq!(error.account.as_deref(), Some("acct-last"));
        assert_eq!(error.code, "upstream_all_accounts_failed");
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

    // ───────────────────────── P5：group / auto / fallback 链 / 别名 / 错误信封 ─────────────────────────

    #[test]
    fn p5_group_expands_members_then_explicit_fallback_chain() {
        let record = record_authorized(&["wb-cn", "trae-cn", "group/fast"]);
        let mut groups = std::collections::BTreeMap::new();
        groups.insert(
            "fast".to_string(),
            vec!["wb-cn/*".to_string(), "trae-cn/*".to_string()],
        );
        let mut fallback_chains = std::collections::BTreeMap::new();
        fallback_chains.insert("wb-cn".to_string(), vec!["trae-cn/model-b".to_string()]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["wb-cn".into(), "trae-cn".into()],
            groups,
            fallback_chains,
            ..Default::default()
        };
        let resolved = match resolve_route_target(&config, &record, "group/fast/model-a") {
            Ok(r) => r,
            Err(e) => panic!("应可解析 group：{} {}", e.status, e.message),
        };
        assert_eq!(resolved.spec.id, "wb-cn");
        assert_eq!(resolved.bare, "model-a");
        let chain: Vec<(String, String)> = resolved
            .fallbacks
            .iter()
            .map(|(spec, bare)| (spec.id.clone(), bare.clone()))
            .collect();
        assert_eq!(
            chain,
            vec![
                ("trae-cn".to_string(), "model-a".to_string()),
                ("trae-cn".to_string(), "model-b".to_string()),
            ],
            "组成员按配置顺序展开；显式 fallback 链去重后追加"
        );
    }

    #[test]
    fn p5_group_requires_authorization() {
        let record = record_authorized(&["wb-cn"]);
        let mut groups = std::collections::BTreeMap::new();
        groups.insert("fast".to_string(), vec!["wb-cn/*".to_string()]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["wb-cn".into()],
            groups,
            ..Default::default()
        };
        let error = match resolve_route_target(&config, &record, "group/fast/model-a") {
            Ok(_) => panic!("未授权 group 应被拒绝"),
            Err(e) => e,
        };
        assert_eq!(error.status, StatusCode::FORBIDDEN);
        assert_eq!(error.code, "namespace_forbidden");
    }

    #[test]
    fn p5_auto_and_wildcard_key_and_aliases() {
        let record = record_authorized(&["*"]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["wb-cn".into(), "trae-cn".into()],
            fallback_chains: std::collections::BTreeMap::from([(
                "wb-cn".to_string(),
                vec!["trae-cn/*".to_string()],
            )]),
            ..Default::default()
        };
        let resolved = match resolve_route_target(&config, &record, "auto/model-x") {
            Ok(r) => r,
            Err(e) => panic!("应可解析 auto：{} {}", e.status, e.message),
        };
        assert_eq!(resolved.spec.id, "wb-cn");
        assert_eq!(resolved.bare, "model-x");
        assert!(
            resolved.fallbacks.iter().any(|(s, b)| s.id == "trae-cn" && b == "model-x"),
            "auto 自动把其余已授权来源作为备用，且显式链去重"
        );

        // 别名：请求侧写别名 → 解析到目标 {source}/{model}。
        let mut aliased = record_authorized(&["*"]);
        aliased
            .model_aliases
            .insert("fast".to_string(), "wb-cn/model-alias".to_string());
        let resolved = match resolve_route_target(&config, &aliased, "fast") {
            Ok(r) => r,
            Err(e) => panic!("应可解析别名：{} {}", e.status, e.message),
        };
        assert_eq!(resolved.spec.id, "wb-cn");
        assert_eq!(resolved.bare, "model-alias");
    }

    #[tokio::test]
    async fn error_envelope_matches_inbound_protocol() {
        let error = || HttpError {
            status: StatusCode::TOO_MANY_REQUESTS,
            kind: "rate_limit_error",
            code: "source_rate_limited".to_string(),
            message: "排队超时".to_string(),
        };
        let chat = endpoint_error(LlmEndpoint::Chat, error());
        assert_eq!(chat.status(), StatusCode::TOO_MANY_REQUESTS);
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(chat.into_body(), usize::MAX).await.unwrap(),
        )
        .unwrap();
        assert_eq!(body["error"]["type"], "rate_limit_error");
        assert_eq!(body["error"]["code"], "source_rate_limited");
        assert_eq!(body["error"]["param"], Value::Null);
        assert!(body.get("type").is_none());

        let messages = endpoint_error(LlmEndpoint::Messages, error());
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(messages.into_body(), usize::MAX).await.unwrap(),
        )
        .unwrap();
        assert_eq!(body["type"], "error", "Messages 入站用 Anthropic 信封");
        assert_eq!(body["error"]["type"], "rate_limit_error");
        assert_eq!(body["error"]["message"], "排队超时");

        let responses = endpoint_error(LlmEndpoint::Responses, error());
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(responses.into_body(), usize::MAX).await.unwrap(),
        )
        .unwrap();
        assert_eq!(body["error"]["code"], "source_rate_limited");
        assert_eq!(body["error"]["param"], Value::Null);
    }

    #[test]
    fn decision_headers_are_extracted_and_removed_for_logs() {
        let mut response = Response::new(Body::empty());
        let attempts = vec![
            ("acc-1".to_string(), "sticky"),
            ("acc-2".to_string(), "round_robin"),
        ];
        crate::sources::attach_decision_headers(&mut response, &attempts, Some("acc-2"));
        let (summary, reason) = take_decision_headers(
            response.headers_mut(),
            "fallback",
            "fallback",
        );
        assert_eq!(summary.len(), 2);
        assert_eq!(summary[1]["member"], "acc-2");
        assert_eq!(summary[1]["chosen"], true);
        assert_eq!(reason.as_deref(), Some("round_robin"));
        assert!(!response
            .headers()
            .contains_key(crate::sources::INTERNAL_ATTEMPTS_HEADER));
        assert!(!response
            .headers()
            .contains_key(crate::sources::INTERNAL_SELECTION_REASON_HEADER));

        // 没有内部头时退回默认摘要。
        let mut empty = HeaderMap::new();
        let (summary, reason) = take_decision_headers(&mut empty, "p1", "single");
        assert_eq!(summary[0]["member"], "p1");
        assert_eq!(reason.as_deref(), Some("single"));
    }

    #[test]
    fn trace_id_prefers_x_trace_id_then_request_id() {
        let mut headers = HeaderMap::new();
        headers.insert("x-request-id", "req-1".parse().unwrap());
        assert_eq!(trace_id_from_headers(&headers).as_deref(), Some("req-1"));
        headers.insert("x-trace-id", "trace-1".parse().unwrap());
        assert_eq!(trace_id_from_headers(&headers).as_deref(), Some("trace-1"));
        let empty = HeaderMap::new();
        assert_eq!(trace_id_from_headers(&empty), None);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn renamed_provider_old_id_enables_source_and_authorizes_key() {
        let dir = std::env::temp_dir().join(format!("alias-route-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _home = crate::test_env::HomeEnvGuard::set(dir.clone());
        let store = buddy_switch_core::modules::config::store_dir();
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(
            store.join("providers.json"),
            serde_json::json!({
                "version": 1,
                "providers": [{
                    "id": "new-prov",
                    "name": "改名供应商",
                    "baseUrl": "https://api.example.com/v1",
                    "apiKey": "sk-x",
                    "apiFormat": "openai-chat",
                    "was": ["old-prov"]
                }]
            })
            .to_string(),
        )
        .unwrap();
        gateway_sources::invalidate();
        let mut config = UnifiedGatewayConfig::default();
        config.namespaces = vec!["old-prov".to_string()];
        assert!(source_enabled_with_aliases(&config, "new-prov"), "配置只写旧 id 也应启用当前供应商");
        assert!(!config.is_enabled("old-prov"), "旧 id 本身不在命名空间表里");
        let record = record_authorized(&["old-prov"]);
        assert!(record_authorizes_with_aliases(&record, "new-prov"), "Key 只授权旧 id 仍应对当前来源生效");
        let other = record_authorized(&["unrelated"]);
        assert!(!record_authorizes_with_aliases(&other, "new-prov"));
        let current = record_authorized(&["new-prov"]);
        assert!(record_authorizes_with_aliases(&current, "new-prov"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ───────────────────── P4：unified 路由层 failover（fallback / sink / useFirst / noStandIn / passErrors）───

    /// 构造一条最小供应商记录（离线台账；`failover` / `request` 为可选扩展对象）。
    fn provider_record_json(
        id: &str,
        failover: Option<Value>,
        request: Option<Value>,
    ) -> Value {
        let mut record = json!({
            "id": id,
            "name": id,
            "baseUrl": "https://api.example.com/v1",
            "apiKey": "sk-x",
            "apiFormat": "openai-chat",
        });
        if let Some(failover) = failover {
            record["failover"] = failover;
        }
        if let Some(request) = request {
            record["request"] = request;
        }
        record
    }

    /// 写隔离台账的 `providers.json` 并失效读缓存（纯本地文件，不联网）。
    fn seed_providers(records: &[Value]) {
        let store = buddy_switch_core::modules::config::store_dir();
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(
            store.join("providers.json"),
            serde_json::json!({ "version": 1, "providers": records }).to_string(),
        )
        .unwrap();
        gateway_sources::invalidate();
    }

    /// 从 `ResolvedRoute` 取 `(来源 id, 裸模型)` 降级链快照。
    fn fallback_chain(resolved: &ResolvedRoute) -> Vec<(String, String)> {
        resolved
            .fallbacks
            .iter()
            .map(|(spec, bare)| (spec.id.clone(), bare.clone()))
            .collect()
    }

    /// `resolve_route_target` 的测试便捷解包（`HttpError` 未实现 `Debug`，不能用 `.expect`）。
    fn expect_resolved(
        config: &UnifiedGatewayConfig,
        record: &UnifiedApiKeyRecord,
        requested: &str,
    ) -> ResolvedRoute {
        match resolve_route_target(config, record, requested) {
            Ok(route) => route,
            Err(error) => panic!("`{requested}` 路由解析失败：{} {}", error.status, error.message),
        }
    }

    /// `failover.fallback` 非空 ⇒ 替换全局 `fallback_chains[sourceId]`；空 ⇒ 沿用全局链。
    #[test]
    fn p4_provider_failover_fallback_replaces_global_chain() {
        let dir = std::env::temp_dir().join(format!(
            "p4-fallback-{}-",
            uuid::Uuid::new_v4().simple()
        ));
        let _guard = crate::test_env::HomeEnvGuard::set(dir.clone());
        seed_providers(&[
            provider_record_json(
                "p-a",
                Some(json!({ "fallback": ["p-b/model-pf"] })),
                None,
            ),
            provider_record_json("p-b", None, None),
        ]);
        let record = record_authorized(&["p-a", "p-b"]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["p-a".into(), "p-b".into()],
            fallback_chains: std::collections::BTreeMap::from([(
                "p-a".into(),
                vec!["p-b/model-global".into()],
            )]),
            ..Default::default()
        };
        let resolved = expect_resolved(&config, &record, "p-a/model-a");
        assert_eq!(
            fallback_chain(&resolved),
            vec![("p-b".into(), "model-pf".into())],
            "failover.fallback 必须替换全局链，而不是追加"
        );
    }

    /// 主来源未配 `failover.fallback` ⇒ 沿用全局 `fallback_chains`（既有行为零变化）。
    #[test]
    fn p4_provider_without_fallback_keeps_global_chain() {
        let dir = std::env::temp_dir().join(format!(
            "p4-fallback-global-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _guard = crate::test_env::HomeEnvGuard::set(dir.clone());
        seed_providers(&[
            provider_record_json("p-a", None, None),
            provider_record_json("p-b", None, None),
        ]);
        let record = record_authorized(&["p-a", "p-b"]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["p-a".into(), "p-b".into()],
            fallback_chains: std::collections::BTreeMap::from([(
                "p-a".into(),
                vec!["p-b/model-global".into()],
            )]),
            ..Default::default()
        };
        let resolved = expect_resolved(&config, &record, "p-a/model-a");
        assert_eq!(
            fallback_chain(&resolved),
            vec![("p-b".into(), "model-global".into())],
            "未配 failover.fallback 时必须沿用全局链"
        );
    }

    /// `failover.sink` 非空 ⇒ 其模式展开追加到最终降级链末尾（去重）。
    #[test]
    fn p4_provider_failover_sink_appended_at_chain_tail() {
        let dir = std::env::temp_dir().join(format!(
            "p4-sink-{}-",
            uuid::Uuid::new_v4().simple()
        ));
        let _guard = crate::test_env::HomeEnvGuard::set(dir.clone());
        seed_providers(&[
            provider_record_json(
                "p-a",
                Some(json!({ "sink": "p-b/*" })),
                None,
            ),
            provider_record_json("p-b", None, None),
        ]);
        let record = record_authorized(&["p-a", "p-b"]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["p-a".into(), "p-b".into()],
            fallback_chains: std::collections::BTreeMap::from([(
                "p-a".into(),
                vec!["p-b/model-chain".into()],
            )]),
            ..Default::default()
        };
        let resolved = expect_resolved(&config, &record, "p-a/model-a");
        assert_eq!(
            fallback_chain(&resolved),
            vec![
                ("p-b".into(), "model-chain".into()),
                ("p-b".into(), "model-a".into()),
            ],
            "sink 模式（通配展开为请求模型）必须追加到链尾"
        );
    }

    /// `failover.use_first`：`group` 候选中标记 `useFirst == true` 的成员稳定排到前面。
    #[test]
    fn p4_group_use_first_members_stably_sorted_front() {
        let dir = std::env::temp_dir().join(format!(
            "p4-use-first-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _guard = crate::test_env::HomeEnvGuard::set(dir.clone());
        seed_providers(&[
            provider_record_json("p-a", None, None),
            provider_record_json(
                "p-b",
                Some(json!({ "useFirst": true })),
                None,
            ),
            provider_record_json("p-c", None, None),
        ]);
        let record = record_authorized(&["p-a", "p-b", "p-c", "group/fast"]);
        let mut groups = std::collections::BTreeMap::new();
        groups.insert(
            "fast".into(),
            vec!["p-a/*".into(), "p-b/*".into(), "p-c/*".into()],
        );
        let config = UnifiedGatewayConfig {
            namespaces: vec!["p-a".into(), "p-b".into(), "p-c".into()],
            groups,
            ..Default::default()
        };
        let resolved = expect_resolved(&config, &record, "group/fast/model-a");
        assert_eq!(resolved.spec.id, "p-b", "useFirst=true 的成员必须排到组内首位");
        assert_eq!(
            fallback_chain(&resolved),
            vec![
                ("p-a".into(), "model-a".into()),
                ("p-c".into(), "model-a".into()),
            ],
            "其余成员保持配置原有相对顺序"
        );
    }

    /// `failover.use_first`：`auto` 候选中标记 `useFirst == true` 的成员同样稳定排到前面。
    #[test]
    fn p4_auto_use_first_members_stably_sorted_front() {
        let dir = std::env::temp_dir().join(format!(
            "p4-auto-use-first-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _guard = crate::test_env::HomeEnvGuard::set(dir.clone());
        seed_providers(&[
            provider_record_json("p-a", None, None),
            provider_record_json(
                "p-b",
                Some(json!({ "useFirst": true })),
                None,
            ),
            provider_record_json("p-c", None, None),
        ]);
        let record = record_authorized(&["*"]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["p-a".into(), "p-b".into(), "p-c".into()],
            ..Default::default()
        };
        let resolved = expect_resolved(&config, &record, "auto/model-a");
        assert_eq!(resolved.spec.id, "p-b", "auto 候选中 useFirst=true 的成员必须排到首位");
        assert_eq!(
            fallback_chain(&resolved),
            vec![
                ("p-a".into(), "model-a".into()),
                ("p-c".into(), "model-a".into()),
            ],
            "其余 auto 候选保持原有相对顺序"
        );
    }

    /// `failover.no_stand_in`：候选标记且主来源未标记（或非 Provider）⇒ 跳过；主来源也标记 ⇒ 允许。
    #[test]
    fn p4_no_stand_in_candidates_skipped_relative_to_primary() {
        let dir = std::env::temp_dir().join(format!(
            "p4-no-stand-in-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _guard = crate::test_env::HomeEnvGuard::set(dir.clone());

        // 场景 A：主来源 p-a 未标记；p-b 标记 noStandIn ⇒ 不得作为替补；p-c 放行。
        seed_providers(&[
            provider_record_json("p-a", None, None),
            provider_record_json(
                "p-b",
                Some(json!({ "noStandIn": true })),
                None,
            ),
            provider_record_json("p-c", None, None),
        ]);
        let record = record_authorized(&["p-a", "p-b", "p-c"]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["p-a".into(), "p-b".into(), "p-c".into()],
            fallback_chains: std::collections::BTreeMap::from([(
                "p-a".into(),
                vec!["p-b/*".into(), "p-c/*".into()],
            )]),
            ..Default::default()
        };
        let resolved = expect_resolved(&config, &record, "p-a/model-a");
        assert_eq!(
            fallback_chain(&resolved),
            vec![("p-c".into(), "model-a".into())],
            "主来源未标记时，noStandIn 候选必须跳过"
        );

        // 场景 B：主来源 p-a 也标记 noStandIn ⇒ 同为 noStandIn 的 p-b 允许作为替补。
        seed_providers(&[
            provider_record_json(
                "p-a",
                Some(json!({ "noStandIn": true })),
                None,
            ),
            provider_record_json(
                "p-b",
                Some(json!({ "noStandIn": true })),
                None,
            ),
        ]);
        let config = UnifiedGatewayConfig {
            namespaces: vec!["p-a".into(), "p-b".into()],
            fallback_chains: std::collections::BTreeMap::from([(
                "p-a".into(),
                vec!["p-b/*".into()],
            )]),
            ..Default::default()
        };
        let resolved = expect_resolved(&config, &record, "p-a/model-a");
        assert_eq!(
            fallback_chain(&resolved),
            vec![("p-b".into(), "model-a".into())],
            "主来源自身标记 noStandIn 时，候选同标记应允许"
        );
    }

    /// `request.passErrors`：主来源 Provider 返回错误响应（非 2xx）时，不再尝试降级链 /
    /// 组内下一个成员，直接返回该错误响应。
    #[tokio::test]
    async fn p4_pass_errors_does_not_fallback_on_provider_error() {
        let dir = std::env::temp_dir().join(format!(
            "p4-pass-errors-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _guard = crate::test_env::HomeEnvGuard::set(dir.clone());
        seed_providers(&[provider_record_json(
            "p-a",
            None,
            Some(json!({ "passErrors": true })),
        )]);
        let record = record_with_binding(
            &["p-a"],
            None,
            vec!["p-a/model-a".into(), "p-a/model-b".into()],
        );
        let config = UnifiedGatewayConfig {
            namespaces: vec!["p-a".into()],
            ..Default::default()
        };
        let (spec, bare) = expect_guard(&config, &record, "p-a/model-a")
            .unwrap_or_else(|error| panic!("Provider 把关失败：{}", error.message));
        let usage = std::sync::Arc::new(crate::key_usage::KeyUsageStore::new(
            dir.join("usage.json"),
        ));
        let actor = std::sync::Arc::new(
            crate::apikey::KeyActor::new(record.id.clone(), record.policy(), usage, "unified")
                .with_source(Some(spec.id.clone()), Some("provider")),
        );
        let raw = serde_json::to_string(&json!({ "model": "p-a/model-a" })).unwrap();
        let plan = plan_models(&record.models, &record.model_plan);
        // 编排 mock：主来源回 503（非 2xx），备用位预备 200；passErrors 下不得触达备用位。
        let mock = MockUpstream::new(vec![
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::OK,
        ]);
        let response = dispatch_with_fallback(
            &plan,
            crate::unified::state::shared_state(),
            &config,
            &record,
            &spec,
            bare,
            &[],
            &HeaderMap::new(),
            LlmEndpoint::Chat,
            &raw,
            false,
            &actor,
            &mock,
        )
        .await;
        let attempts = mock.attempts.lock().unwrap().clone();
        assert_eq!(attempts.len(), 1, "passErrors 下错误响应不得触发降级链");
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE, "错误响应原样返回");
    }

    /// 对照：未配 `passErrors` 时，503 属可重试状态，既有行为仍回落一次到备用位。
    #[tokio::test]
    async fn p4_without_pass_errors_falls_back_on_retryable() {
        let dir = std::env::temp_dir().join(format!(
            "p4-pass-errors-off-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _guard = crate::test_env::HomeEnvGuard::set(dir.clone());
        seed_providers(&[provider_record_json("p-a", None, None)]);
        let record = record_with_binding(
            &["p-a"],
            None,
            vec!["p-a/model-a".into(), "p-a/model-b".into()],
        );
        let config = UnifiedGatewayConfig {
            namespaces: vec!["p-a".into()],
            ..Default::default()
        };
        let (spec, bare) = expect_guard(&config, &record, "p-a/model-a")
            .unwrap_or_else(|error| panic!("Provider 把关失败：{}", error.message));
        let usage = std::sync::Arc::new(crate::key_usage::KeyUsageStore::new(
            dir.join("usage.json"),
        ));
        let actor = std::sync::Arc::new(
            crate::apikey::KeyActor::new(record.id.clone(), record.policy(), usage, "unified")
                .with_source(Some(spec.id.clone()), Some("provider")),
        );
        let raw = serde_json::to_string(&json!({ "model": "p-a/model-a" })).unwrap();
        let plan = plan_models(&record.models, &record.model_plan);
        let mock = MockUpstream::new(vec![
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::OK,
        ]);
        let response = dispatch_with_fallback(
            &plan,
            crate::unified::state::shared_state(),
            &config,
            &record,
            &spec,
            bare,
            &[],
            &HeaderMap::new(),
            LlmEndpoint::Chat,
            &raw,
            false,
            &actor,
            &mock,
        )
        .await;
        let attempts = mock.attempts.lock().unwrap().clone();
        assert_eq!(attempts.len(), 2, "未配 passErrors 时 503 既有行为应回落一次");
        assert_eq!(response.status(), StatusCode::OK);
    }

    /// 波次九：`codex/<model>` 经**统一入口 router** 选中 Codex OAuth 账号并走到本地 mock 上游
    /// （离线），校验 Bearer、JWT `chatgpt-account-id`、`/responses` 注入 + Responses→Chat 回包转换；
    /// 同时验证 `codex-cn/` 兼容前缀仍解析到同一 codex 上游与同一账号。
    #[tokio::test]
    async fn codex_namespace_unified_entry_routes_to_oauth_account_via_responses() {
        use base64::Engine as _;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-unified-codex-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        // 本地 mock 上游：依次处理 2 个连接（`codex/` 与 `codex-cn/` 各一次），记录原始请求。
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mock_task = tokio::spawn(async move {
            let mut requests: Vec<String> = Vec::new();
            let response_body = r#"{"id":"resp_codex_e2e","model":"gpt-5-codex","status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"pong from codex"}]}],"usage":{"input_tokens":3,"output_tokens":2,"total_tokens":5}}"#;
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf: Vec<u8> = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let n = socket.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let Some(head_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                        continue;
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let content_length = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if buf.len() >= head_end + 4 + content_length {
                        break;
                    }
                }
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_body}",
                    response_body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.flush().await;
                requests.push(String::from_utf8_lossy(&buf).to_string());
            }
            requests
        });

        // 隔离 home（账本/日志）+ 把 codex adapter 的 base 覆盖到本地 mock（保留 `/responses` 拼接）。
        let home = dir.join("home");
        let _guard = crate::test_env::IsolatedEnvGuard::set(
            home.clone(),
            &[(
                "BUDDY_SWITCH_UPSTREAM_CODEX_BASE_URL",
                format!("http://{addr}/backend-api/codex"),
            )],
        );

        // 带 `chatgpt_account_id` claim 的 JWT access token（codex OAuth 凭据）。
        let encode = |value: &Value| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(serde_json::to_vec(value).unwrap())
        };
        let jwt = format!(
            "{}.{}.sig",
            encode(&json!({"alg": "none", "typ": "JWT"})),
            encode(&json!({
                "email": "dev@example.com",
                "https://api.openai.com/auth": {"chatgpt_account_id": "acct-e2e-1"}
            }))
        );

        // 种一个启用中的 codex OAuth 账号（expires_at 远离临期窗口：本用例不触发自动续期）。
        let saved = buddy_switch_core::modules::upstream_accounts::add_authorized(
            buddy_switch_core::modules::upstream_accounts::AuthorizedAccountInput {
                agent_id: "codex",
                scope: "codex-cn",
                name: "codex-e2e@example.com",
                credential_kind: "oauth",
                secret_kind: "codex-oauth",
                credential: &jwt,
                refresh_credential: Some("rt-codex-e2e"),
                secret_envelope: None,
                identity: None,
                quota: None,
                expires_at: Some(buddy_switch_core::modules::config::now_ms() + 3_600_000),
                native_slot: None,
                relogin_account_id: None,
            },
        )
        .expect("seed codex oauth account");
        assert!(saved["id"].is_string(), "seed 应返回账号 id: {saved}");
        gateway_sources::invalidate_upstream_accounts();

        // 统一网关配置：启用 `codex` 与兼容 `codex-cn` 两个命名空间。
        let config = UnifiedGatewayConfig {
            namespaces: vec!["codex".into(), "codex-cn".into()],
            ..Default::default()
        };
        let mut state = UnifiedGatewayState::with_parts(
            config,
            UnifiedApiKeyStore::new(dir.join("keys.json")),
            crate::key_usage::KeyUsageStore::new(dir.join("usage.json")),
        );
        state.budget = Arc::new(crate::key_budget::BudgetStore::new(dir.join("budgets.json")));
        // Key 显式授权 codex / codex-cn（动态来源命名空间走 validate_authorization 的
        // gateway_sources::resolve 分支）；命名空间是否启用仍由 `config.namespaces` 单独把关。
        let (_record, plaintext) = state
            .keys
            .create(
                "codex-e2e".to_string(),
                vec!["codex".to_string(), "codex-cn".to_string()],
                None,
            )
            .unwrap();
        let app = super::super::router(state);

        for prefix in ["codex", "codex-cn"] {
            let body = json!({
                "model": format!("{prefix}/gpt-5-codex"),
                "messages": [{"role": "user", "content": "ping"}],
                "max_tokens": 16
            });
            let (status, response) = post(&app, Some(&plaintext), &body.to_string()).await;
            assert_eq!(
                status,
                StatusCode::OK,
                "{prefix}/ 命名空间经统一入口应 200: {response}"
            );
            assert_eq!(
                response["choices"][0]["message"]["content"],
                json!("pong from codex"),
                "Responses 回包应转成 Chat 形状: {response}"
            );
            assert_eq!(response["usage"]["total_tokens"], json!(5), "{response}");
        }

        let requests = mock_task.await.unwrap();
        assert_eq!(requests.len(), 2, "两个前缀各转发一次");
        for (index, raw) in requests.iter().enumerate() {
            let head = raw.split("\r\n\r\n").next().unwrap_or("");
            let first_line = head.lines().next().unwrap_or("");
            assert!(
                first_line.starts_with("POST /backend-api/codex/responses "),
                "连接 {index} 必须命中 codex 的 `/responses` 注入: {first_line}"
            );
            let lower = raw.to_ascii_lowercase();
            assert!(
                lower.contains(&format!("authorization: bearer {}", jwt.to_ascii_lowercase())),
                "连接 {index} 必须用账号凭据做 Bearer 注入: {head}"
            );
            assert!(
                lower.contains("chatgpt-account-id: acct-e2e-1"),
                "连接 {index} 必须注入 JWT claim 推出的 chatgpt-account-id: {head}"
            );
            let body_raw = raw.split("\r\n\r\n").nth(1).unwrap_or("");
            let body_json: Value = serde_json::from_str(body_raw).unwrap_or(Value::Null);
            assert_eq!(
                body_json["model"],
                json!("gpt-5-codex"),
                "model 必须剥掉命名空间前缀: {body_json}"
            );
            assert!(
                body_json["input"].is_array(),
                "Chat 入站应转换为 Responses `input` 数组: {body_json}"
            );
            assert!(
                body_json.get("messages").is_none(),
                "转换后不应残留 Chat `messages`: {body_json}"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
