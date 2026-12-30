//! `POST /v1/responses`：OpenAI **Responses API** 协议。
//!
//! 与 `/v1/chat/completions`、`/v1/messages` 共用同一套中继（选号 / 轮换 / 冷却），
//! 差别只在协议层：入站 Responses → 上游 chat.completions 形态；
//! 出站上游 SSE → Responses 对象（非流式）或 Responses 事件流（流式）。

use std::time::Instant;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::Value;

use buddy_switch_core::modules::product::scope_of_wb_region;
use buddy_switch_core::modules::region::Region;
use buddy_switch_core::modules::runtime_log;

use crate::logging::RequestMeta;
use crate::outbound::PromptMode;
use crate::protocol::codex_continuation::{self, Mode};
use crate::protocol::openai::CompletionAccumulator;
use crate::protocol::responses::{to_response_object, to_upstream_request, ResponsesSseStream};
use crate::routes::relay::{self, RelayKind, RelayOutcome, RelayRequest};
use crate::routes::{
    authenticate, json_response, openai_error, openai_error_with_fallback, parse_body, sse_response,
};
use crate::session_headers;
use crate::state::GatewayState;
use crate::timeutil;

/// Responses 处理器。
pub async fn handler(
    State(state): State<GatewayState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let record = match authenticate(&state, &headers) {
        Ok(record) => record,
        Err(error) => return openai_error(error),
    };
    // ★ issue #76：把 Key 收敛成 `KeyActor`（id + 策略 + 账本）——
    //   中继层只认这个抽象，四条产品线共用同一份判定与记账。
    //   ★ 必须在 `state` 被 move 进 `*_for_region` **之前**构造。
    let actor = std::sync::Arc::new(crate::apikey::KeyActor::new(
        record.id.clone(),
        record.policy(),
        state.key_usage.clone(),
        "wb",
    ));
    // ★ 归属域由 API Key 决定；前缀策略走产品线那一套（统一入口走 `AlreadyResolved`）。
    let allow_reroute = state.config_snapshot().await.allow_model_region_prefix;
    responses_for_region(
        state,
        record.region,
        headers,
        body,
        crate::routes::chat::PrefixPolicy::RegionPrefix { allow_reroute },
        // ★ issue #76：Key 策略随请求进中继层（配额判定 + 账号白名单）。
        Some(actor),
    )
    .await
}

/// 一趟 Responses 中继（**认证之后的全部逻辑**）—— 产品线入口与统一网关**共用**这一份实现。
///
/// `state` **按值**传入（`Arc` 句柄，克隆极廉价）⇒ 函数体内既有的 `&state` 写法一行都不用改。
pub async fn responses_for_region(
    state: GatewayState,
    region: Region,
    headers: HeaderMap,
    body: Bytes,
    policy: crate::routes::chat::PrefixPolicy,
    // ★ issue #76：调用方的 API Key（`None` = 无 Key 的本地/测试调用 ⇒ 不判配额、不记账）。
    key: Option<std::sync::Arc<crate::apikey::KeyActor>>,
) -> Response {
    let started = Instant::now();
    let mut region = region;

    let parsed = match parse_body(&body) {
        Ok(value) => value,
        Err(error) => return openai_error(error),
    };
    let requested_model = parsed
        .get("model")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    let wants_stream = parsed
        .get("stream")
        .and_then(|value| value.as_bool())
        .unwrap_or(false);

    // 模型名前缀路由：与 `/v1/chat/completions` 同一策略（见 `crate::model_route`）。
    // 模型名前缀路由：与 `/v1/chat/completions` **同一策略对象**（见 `PrefixPolicy`）。
    let model = match policy {
        crate::routes::chat::PrefixPolicy::AlreadyResolved => requested_model.clone(),
        crate::routes::chat::PrefixPolicy::RegionPrefix { allow_reroute } => {
            let route = crate::model_route::split_model_prefix(&requested_model);
            match crate::model_route::decide(region, allow_reroute, &route) {
                crate::model_route::PrefixDecision::NoPrefix => requested_model.clone(),
                crate::model_route::PrefixDecision::StripOnly => route.bare_model.clone(),
                crate::model_route::PrefixDecision::Reroute(target) => {
                    region = target;
                    route.bare_model.clone()
                }
                crate::model_route::PrefixDecision::Rejected {
                    requested,
                    key_region,
                } => {
                    return openai_error(crate::error::GatewayError::BadRequest(
                        crate::model_route::rejection_message(requested, key_region),
                    ))
                }
            }
        }
    };

    // ★ 出口 ②（P11）：与 `/v1/chat/completions` 同源 —— 被禁用的模型直接拒绝（读同一份 `disabled`）。
    {
        // ★ 禁用集合按**作用域**分家（2026-10-15 起）—— WB 路由把 region 升成 Scope。
        let scope = scope_of_wb_region(region);
        let disabled = state.disabled.read().await;
        if crate::disabled_models::is_disabled(&disabled, scope, &model) {
            return openai_error(crate::error::GatewayError::ModelDisabled { scope, model });
        }
    }

    // `previous_response_id` 必须匹配产品线 / Key / 区域与（若客户端提供）会话身份。
    let base_response_scope = format!(
        "{}:{:?}:{}",
        key.as_deref().map(|actor| actor.scope).unwrap_or("local"),
        region,
        key.as_deref()
            .map(|actor| actor.key_id.as_str())
            .unwrap_or("anonymous"),
    );
    let response_identity = session_headers::response_session_identity(&parsed, &headers);
    let response_scope = crate::protocol::responses::state_scope_for_session(
        &base_response_scope,
        response_identity.as_deref(),
    );
    let (parsed, response_transcript, response_scope) =
        match crate::protocol::responses::prepare_request_with_state(&parsed, &response_scope) {
            Ok(prepared) => prepared,
            Err(message) => {
                return openai_error(crate::error::GatewayError::BadRequest(message));
            }
        };

    /* freeform（custom）工具名：从当前请求体取（转换后已降级成 function，`type` 丢了）。 */
    let responses_custom =
        std::sync::Arc::new(crate::protocol::responses::custom_tool_names(&parsed));

    // Responses 请求 → 上游（chat.completions 形态）。
    let mut upstream_body = to_upstream_request(&parsed);
    let mut codex = codex_continuation::prepare(&headers, &parsed, &mut upstream_body);
    let upstream_raw = serde_json::to_string(&upstream_body).unwrap_or_else(|_| "{}".to_string());
    let raw = if model == requested_model {
        upstream_raw
    } else {
        crate::model_route::rewrite_body_model(&upstream_raw, &model)
    };

    // ★ issue #150：粘性键不能只认 body 的 `metadata.conversation_id` —— Claude Code
    //   发 `x-claude-code-session-id` 头、Codex 发 body `session_id`，都要认
    //   （见 `session_headers::session_key_of`）。出站 `X-Conversation-ID` 同样用它。
    // Codex Responses 可能只提供 `prompt_cache_key`；普通会话键解析器不读它。
    // 回退到 Responses 共享会话身份，避免 Current 策略每轮重新加权选号。
    let session_key = session_key_for_request(&parsed, &headers, &upstream_body);
    let turn_key = session_headers::turn_key(&parsed);
    let inbound_request_id = header_of(&headers, "x-conversation-request-id");
    let trace_id = header_of(&headers, "x-trace-id");
    let (inbound_request_id, trace_id) =
        session_headers::resolve_turn_ids_for_region(region, inbound_request_id, trace_id);

    let key_ref = key.as_deref();
    let mut attempt = run(
        &state,
        region,
        &raw,
        &model,
        session_key.clone(),
        turn_key.as_deref(),
        inbound_request_id.as_deref(),
        trace_id.clone(),
        key_ref,
    )
    .await;

    // 降级重试前的首次失败尝试摘要（issue #353）。
    let mut prelude: Option<Value> = None;

    // 与 chat 端点同一套降级策略。
    if let Err(failure) = &attempt {
        let status = failure.error.status();
        let mode = state.outbound_options().await.prompt.mode;
        let already_degraded = state.degrade_active(timeutil::now_ms()).await;
        if !already_degraded
            && mode == PromptMode::Passthrough
            && relay::should_degrade_retry(status, &failure.upstream_message, failure.sanitized)
            && relay::trip_degrade(&state).await
        {
            prelude = Some(relay::degrade_prelude_attempt(failure));
            runtime_log::warn(
                "wb-chat",
                format!(
                    "首次尝试失败，触发降级提示词重试 account={} uid={} status={} reason={}",
                    failure.account, failure.uid, status, failure.upstream_message
                ),
            );
            attempt = run(
                &state,
                region,
                &raw,
                &model,
                session_key.clone(),
                turn_key.as_deref(),
                inbound_request_id.as_deref(),
                trace_id,
                key_ref,
            )
            .await;
        }
    }

    match attempt {
        // 跨作用域降级：目标产品线已经产出了成型响应，直接返回。
        // 跨作用域降级：目标产品线已经产出了成型响应，直接返回。
        //
        // ★ 但**请求日志必须记**：否则用户看不到这次请求存在（账本也少一笔）。
        //   token 用量拿不到（响应由目标产品线封装）—— 记 0 表示「本入口未知」，
        //   不是「没消耗」；目标平台自己的账本会记它那一边的真实用量。
        Ok(RelayOutcome::Ready { response, model }) => {
            let elapsed = started.elapsed().as_millis() as i64;
            state.log.record(
                RequestMeta {
                    endpoint: "/v1/responses",
                    key_id: key.as_deref().map(|actor| actor.key_id.clone()),
                    key_scope: key.as_deref().map(|actor| actor.scope),
                    method: "POST",
                    region,
                    account: String::new(),
                    account_uid: String::new(),
                    model,
                    status: response.status().as_u16(),
                    latency_ms: elapsed,
                    total_ms: elapsed,
                    prompt_tokens: 0,
                    completion_tokens: 0,
                    cached_tokens: None,
                    credit: 0.0,
                    stream: true,
                    // ★ issue #129：流中途失败摘要（`None` = 正常结束 / 老条目）。
                    error: None,
                    // ★ 换号链（空 = 零换号）；成功请求也记。
                    attempts: Vec::new(),
                    // ★ 选号原因（诊断开启时才会被填）。
                    selection_reason: None,
                }
                .to_value(),
            );
            return response;
        }
        Err(failure) => {
            // 先取轨迹：下面的日志会把 `failure.uid` move 走，之后再借整条 `failure` 就晚了。
            let note = relay::fallback_summary_json(&failure);
            let http_status = failure.error.status();
            let error =
                crate::logging::request_failure_detail(&failure.upstream_message, &failure.error);
            let elapsed_ms = started.elapsed().as_millis() as i64;
            state.log.record(
                RequestMeta {
                    endpoint: "/v1/responses",
                    key_id: key.as_deref().map(|actor| actor.key_id.clone()),
                    key_scope: key.as_deref().map(|actor| actor.scope),
                    method: "POST",
                    region,
                    account: failure.account,
                    account_uid: failure.uid,
                    model,
                    status: http_status,
                    // 失败时没有「首字节」，两字段同值（诚实：不编 TTFB）。
                    latency_ms: elapsed_ms,
                    total_ms: elapsed_ms,
                    prompt_tokens: 0,
                    completion_tokens: 0,
                    cached_tokens: None,
                    credit: 0.0,
                    stream: wants_stream,
                    error: Some(error),
                    // ★ 换号链（空 = 零换号）；成功请求也记。降级前的首次失败拼在最前。
                    attempts: prelude.into_iter().collect(),
                    // ★ 选号原因（诊断开启时才会被填）。
                    selection_reason: None,
                }
                .to_value(),
            );
            openai_error_with_fallback(failure.error, note)
        }
        Ok(RelayOutcome::Ok {
            response,
            prefix,
            account,
            uid,
            fallback,
            attempts,
            selection_reason,
        }) => {
            // ★ 换号链与选号原因带进日志（成功请求此前不可见）。
            let mut log_attempts: Vec<_> = attempts
                .iter()
                .map(crate::error::UpstreamAttempt::to_value)
                .collect();
            if let Some(prelude) = prelude {
                log_attempts.insert(0, prelude);
            }
            // ★ 降级后记**实际使用的模型**（账本与日志同口径，见 chat 路由的同名注释）。
            let model = fallback
                .as_ref()
                .map(|info| info.to.clone())
                .unwrap_or_else(|| model.clone());
            // ★ 上游**响应头**已到 ⇒ 此刻的耗时就是 `latencyMs`（TTFB）；总耗时是 `totalMs`。
            let header_at_ms = started.elapsed().as_millis() as i64;
            // ★ issue #129：流中途失败的三个消费者（协议出口 / 请求日志 / 粘性解绑）
            //   共用同一个信号槽。开关从**本轮**配置快照读（热生效）。
            let auto_failover = state.config_snapshot().await.auto_failover;
            let failure = crate::failover::StreamFailure::new(auto_failover);
            // 粘性键用**客户端请求的模型**（与 `relay` 内部推导同一口径）。
            let sticky_key = relay::sticky_key_for(region, &model, session_key.as_deref());
            let mut resp = if wants_stream {
                // ★ 流式请求的日志**推迟到流结束**才写（与 chat / messages 同源）：
                //   写日志时用量还没到达，此前只能写死 0（实测本机 200/200 条全 0）。
                let meta = RequestMeta {
                    endpoint: "/v1/responses",
                    key_id: key.as_deref().map(|actor| actor.key_id.clone()),
                    key_scope: key.as_deref().map(|actor| actor.scope),
                    method: "POST",
                    region,
                    // 留给 `with_failover` 的对外文案（下面还要读一次）。
                    account: account.clone(),
                    account_uid: uid.clone(),
                    model: model.clone(),
                    status: 200,
                    // TTFB：现在就填实（sink **不会**覆盖它）。
                    latency_ms: header_at_ms,
                    // 占位：由 sink 在流结束时补齐。
                    total_ms: 0,
                    prompt_tokens: 0,
                    completion_tokens: 0,
                    cached_tokens: None,
                    credit: 0.0,
                    stream: true,
                    // ★ issue #129：流中途失败摘要（`None` = 正常结束 / 老条目）。
                    error: None,
                    // ★ 换号链；成功请求也记。
                    attempts: log_attempts.clone(),
                    // ★ 选号原因（诊断开启时才会被填）。
                    selection_reason: selection_reason.clone(),
                };
                if fallback.is_some()
                    || (codex != Mode::Off
                        && (state.degrade_active(timeutil::now_ms()).await
                            || state.outbound_options().await.prompt.mode == PromptMode::Custom))
                {
                    codex = Mode::Off;
                }
                let retry = if codex.can_retry() {
                    let state = state.clone();
                    let model = model.clone();
                    let key = key.clone();
                    let mut meta = meta.clone();
                    upstream_body["model"] = Value::String(model.clone());
                    Some(codex_continuation::retry(
                        upstream_body,
                        move |body| async move {
                            // 与初次请求共用路由、Key 配额、会话粘性及账本，使用独立的请求 ID。
                            let started = Instant::now();
                            let (id, trace) =
                                session_headers::resolve_turn_ids_for_region(region, None, None);
                            let raw = serde_json::to_string(&body).ok()?;
                            let outcome = run(
                                &state,
                                region,
                                &raw,
                                &model,
                                session_key.clone(),
                                turn_key.as_deref(),
                                id.as_deref(),
                                trace,
                                key.as_deref(),
                            )
                            .await
                            .ok()?;
                            let RelayOutcome::Ok {
                                response,
                                prefix,
                                account,
                                uid,
                                fallback,
                                attempts,
                                selection_reason,
                            } = outcome
                            else {
                                return None;
                            };
                            meta.account = account;
                            meta.account_uid = uid.clone();
                            meta.model = fallback.as_ref().map(|f| f.to.clone()).unwrap_or(model);
                            meta.latency_ms = started.elapsed().as_millis() as i64;
                            meta.attempts = attempts
                                .iter()
                                .map(crate::error::UpstreamAttempt::to_value)
                                .collect();
                            meta.selection_reason = selection_reason;
                            let actual = meta.model.clone();
                            let failure = crate::failover::StreamFailure::new(auto_failover);
                            let sinks = relay::stream_sinks(
                                &state,
                                meta,
                                started,
                                &uid,
                                &actual,
                                key.as_deref(),
                                Some(failure.clone()),
                            );
                            let sticky =
                                relay::sticky_key_for(region, &actual, session_key.as_deref());
                            let stream = crate::protocol::usage_tap::UsageTap::new(
                                relay::prefix_stream(prefix, response),
                                sinks,
                            )
                            .with_error_sink(relay::envelope_error_sink(
                                &state,
                                region,
                                &uid,
                                &actual,
                                sticky.as_deref(),
                            ))
                            .with_failure(Some(failure));
                            let acc = codex_continuation::collect(stream).await;
                            if fallback.is_none() {
                                acc
                            } else {
                                None
                            }
                        },
                    ))
                } else {
                    None
                };
                let sinks = relay::stream_sinks(
                    &state,
                    meta,
                    started,
                    &uid,
                    &model,
                    // ★ issue #76：按密钥的 token 记账（流结束才写）。
                    key.as_deref(),
                    // ★ issue #129：日志据此写真实状态码（不是恒 200）。
                    Some(failure.clone()),
                );
                sse_response(
                    ResponsesSseStream::new(
                        crate::protocol::usage_tap::UsageTap::new(
                            relay::prefix_stream(prefix, response),
                            sinks,
                        )
                        // ★ 流内信封错误：与 chat / messages 同一判据。
                        .with_error_sink(relay::envelope_error_sink(
                            &state,
                            region,
                            &uid,
                            &model,
                            sticky_key.as_deref(),
                        ))
                        // ★ issue #129：同一份嗅探结果也写进失败槽（出口/日志读它）。
                        .with_failure(Some(failure.clone())),
                        model.clone(),
                        responses_custom,
                    )
                    .with_codex(codex, retry)
                    .with_state_chain(response_scope, response_transcript.clone())
                    // ★ issue #129：开关开启时，收尾发 `error` 事件而不是 `response.completed`。
                    .with_failover(Some(failure), &account),
                )
            } else {
                let text = relay::body_text_with_prefix(prefix, response).await;
                // ★ 200 信封错误（P0-3）：与 chat / messages 同一判据、同一治理副作用。
                if let Some(envelope) = crate::protocol::error_sniffer::sniff_http_body(&text) {
                    relay::note_envelope_failure(&state, region, &uid, &model, &envelope).await;
                    let elapsed_ms = started.elapsed().as_millis() as i64;
                    state.log.record(
                        RequestMeta {
                            endpoint: "/v1/responses",
                            key_id: key.as_deref().map(|actor| actor.key_id.clone()),
                            key_scope: key.as_deref().map(|actor| actor.scope),
                            method: "POST",
                            region,
                            account,
                            account_uid: uid,
                            model,
                            status: envelope.status,
                            latency_ms: header_at_ms,
                            total_ms: elapsed_ms,
                            prompt_tokens: 0,
                            completion_tokens: 0,
                            cached_tokens: None,
                            credit: 0.0,
                            stream: false,
                            // ★ issue #129：流中途失败摘要（`None` = 正常结束 / 老条目）。
                            error: None,
                            // ★ 换号链（空 = 零换号）；成功请求也记。
                            attempts: Vec::new(),
                            // ★ 选号原因（诊断开启时才会被填）。
                            selection_reason: None,
                        }
                        .to_value(),
                    );
                    // 降级后仍然拿到「200 信封错误」：头要带上，否则客户端不知道是备选模型的锅。
                    let mut resp = openai_error(crate::error::GatewayError::Upstream {
                        kind: relay::upstream_kind_of(&envelope.event),
                        status: envelope.status,
                        message: envelope.message,
                        attempts: Vec::new(),
                    });
                    if let Some(info) = fallback.as_ref() {
                        relay::apply_fallback_headers(&mut resp, info);
                    }
                    return resp;
                }
                let accumulator = CompletionAccumulator::from_sse(&text);
                // 只在拿到真实 credit 时写账本——否则会把账号误标为「免费」。
                if let Some(credit) = accumulator.credit {
                    let tokens = accumulator.prompt_tokens.unwrap_or(0) as i64
                        + accumulator.completion_tokens.unwrap_or(0) as i64;
                    relay::record_ledger(&state, &uid, &model, credit, tokens, key.as_deref())
                        .await;
                }
                let mut object = to_response_object(&accumulator, &model, &responses_custom);
                let Some(response_id) = object.get("id").and_then(serde_json::Value::as_str) else {
                    return openai_error(crate::error::GatewayError::Internal(
                        "Responses 上游响应缺少 ID，无法保存续接状态".into(),
                    ));
                };
                let Some(output) = object.get("output").and_then(serde_json::Value::as_array)
                else {
                    return openai_error(crate::error::GatewayError::Internal(
                        "Responses 上游响应缺少 output，无法保存续接状态".into(),
                    ));
                };
                if let Err(message) = crate::protocol::responses::remember_response_state(
                    &response_scope,
                    response_id,
                    &response_transcript,
                    output,
                ) {
                    // No `response.completed` has been sent yet, so retain the
                    // generated body (rather than converting it into an error)
                    // and attach a machine-readable continuation warning. Log
                    // the same warning under status 200, because generation and
                    // billing succeeded; only the cache write failed.
                    let warning = message.clone();
                    if let Some(object) = object.as_object_mut() {
                        object.insert(
                            "x_buddy_switch_continuation_warning".to_string(),
                            serde_json::Value::String(warning.clone()),
                        );
                    }
                    state.log.record(
                        RequestMeta {
                            endpoint: "/v1/responses",
                            key_id: key.as_deref().map(|actor| actor.key_id.clone()),
                            key_scope: key.as_deref().map(|actor| actor.scope),
                            method: "POST",
                            region,
                            account,
                            account_uid: uid,
                            model,
                            status: 200,
                            latency_ms: header_at_ms,
                            total_ms: started.elapsed().as_millis() as i64,
                            prompt_tokens: accumulator.prompt_tokens.unwrap_or(0),
                            completion_tokens: accumulator.completion_tokens.unwrap_or(0),
                            cached_tokens: accumulator
                                .raw_usage
                                .as_ref()
                                .and_then(crate::protocol::usage_tap::cached_tokens_from_usage),
                            credit: accumulator.credit.unwrap_or(0.0),
                            stream: false,
                            error: Some(format!(
                                "Responses continuation state was not saved: {warning}"
                            )),
                            attempts: log_attempts,
                            selection_reason,
                        }
                        .to_value(),
                    );
                    return json_response(StatusCode::OK, object);
                }
                state.log.record(
                    RequestMeta {
                        endpoint: "/v1/responses",
                        key_id: key.as_deref().map(|actor| actor.key_id.clone()),
                        key_scope: key.as_deref().map(|actor| actor.scope),
                        method: "POST",
                        region,
                        account,
                        account_uid: uid,
                        model,
                        status: 200,
                        latency_ms: header_at_ms,
                        total_ms: started.elapsed().as_millis() as i64,
                        prompt_tokens: accumulator.prompt_tokens.unwrap_or(0),
                        completion_tokens: accumulator.completion_tokens.unwrap_or(0),
                        cached_tokens: accumulator
                            .raw_usage
                            .as_ref()
                            .and_then(crate::protocol::usage_tap::cached_tokens_from_usage),
                        credit: accumulator.credit.unwrap_or(0.0),
                        stream: false,
                        // ★ issue #129：流中途失败摘要（`None` = 正常结束 / 老条目）。
                        error: None,
                        // ★ 换号链；成功请求也记。
                        attempts: log_attempts,
                        // ★ 选号原因（诊断开启时才会被填）。
                        selection_reason,
                    }
                    .to_value(),
                );
                json_response(StatusCode::OK, object)
            };
            // 降级成功：把「从谁降到谁、为什么」写进响应头（与 chat 路由同一套头）。
            if let Some(info) = fallback.as_ref() {
                relay::apply_fallback_headers(&mut resp, info);
            }
            resp
        }
    }
}

#[allow(clippy::result_large_err)]
// `RelayFailure` 承载完整上游响应与诊断上下文，装箱会丢掉「一次就能定位」的可读性。
/// 改写 + 中继一趟（供首次尝试与降级重试共用）。
#[allow(clippy::too_many_arguments)]
async fn run(
    state: &GatewayState,
    region: Region,
    raw: &str,
    model: &str,
    conversation_id: Option<String>,
    turn_key: Option<&str>,
    inbound_request_id: Option<&str>,
    trace_id: Option<String>,
    // ★ issue #76：调用方的 API Key（`None` = 无 Key 的本地/测试调用 ⇒ 不判配额、不记账）。
    key: Option<&crate::apikey::KeyActor>,
) -> Result<RelayOutcome, relay::RelayFailure> {
    let prepared = relay::prepare_body(
        state,
        region,
        raw,
        "",
        conversation_id.as_deref(),
        turn_key,
        inbound_request_id,
    )
    .await;

    relay::relay(
        state,
        RelayRequest {
            openai_shape: false,
            region,
            kind: RelayKind::Llm,
            model: model.to_string(),
            prepared_body: prepared.body,
            sanitized: prepared.sanitized,
            conversation_request_id: prepared.conversation_request_id,
            conversation_id,
            trace_id,
            key_policy: key.map(|actor| actor.policy.clone()),
            key_id: key.as_deref().map(|actor| actor.key_id.clone()),
        },
    )
    .await
}

/// 读取请求头（去空白；空值视为未提供）。
fn header_of(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Responses 会话键：显式会话标识优先，Codex 的 `prompt_cache_key` 兜底。
fn session_key_of(body: &Value, headers: &HeaderMap) -> Option<String> {
    session_headers::session_key_of(body, headers)
        .or_else(|| crate::protocol::responses::session_identity_of(body).map(str::to_string))
}

fn session_key_for_request(body: &Value, headers: &HeaderMap, chat_body: &Value) -> Option<String> {
    session_key_of(body, headers).or_else(|| session_headers::chat_content_identity(chat_body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prompt_cache_key_is_used_when_no_session_id_is_present() {
        let body = json!({"prompt_cache_key": "codex-session-cache-key"});
        assert_eq!(
            session_key_of(&body, &HeaderMap::new()).as_deref(),
            Some("codex-session-cache-key")
        );
    }

    #[test]
    fn explicit_session_header_precedes_prompt_cache_key() {
        let body = json!({"prompt_cache_key": "codex-session-cache-key"});
        let mut headers = HeaderMap::new();
        headers.insert("x-session-id", "explicit-session".parse().unwrap());
        assert_eq!(
            session_key_of(&body, &headers).as_deref(),
            Some("explicit-session")
        );
    }

    #[test]
    fn responses_without_session_id_fall_back_to_converted_chat_identity() {
        let body = json!({
            "instructions": "Project A instructions",
            "input": "Fix the failing test"
        });
        let upstream = to_upstream_request(&body);
        assert!(
            session_key_for_request(&body, &HeaderMap::new(), &upstream).is_some(),
            "Responses input must provide a stable identity after conversion to chat messages"
        );
    }
}
