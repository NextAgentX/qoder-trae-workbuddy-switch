//! API Key 供应商 driver：协议矩阵 / 模型映射 / 代理 / SSE 透传与转换 / usage 记账 / 统一错误码。
//!
//! 设计依据：`docs/specs/GATEWAY-ALL-SOURCES.md` §6.4（供应商来源）+ §7（协议矩阵）。
//!
//! 与其它来源的区别：供应商是**单凭据**直连（一个 `ProviderRuntime` 一个上游 key），
//! 不做账号轮换、不做冷却；401/403 直接映射为 `provider_unauthorized`，其余上游失败
//! 映射为 `provider_upstream_error`。

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use buddy_switch_core::modules::config;
use buddy_switch_core::modules::gateway_sources::{SourceKind, SourceRef, SourceSpec};
use buddy_switch_core::modules::providers::{
    self, ModelProxyChoice, ProviderRuntime, ProviderSlot,
};
use buddy_switch_core::modules::upstream_providers::UpstreamAdapter;
use buddy_switch_core::modules::upstream_relay::{self, RelayProtocol};
use futures_util::{stream, Stream, StreamExt};
use serde_json::{json, Value};

use crate::apikey::KeyActor;
use crate::key_budget::ProviderKeyReservation;
use crate::protocol::anthropic as anthropic_proto;
use crate::protocol::openai::CompletionAccumulator;
use crate::protocol::responses as responses_proto;
use crate::unified::state::UnifiedGatewayState;
use super::stream_convert::{is_done_event, parse_sse_event, OpenAiStreamTranslator};
use super::{
    bill_after_provider_response, record_source_decision, usage_from_json, InboundProtocol,
    ProviderBilling, SourceError, SourceResult, UsageTokens,
};

/// 上游协议线（与入站协议正交；决策矩阵见 [`plan_protocol`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpstreamWire {
    /// OpenAI Chat Completions。
    Chat,
    /// OpenAI Responses。
    Responses,
    /// Anthropic Messages。
    Anthropic,
    /// Gemini（由核心 `upstream_relay` 决策 URL / 头）。
    Gemini,
}

/// 一次中继的协议决策结果：走哪条上游线、是否命中槽位。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Plan {
    upstream: UpstreamWire,
    /// 槽位键（`"anthropic"` / `"responses"`）；`None` = 走主记录。
    slot_key: Option<String>,
}

impl Plan {
    fn slot<'a>(&self, rt: &'a ProviderRuntime) -> Option<&'a ProviderSlot> {
        self.slot_key.as_ref().and_then(|k| rt.slots.get(k.as_str()))
    }
}

/// 统一入口主 relay：解析 `spec` 指向的供应商，查台账后委托 [`relay_runtime`]。
pub async fn relay(
    state: &UnifiedGatewayState,
    spec: &SourceSpec,
    inbound: InboundProtocol,
    headers: &HeaderMap,
    body: Bytes,
    bare: &str,
    actor: &KeyActor,
) -> SourceResult {
    let SourceRef::Provider { provider_id } = &spec.source else {
        return Err(SourceError::new(
            StatusCode::NOT_FOUND,
            "invalid_request_error",
            "provider_not_found",
            "来源不是 API Key 供应商",
        ));
    };
    let Some(rt) = providers::runtime(provider_id) else {
        return Err(SourceError::new(
            StatusCode::NOT_FOUND,
            "invalid_request_error",
            "provider_not_found",
            format!("供应商「{provider_id}」不存在或已被删除"),
        ));
    };
    if !rt.enabled {
        return Err(SourceError::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "provider_disabled",
            format!("供应商「{provider_id}」已停用"),
        ));
    }
    relay_runtime(state, &rt, inbound, headers, body, bare, actor).await
}

/// 按**调用方给定的运行时快照**中继（独立端口薄壳 / 测试夹具复用）。
///
/// 与 [`relay`] 的唯一区别：不读 `providers` 台账，协议矩阵、模型映射、代理、
/// SSE 转换、usage 记账与错误码映射全部一致。
pub async fn relay_runtime(
    state: &UnifiedGatewayState,
    rt: &ProviderRuntime,
    inbound: InboundProtocol,
    headers: &HeaderMap,
    body: Bytes,
    bare: &str,
    actor: &KeyActor,
) -> SourceResult {
    let body_json: Value = serde_json::from_slice(&body).map_err(|_| {
        SourceError::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "invalid_body",
            "请求体不是合法 JSON",
        )
    })?;
    // P4 `accountPool.*`：供应商配置了账号池（`accountPool.agentId` 非空）时，委派给账号池转发
    // （账号池选号 / 并发与花费封顶 / 账号代理 / autoSwitch / keepLogin 见 `sources/upstream.rs`）。
    if let Some(pool) = rt.account_pool.as_ref().filter(|pool| {
        pool.agent_id
            .as_deref()
            .map(str::trim)
            .is_some_and(|id| !id.is_empty())
    }) {
        return super::upstream::relay_provider_pool(state, rt, pool, inbound, headers, body, bare, actor)
            .await;
    }
    let client_tag = headers.get("user-agent").and_then(|v| v.to_str().ok());
    let model_label = requested_model_label(bare, &body_json);
    let _ = client_tag;
    let attempts = [(rt.id.clone(), "single")];
    let record_failure = |model: &str| {
        record_source_decision(
            &decision_spec(rt),
            model,
            &attempts,
            None,
            Some(actor),
        );
    };
    let plan = match plan_protocol(rt, inbound) {
        Ok(plan) => plan,
        Err(error) => {
            record_failure(&model_label);
            return Err(error);
        }
    };
    // 模型名两个口径：
    // - `model_label`：**请求侧**的模型名（用户请求的别名；bare 优先，否则请求体 model）——
    //   用于计费定价、决策台账、回包 / 流式 chunk 的 `model` 字段（对外口径）；
    // - `upstream_model`：经 `model_filters.mappings` 反查后的**上游 id**——只用于上游请求体。
    let upstream_model = resolve_model(rt, bare, &body_json);
    // P4 `limits.maxImages`：单请求图片上限（Some(0) = 不允许任何图片；None = 不限）。
    if let Some(max_images) = rt.limits.as_ref().and_then(|limits| limits.max_images) {
        let images = crate::provider_policy::count_request_images(&body_json);
        if images > max_images {
            record_failure(&model_label);
            return Err(SourceError::new(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                "provider_image_limit_exceeded",
                format!(
                    "供应商 `{}` 单请求图片上限为 {max_images} 张，本次请求包含 {images} 张。",
                    rt.id
                ),
            ));
        }
    }

    // P5 `quota.budget`：供应商月度预算前检（读共享账本供应商级汇总 `provider:{id}` 本月花费；
    // 预算 <= 0 / 未设视为不限；已用 >= 预算 ⇒ 429 拒绝，不向上游发送）。
    if let Some(budget) = rt
        .quota
        .as_ref()
        .and_then(|q| q.budget)
        .filter(|b| b.is_finite() && *b > 0.0)
    {
        let (_, month_spent, _) = state.budget.provider_spent(&rt.id);
        if month_spent >= budget {
            record_failure(&model_label);
            return Err(SourceError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limit_error",
                "provider_budget_exhausted",
                format!(
                    "供应商 `{}` 本月已用 ${:.4} 达到预算上限 ${:.4}（quota.budget）。",
                    rt.id, month_spent, budget
                ),
            ));
        }
    }

    let slot = plan.slot(rt);
    let api_key = slot_api_key(rt, slot);
    // P4 `request.streamOff`：强制非流式（既不请求 SSE，上游请求体也写 `stream=false`）。
    let request_cfg = rt.request.as_ref();
    let stream_off = request_cfg.and_then(|r| r.stream_off).unwrap_or(false);
    let want_stream = body_json
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        && !stream_off;

    let (url, mut upstream_body) =
        match plan_upstream(rt, &plan, inbound, &body_json, &upstream_model, want_stream) {
            Ok(planned) => planned,
            Err(error) => {
                record_failure(&model_label);
                return Err(error);
            }
        };
    // P4 `request.codexAsSent`：Codex（Responses 入站 → Responses 上游）请求原样发送，仅换 `model`；
    // 命中时跳过后面的网关附加整形（extraBody / streamOff / effort / additionalTools / request.* 整形）。
    let codex_as_sent_body = if plan.upstream == UpstreamWire::Responses {
        crate::provider_request::codex_as_sent_body(&body_json, &upstream_model, request_cfg)
    } else {
        None
    };
    let codex_as_sent = codex_as_sent_body.is_some();
    if let Some(raw) = codex_as_sent_body {
        upstream_body = raw;
    }
    if !codex_as_sent {
        // P4 `request.extraBody`：附加 / 覆盖上游请求体字段（`model` / `stream` 由网关管控，不被覆盖）。
        if let Some(cfg) = request_cfg.filter(|cfg| !cfg.extra_body.is_empty()) {
            crate::provider_policy::apply_extra_body(&mut upstream_body, Some(&cfg.extra_body));
        }
        if stream_off {
            if let Some(object) = upstream_body.as_object_mut() {
                if object.contains_key("stream") {
                    object.insert("stream".to_string(), Value::Bool(false));
                }
            }
        }
        // P4 `catalog.effortOverrides`（模型思考档覆盖）与 `request.additionalTools`（附加工具声明）。
        apply_catalog_and_tool_overrides(rt, request_cfg, &model_label, &upstream_model, &mut upstream_body);
        // P4 `request.*` 出站整形（searches / nativeCompaction / imageFilesOff / promptAsWritten）。
        crate::provider_request::apply_searches_tools(&body_json, &mut upstream_body, request_cfg);
        crate::provider_request::apply_native_compaction(
            &body_json,
            &mut upstream_body,
            plan.upstream == UpstreamWire::Responses,
            request_cfg,
        );
        crate::provider_request::apply_image_files_off(&mut upstream_body, request_cfg);
        crate::provider_request::apply_prompt_sanitize(&mut upstream_body, request_cfg);
    }

    // Prompt cache 断点注入（移植 cc-switch `cache_injector.rs`）：仅 Anthropic 出站协议，
    // 且需用户显式开启 `cache_injection`；放在所有出站整形之后，避免被后续改写覆盖。
    if plan.upstream == UpstreamWire::Anthropic
        && !codex_as_sent
        && state.config_snapshot().await.cache_injection
    {
        crate::cache_inject::inject(&mut upstream_body);
    }

    // 单模型代理按**用户请求的模型名（别名）**查表：`model_proxies` 的键是用户在供应商
    // 页面对模型清单看到的名字，不是映射后的上游 id。
    let client = match build_client(rt, &model_label) {
        Ok(client) => client,
        Err(error) => {
            record_failure(&model_label);
            return Err(error);
        }
    };
    // 来源级 + 账号级（此处供应商即单账号）并发 / RPM 排队闸，与 Upstream 共用同一套实现。
    // P4 `limits.*` + `failover.*`：供应商级覆盖网关全局（未设项继承全局；`queueWaitMs` 同口径）。
    let client_cfg = state.config_snapshot().await;
    let limits = crate::provider_policy::effective_limits_with_failover(
        rt.limits.as_ref(),
        rt.failover.as_ref(),
        &crate::provider_policy::GlobalLimits::from_config(&client_cfg),
    );
    // P4 `limits.queueLimit`：排队等待者上限（超限立刻拒绝，不再等满 queueWaitMs）。
    let queue_limit = limits.queue_limit.map(|n| n as usize);
    let wait = Duration::from_millis(limits.queue_wait_ms.max(1));
    let throttle_started = std::time::Instant::now();
    let throttle_outcome: Result<(super::throttle::ThrottlePermit, super::throttle::ThrottlePermit), String> = async {
        let source_permit = super::throttle::acquire_bounded(
            &format!(
                "prov|src|{}|c{}|r{}",
                rt.id, limits.max_concurrency, limits.max_rpm
            ),
            limits.max_concurrency,
            limits.max_rpm,
            wait,
            queue_limit,
        )
        .await?;
        let account_permit = super::throttle::acquire_bounded(
            &format!(
                "prov|acct|{}|c{}|r{}",
                rt.id, limits.account_concurrency, limits.account_max_rpm
            ),
            limits.account_concurrency,
            limits.account_max_rpm,
            wait,
            queue_limit,
        )
        .await?;
        Ok((source_permit, account_permit))
    }
    .await;
    let queue_ms = crate::timing::round_tenth(throttle_started.elapsed().as_secs_f64() * 1000.0);
    let _throttle_permits = match throttle_outcome {
        Ok(permits) => permits,
        Err(reason) => {
            // C8：并发 / RPM 闸排队超时是**我们自己的闸**，不是上游失败 —— 不计失败、不冷却。
            return Err(SourceError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limit_error",
                "source_rate_limited",
                format!("供应商 `{}` 排队超时（{reason}），请稍后再试。", rt.id),
            ));
        }
    };

    // P5 多 Key 池：槽位自带独立 key 时不混池；否则按权重 / 冷却 / 主 key 兜底排序逐个尝试。
    let slot_has_own_key = slot
        .and_then(|slot| slot.api_key.as_deref())
        .map(str::trim)
        .is_some_and(|key| !key.is_empty());
    let key_namespace = super::key_pool::routing_namespace(&rt.id);
    // P4 `request.pinUpstream`：固定首个候选 Key（不轮换）；`limits.maxAccounts`：候选 Key 截断。
    let pin_upstream = crate::provider_request::pin_upstream_enabled(request_cfg);
    let mut key_candidates: Vec<String> = select_key_candidates_for_request(
        rt,
        slot_has_own_key,
        &api_key,
        &model_label,
        &upstream_model,
        protocol_slot_token(plan.upstream),
        limits.max_accounts,
        pin_upstream,
    )?;
    // P4 `keys.caps.dailyAmount / monthlyAmount / keys.spendCap` + P5 `quota.keySpendCaps`：前检
    // （后记账见 `bill_after_provider_response`）。`quota.keySpendCaps` 以 Key 归因名（id/name/key-N）
    // 匹配，大小写不敏感；cap > 0 且本月已用 >= cap 视为超限（cap <= 0 / 未配 = 不限，与 budget_status 同口径）。
    let quota_key_caps = rt
        .quota
        .as_ref()
        .map(|q| &q.key_spend_caps)
        .filter(|caps| !caps.is_empty());
    let candidates_before_budget = key_candidates.len();
    key_candidates.retain(|key| {
        let caps = super::key_pool::key_spend_caps(&rt.keys, key);
        let key_ref = super::key_pool::key_attribution_id(&rt.id, &rt.keys, key);
        if !state.budget.provider_key_within_caps(&rt.id, &key_ref, &caps) {
            return false;
        }
        if let Some(caps_map) = quota_key_caps {
            let quota_cap = caps_map.get(&key_ref).copied().or_else(|| {
                caps_map
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(&key_ref))
                    .map(|(_, cap)| *cap)
            });
            if let Some(cap) = quota_cap.filter(|cap| cap.is_finite() && *cap > 0.0) {
                let (_, month_spent, _) =
                    state.budget.provider_key_spent_with_reserved(&rt.id, &key_ref);
                if month_spent >= cap {
                    return false;
                }
            }
        }
        true
    });
    if key_candidates.is_empty() && candidates_before_budget > 0 {
        record_failure(&model_label);
        return Err(SourceError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limit_error",
            "provider_key_budget_exhausted",
            format!(
                "供应商 `{}` 的 API Key 均已达到金额封顶（dailyAmount / monthlyAmount / spendCap / quota.keySpendCaps）。",
                rt.id
            ),
        ));
    }

    // P4 `failover.affinityTtlMs` + `limits.maxSessions`：按会话把上次成功的 Key 排到最前。
    let sticky_session = crate::session_headers::session_key_of(&body_json, headers);
    let sticky_binding_key = sticky_session
        .as_ref()
        .map(|session| format!("prov|{}|{}", rt.id, session));
    // P4 `failover.affinityTtlMs` 优先，未设回落网关全局 `sticky_ttl_ms`（`limits.maxSessions` 为每 Key 会话上限）。
    let sticky_ttl_ms = crate::provider_policy::effective_affinity_ttl_ms(
        rt.failover.as_ref(),
        Some(client_cfg.sticky_ttl_ms.max(0) as u64),
    )
    .map(|ms| ms as i64);
    let max_sessions = limits.max_sessions.map(|n| n as usize);
    if let (Some(binding_key), true) = (sticky_binding_key.as_deref(), key_candidates.len() > 1) {
        let bound = provider_sticky()
            .lock()
            .ok()
            .and_then(|table| {
                table
                    .get(binding_key, buddy_switch_core::modules::config::now_ms())
                    .map(str::to_string)
            });
        if let Some(bound) = bound {
            if bound != key_candidates[0] {
                if let Some(pos) = key_candidates.iter().position(|key| *key == bound) {
                    let key = key_candidates.remove(pos);
                    key_candidates.insert(0, key);
                }
            }
        }
    }

    let mut upstream: Option<reqwest::Response> = None;
    // P4 `limits.quotaRestSec / quotaResetAt / restCap / limitRestOff`：失败 Key 冷却策略。
    let rest_policy = super::key_pool::RestPolicy {
        rest_ms: limits.rest_ms,
        rest_off: limits.rest_off,
        quota_reset_at: limits.quota_reset_at,
        rest_cap: limits.rest_cap,
    };
    let pass_headers = request_cfg.map(|cfg| cfg.pass_headers.as_slice()).unwrap_or(&[]);
    let pass_errors = request_cfg.and_then(|cfg| cfg.pass_errors).unwrap_or(false);
    let note_key_failure = |key: &str, now: i64, quota_exhausted: bool| {
        super::key_pool::note_failure_with_policy(
            &rt.id,
            key,
            now,
            quota_exhausted,
            &rest_policy,
        );
    };
    // P4 `failover.firstTokenTimeoutMs`：首个响应字节（响应头）超时 ⇒ 换下一把 Key。
    let first_token_timeout = limits
        .first_token_timeout_ms
        .filter(|ms| *ms > 0)
        .map(Duration::from_millis);
    // P4 `failover.patienceMs`：候选轮换尽后，在耐心期内继续换号重试（受轮数上限 8 约束）。
    let loop_started = buddy_switch_core::modules::config::now_ms();
    let patience_deadline =
        crate::provider_policy::patience_deadline_ms(loop_started, limits.patience_ms);
    let mut next_index = 0usize;
    let mut round = 0usize;
    let mut retryable_failures = 0usize;
    let mut last_error: Option<SourceError> = None;
    // 出站耗时拆解：最后一次成功尝试的上游耗时（ms）与总尝试次数。
    let mut last_upstream_ms = 0.0f64;
    let mut attempts_count = 0u32;
    // 记录最终成功的 Key（供 keys.id / keys.plan 计费归因）。
    let mut used_key: Option<String> = None;
    // P4 B8 在途金额预留：成功后移交给中继层，记账完成 / 失败 / 流中断时释放。
    let mut active_reservation: Option<ProviderKeyReservation> = None;
    // B3 拒绝学习：本次请求是否已经用过「去字段重试」机会（每请求最多一次）。
    let mut reject_retry_used = false;
    // B3 拒绝学习：上游 host（记忆键 = host + 模型族）+ 出站前按记忆剥离。
    let reject_host = reqwest::Url::parse(&url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_string))
        .unwrap_or_default();
    if !reject_host.is_empty() {
        crate::outbound::reject_learning::strip_learned_fields(
            &mut upstream_body,
            &reject_host,
            &model_label,
        );
    }
    'candidates: loop {
        if key_candidates.is_empty() {
            break;
        }
        if next_index >= key_candidates.len() {
            let can_retry = retryable_failures > 0
                && round < 8
                && patience_deadline
                    .map(|deadline| buddy_switch_core::modules::config::now_ms() < deadline)
                    .unwrap_or(false);
            if can_retry {
                round += 1;
                next_index = 0;
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue 'candidates;
            }
            break;
        }
        let candidate_key = &key_candidates[next_index];
        next_index += 1;
        let has_more_keys = next_index < key_candidates.len();
        let patience_left = patience_deadline
            .map(|deadline| buddy_switch_core::modules::config::now_ms() < deadline)
            .unwrap_or(false)
            && round < 8;
        let now = buddy_switch_core::modules::config::now_ms();
        // P4 `keys[].proxy`：该 Key 配了独立代理就建 / 取对应客户端；无效代理尝试下一把 Key。
        let key_client = match super::key_pool::key_proxy(&rt.keys, candidate_key) {
            Some(proxy_url) => match build_client_with_proxy(rt, &model_label, Some(&proxy_url)) {
                Ok(client) => client,
                Err(error) => {
                    super::routing::forget_drain(&key_namespace, candidate_key);
                    if has_more_keys || patience_left {
                        note_key_failure(candidate_key, now, false);
                        retryable_failures += 1;
                        last_error = Some(error);
                        continue;
                    }
                    record_failure(&model_label);
                    return Err(error);
                }
            },
            None => client.clone(),
        };
        // P4 `keys[].caps.maxConcurrency / maxRpm`：每 Key 独立并发 / RPM 闸（不配则该维不限）。
        let (key_conc, key_rpm) = super::key_pool::key_caps(&rt.keys, candidate_key);
        let _key_permit = if key_conc > 0 || key_rpm > 0 {
            let scope = super::key_pool::key_scope(&rt.id, candidate_key);
            match super::throttle::acquire_bounded(
                &format!("prov|key|{scope}|c{key_conc}|r{key_rpm}"),
                key_conc as usize,
                key_rpm,
                wait,
                queue_limit,
            )
            .await
            {
                Ok(permit) => Some(permit),
                Err(reason) => {
                    super::routing::forget_drain(&key_namespace, candidate_key);
                    // C8：Key 级并发 / RPM 排队超时同样是本地闸，不计为 Key 失败（不冷却）。
                    if has_more_keys || patience_left {
                        retryable_failures += 1;
                        last_error = Some(SourceError::new(
                            StatusCode::TOO_MANY_REQUESTS,
                            "rate_limit_error",
                            "source_rate_limited",
                            format!("供应商 `{}` 的 API Key 限流排队超时（{reason}），请稍后再试。", rt.id),
                        ));
                        continue;
                    }
                    record_failure(&model_label);
                    return Err(SourceError::new(
                        StatusCode::TOO_MANY_REQUESTS,
                        "rate_limit_error",
                        "source_rate_limited",
                        format!("供应商 `{}` 的 API Key 限流排队超时（{reason}），请稍后再试。", rt.id),
                    ));
                }
            }
        } else {
            None
        };
        super::routing::record_use(&key_namespace, candidate_key);
        // P4 B8 在途预留（最小版）：发上游前按估算成本给该候选 Key 占一笔金额，
        // 同 Key 并发请求的封顶前检会看到 `spent + reserved`，避免同时通过后一起超卖。
        // 未知 / 免费模型估算为 0 ⇒ 不预留；失败 / 换 Key 时随 `Drop` 自动释放。
        let candidate_key_ref =
            super::key_pool::key_attribution_id(&rt.id, &rt.keys, candidate_key);
        let has_amount_cap = {
            let caps = super::key_pool::key_spend_caps(&rt.keys, candidate_key);
            caps.daily_amount.is_some()
                || caps.monthly_amount.is_some()
                || caps.spend_cap.is_some()
        } || quota_key_caps
            .map(|caps_map| {
                caps_map
                    .get(&candidate_key_ref)
                    .copied()
                    .or_else(|| {
                        caps_map
                            .iter()
                            .find(|(name, _)| name.eq_ignore_ascii_case(&candidate_key_ref))
                            .map(|(_, cap)| *cap)
                    })
                    .filter(|cap| cap.is_finite() && *cap > 0.0)
                    .is_some()
            })
            .unwrap_or(false);
        let reservation = if has_amount_cap {
            let reservation_rate = effective_price_rate(
                rt,
                &model_label,
                &upstream_model,
                Some(&candidate_key_ref),
                Some(upstream_wire_api(plan.upstream)),
                now,
            );
            let estimate = super::estimate_provider_request_cost_usd(
                state,
                &model_label,
                &body_json,
                reservation_rate,
            );
            state
                .budget
                .reserve_provider_key_cost(&rt.id, &candidate_key_ref, estimate)
        } else {
            None
        };
        // B2 onProvider / onAccount：每次上游尝试各一次；空链零成本，Reject 按 onError 中断请求。
        if let Err(error) = super::run_attempt_hooks(
            &rt.id,
            &model_label,
            next_index.saturating_sub(1) as u32,
            &candidate_key_ref,
            inbound.path(),
        )
        .await
        {
            super::routing::forget_drain(&key_namespace, candidate_key);
            record_failure(&model_label);
            return Err(error);
        }
        let send_started = std::time::Instant::now();
        attempts_count = attempts_count.saturating_add(1);
        // P6 `transport.addresses`：主 base 请求连接失败时按序尝试备用根 URL（替换原 base 前缀）；
        // HTTP 错误状态属于 Ok(resp)，不切换。
        let mut attempt_urls: Vec<String> = vec![url.clone()];
        if let Some(transport) = rt.transport.as_ref() {
            for root in &transport.addresses {
                if let Some(alt_url) = replace_base_prefix(&url, &slot_base(rt, slot), root) {
                    if !attempt_urls.contains(&alt_url) {
                        attempt_urls.push(alt_url);
                    }
                }
            }
        }
        let mut send_outcome: Result<reqwest::Response, String> = Err(String::new());
        for (attempt_index, target_url) in attempt_urls.iter().enumerate() {
            let mut req = key_client.post(target_url);
            req = apply_headers(
                req,
                plan.upstream,
                candidate_key,
                slot,
                rt.request_headers.as_ref(),
                rt.user_agent.as_deref(),
                pass_headers,
                Some(headers),
            );
            if want_stream {
                req = req.header(reqwest::header::ACCEPT, "text/event-stream");
            }
            // P4 `failover.firstTokenTimeoutMs`：对「发出请求 → 收到响应头」设超时，超时换下一把 Key。
            let outcome: Result<reqwest::Response, String> = match first_token_timeout {
                Some(limit) => {
                    match tokio::time::timeout(limit, req.json(&upstream_body).send()).await {
                        Ok(Ok(resp)) => Ok(resp),
                        Ok(Err(error)) => Err(error.to_string()),
                        Err(_) => Err(format!(
                            "首字超时（{}ms 内未收到上游响应）",
                            limit.as_millis()
                        )),
                    }
                }
                None => req
                    .json(&upstream_body)
                    .send()
                    .await
                    .map_err(|error| error.to_string()),
            };
            let is_last_attempt = attempt_index + 1 >= attempt_urls.len();
            if outcome.is_err() && !is_last_attempt {
                continue;
            }
            send_outcome = outcome;
            break;
        }
        match send_outcome {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    // P4 `transport.serverPin`：校验上游 leaf 证书 DER 的 SHA-256 指纹（读不到证书也拒绝）。
                    if let Some(raw_pin) = rt.transport.as_ref().and_then(|t| t.server_pin.as_deref()) {
                        let pinned = match crate::upstream_tls::parse_server_pin(Some(raw_pin)) {
                            Ok(pin) => pin,
                            Err(reason) => {
                                super::routing::forget_drain(&key_namespace, candidate_key);
                                record_failure(&model_label);
                                return Err(SourceError::new(
                                    StatusCode::BAD_GATEWAY,
                                    "upstream_error",
                                    "provider_upstream_error",
                                    format!("供应商 `{}` 的 serverPin 配置非法：{reason}", rt.id),
                                ));
                            }
                        };
                        if let Some(pin) = pinned {
                            if let Err(reason) =
                                crate::upstream_tls::check_response_server_pin(&resp, &pin)
                            {
                                super::routing::forget_drain(&key_namespace, candidate_key);
                                record_failure(&model_label);
                                return Err(SourceError::new(
                                    StatusCode::BAD_GATEWAY,
                                    "upstream_error",
                                    "provider_upstream_error",
                                    format!("供应商 `{}` 的 serverPin 校验失败：{reason}", rt.id),
                                ));
                            }
                        }
                    }
                    super::key_pool::note_success(&rt.id, candidate_key);
                    super::routing::record_latency(
                        &key_namespace,
                        candidate_key,
                        send_started.elapsed().as_millis() as i64,
                    );
                    used_key = Some(candidate_key.clone());
                    active_reservation = reservation;
                    last_upstream_ms = crate::timing::round_tenth(
                        send_started.elapsed().as_secs_f64() * 1000.0,
                    );
                    upstream = Some(resp);
                    break;
                }
                let upstream_headers = resp.headers().clone();
                let bytes = resp.bytes().await.unwrap_or_default();
                // P4 `request.passErrors`：错误原样透传（不换 Key / 不冷却 / 不归一化错误体）。
                if pass_errors {
                    super::routing::forget_drain(&key_namespace, candidate_key);
                    record_failure(&model_label);
                    return Ok(crate::error::provider_passthrough_response(
                        status,
                        &upstream_headers,
                        &bytes,
                        inbound,
                    ));
                }
                let text = String::from_utf8_lossy(&bytes).to_string();
                // B3 拒绝学习：400 指出不支持字段 ⇒ 剥离该字段 → 同 Key 重试一次 → 进程内记忆。
                // passErrors 是「错误原样透传」语义，不做重试。
                if !pass_errors
                    && status == StatusCode::BAD_REQUEST
                    && !reject_retry_used
                    && !reject_host.is_empty()
                {
                    if let Some(fields) = crate::outbound::reject_learning::learn_from_rejection(
                        &reject_host,
                        &model_label,
                        &upstream_body,
                        &text,
                    ) {
                        if crate::outbound::reject_learning::strip_fields(
                            &mut upstream_body,
                            &fields,
                        ) > 0
                        {
                            reject_retry_used = true;
                            super::routing::forget_drain(&key_namespace, candidate_key);
                            // 同一把 Key 再试一次（不消耗候选轮换次数）。
                            next_index = next_index.saturating_sub(1);
                            continue;
                        }
                    }
                }
                let (error_status, kind, code) = classify_upstream_status(status.as_u16());
                let snippet = crate::error::truncate_with_marker(text.trim(), 512);
                let message = format!("供应商上游返回 {status}：{snippet}");
                let (norm_status, norm_kind, norm_code, norm_message) =
                    super::normalize_source_error(error_status, kind, code, &message);
                let final_code = if norm_code == "dynamic" { code.to_string() } else { norm_code.to_string() };
                let retryable = matches!(status.as_u16(), 401 | 403 | 429) || status.is_server_error();
                super::routing::forget_drain(&key_namespace, candidate_key);
                if retryable && (has_more_keys || patience_left) {
                    // P4 `limits.quotaResetAt`：配额耗尽（402/429）时冷却到配额重置时刻。
                    note_key_failure(
                        candidate_key,
                        now,
                        matches!(status.as_u16(), 402 | 429),
                    );
                    retryable_failures += 1;
                    last_error = Some(SourceError::new(
                        norm_status,
                        norm_kind,
                        final_code.to_string(),
                        norm_message.clone(),
                    ));
                    continue;
                }
                record_failure(&model_label);
                return Err(SourceError::new(
                    norm_status,
                    norm_kind,
                    final_code,
                    norm_message,
                ));
            }
            Err(message) => {
                super::routing::forget_drain(&key_namespace, candidate_key);
                if has_more_keys || patience_left {
                    note_key_failure(candidate_key, now, false);
                    retryable_failures += 1;
                    last_error = Some(SourceError::new(
                        StatusCode::BAD_GATEWAY,
                        "upstream_error",
                        "provider_upstream_error",
                        format!("连接供应商上游失败：{message}"),
                    ));
                    continue;
                }
                record_failure(&model_label);
                return Err(SourceError::new(
                    StatusCode::BAD_GATEWAY,
                    "upstream_error",
                    "provider_upstream_error",
                    format!("连接供应商上游失败：{message}"),
                ));
            }
        }
    }
    let upstream = match upstream {
        Some(response) => response,
        None => {
            record_failure(&model_label);
            if let Some(error) = last_error {
                return Err(error);
            }
            return Err(SourceError::new(
                StatusCode::BAD_GATEWAY,
                "upstream_error",
                "provider_upstream_error",
                "供应商没有可用的 API Key",
            ));
        }
    };
    // P4 `failover.affinityTtlMs` + `limits.maxSessions`：成功后写入会话粘性绑定（达上限则本次不绑）。
    if let (Some(binding_key), Some(used)) = (sticky_binding_key.as_deref(), used_key.as_deref()) {
        if let Ok(mut table) = provider_sticky().lock() {
            let _ = table.bind_with_limit(
                binding_key,
                used,
                buddy_switch_core::modules::config::now_ms(),
                sticky_ttl_ms,
                max_sessions,
            );
        }
    }

    let content_type = upstream
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let upstream_is_sse = content_type.contains("text/event-stream");

    // P4 `pricing.*` × `catalog.priceOverrides`：单次请求成本倍率。
    // P6：用最终成功 Key 的 key_ref 与请求 API 类型（plan.upstream → chat/responses/anthropic/gemini）
    // 参与 keyPriceRates / endpointPriceRates / topUpRate×keyRateFactors 优先级计算。
    let used_key_ref = used_key
        .as_deref()
        .map(|key| super::key_pool::key_attribution_id(&rt.id, &rt.keys, key));
    let price_rate = effective_price_rate(
        rt,
        &model_label,
        &upstream_model,
        used_key_ref.as_deref(),
        Some(upstream_wire_api(plan.upstream)),
        buddy_switch_core::modules::config::now_ms(),
    );
    // P4 `keys.id / keys.plan / pricing.billing`：计费归因（用最终成功的 Key 计算）。
    let used_key_plan = used_key
        .as_deref()
        .and_then(|key| super::key_pool::key_plan(&rt.keys, key));
    let billing = ProviderBilling {
        provider_id: &rt.id,
        key_ref: used_key_ref.as_deref(),
        key_plan: used_key_plan.as_deref(),
        billing_mode: rt.pricing.as_ref().and_then(|p| p.billing.as_deref()),
    };
    let result = if want_stream && upstream_is_sse {
        relay_stream(
            state,
            actor,
            rt,
            inbound,
            &plan,
            &model_label,
            upstream,
            &body_json,
            Some(&rt.id),
            price_rate,
            &billing,
            active_reservation,
        )
        .await
    } else {
        relay_non_stream(
            state,
            actor,
            inbound,
            &plan,
            &model_label,
            upstream,
            &body_json,
            Some(&rt.id),
            price_rate,
            &billing,
            active_reservation,
        )
        .await
    };

    match result {
        Ok(mut response) => {
            // P4 `request.replyHeaders`：给回包追加固定响应头（不覆盖逐跳 / 长度头）。
            if let Some(cfg) = request_cfg.filter(|cfg| !cfg.reply_headers.is_empty()) {
                for (name, value) in &cfg.reply_headers {
                    if !crate::provider_policy::reply_header_value_ok(value) {
                        continue;
                    }
                    if let (Ok(name), Ok(value)) = (
                        HeaderName::from_bytes(name.as_bytes()),
                        HeaderValue::from_str(value),
                    ) {
                        response.headers_mut().insert(name, value);
                    }
                }
            }
            super::attach_decision_headers(&mut response, &attempts, Some(&rt.id));
            // 出站耗时拆解：排队（等槽位）+ 上游（发出 → 响应头），其余归网关自有。
            crate::timing::attach(
                &mut response,
                crate::timing::UpstreamTiming {
                    queue_ms,
                    upstream_ms: last_upstream_ms,
                    asks: attempts_count.max(1),
                },
            );
            record_source_decision(
                &decision_spec(rt),
                &model_label,
                &attempts,
                Some(&rt.id),
                Some(actor),
            );
            Ok(response)
        }
        Err(error) => {
            record_failure(&model_label);
            Err(error)
        }
    }
}

/// 供应商模型目录：静态 `models` 为空时实时拉取 `/models`（成功 TTL 10min，
/// 失败负缓存 60s，刷新失败保留上次成功；空结果视为直通、不缓存成「成功空目录」）。
const PROVIDER_MODELS_TTL_SUCCESS_MS: i64 = 10 * 60 * 1000;
const PROVIDER_MODELS_TTL_FAILURE_MS: i64 = 60 * 1000;
const PROVIDER_MODELS_FETCH_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone)]
struct ProviderModelsCacheEntry {
    fetched_at: i64,
    /// 最近一次成功拿到清单的时间（失败刷新保留旧值时仍指向真正的成功时间）。
    last_success_at: Option<i64>,
    models: Option<Vec<String>>,
    /// 最近一次刷新是否失败（失败但保留上次成功时，TTL 仍按失败负缓存 60s 算）。
    failed: bool,
}
type ProviderModelsCache = HashMap<String, ProviderModelsCacheEntry>;
static PROVIDER_MODELS_CACHE: OnceLock<Mutex<ProviderModelsCache>> = OnceLock::new();

fn fnv1a_text(text: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn provider_models_cache_key(rt: &ProviderRuntime) -> String {
    // model_filters 在拉取后应用，缓存的是过滤后的结果 ⇒ 过滤配置变化必须换 key。
    let filters = rt
        .model_filters
        .as_ref()
        .and_then(|filters| serde_json::to_string(filters).ok())
        .unwrap_or_default();
    format!(
        "{}|{}|{}|{}|{}|{:x}|{:x}",
        rt.id,
        rt.base_url.trim_end_matches('/'),
        rt.api_format,
        rt.models_url.as_deref().unwrap_or(""),
        rt.include_non_chat_models,
        fnv1a_text(&rt.api_key),
        fnv1a_text(&filters),
    )
}

fn provider_models_ttl(failed: bool) -> i64 {
    if failed {
        PROVIDER_MODELS_TTL_FAILURE_MS
    } else {
        PROVIDER_MODELS_TTL_SUCCESS_MS
    }
}

/// 直接改 `providers.json` 的缓存失效检测（不依赖宿主主动调用 `invalidate_models_cache`）。
///
/// 指纹 = 文件长度 + mtime 纳秒 + 内容 FNV 哈希；每次模型目录读取前比对，变化即清空全部
/// 供应商模型缓存（内容相同但 mtime 变化也会清，宁可多拉一次也不留旧目录）。
static PROVIDERS_LEDGER_FINGERPRINT: OnceLock<Mutex<Option<(u64, i64, u64)>>> = OnceLock::new();

fn providers_ledger_path() -> std::path::PathBuf {
    buddy_switch_core::modules::config::store_dir().join("providers.json")
}

/// 读取当前 `providers.json` 指纹（缺失 = `None`）。
fn providers_ledger_fingerprint() -> Option<(u64, i64, u64)> {
    let path = providers_ledger_path();
    let meta = std::fs::metadata(&path).ok()?;
    let bytes = std::fs::read(&path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos() as i64)
        .unwrap_or(0);
    Some((bytes.len() as u64, mtime, fnv1a_text(&String::from_utf8_lossy(&bytes))))
}

/// 检测 `providers.json` 是否被直接改动；改动则清空模型缓存并返回 `true`。
pub(crate) fn sync_models_cache_with_ledger() -> bool {
    let current = providers_ledger_fingerprint();
    let cell = PROVIDERS_LEDGER_FINGERPRINT.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().unwrap_or_else(|error| error.into_inner());
    if *guard == current {
        return false;
    }
    let had_previous = guard.is_some();
    *guard = current;
    if had_previous {
        invalidate_models_cache(None);
        true
    } else {
        false
    }
}

/// 清供应商模型目录缓存（供主动失效 / 测试使用；`None` 清全部）。
///
/// 正常配置变更（base / 格式 / models_url / key / filters）会因 cache key 变化自然失效；
/// 本函数给需要「同配置强制重拉」的宿主调用点保留。
pub fn invalidate_models_cache(provider_id: Option<&str>) {
    let cache = PROVIDER_MODELS_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = cache.lock() {
        if let Some(id) = provider_id {
            let prefix = format!("{id}|");
            guard.retain(|key, _| !key.starts_with(&prefix));
        } else {
            guard.clear();
        }
    }
}

/// 供应商模型目录快照（低 7）：来源标记与时间反映真实缓存状态。
#[derive(Debug, Clone, Default)]
pub struct ModelsCatalog {
    pub ids: Option<Vec<String>>,
    /// `builtin`（静态表）/ `live`（本次拉取）/ `cached`（命中缓存或上次成功值）/ `unavailable`。
    pub source: &'static str,
    pub fetched_at: Option<i64>,
    pub note: Option<String>,
}

/// 列出供应商对外可见的模型：静态表优先；为空时走 `models_url` 显式值 / 推导候选拉取并缓存。
pub async fn models(spec: &SourceSpec) -> Vec<String> {
    models_catalog(spec).await.ids.unwrap_or_default()
}

/// 带来源/时间/原因的模型目录快照。
pub async fn models_catalog(spec: &SourceSpec) -> ModelsCatalog {
    let _ = sync_models_cache_with_ledger();
    let unavailable = |note: &str| ModelsCatalog {
        ids: None,
        source: "unavailable",
        fetched_at: None,
        note: Some(note.to_string()),
    };
    let SourceRef::Provider { provider_id } = &spec.source else {
        return unavailable("来源不是 API Key 供应商");
    };
    let Some(rt) = providers::runtime(provider_id) else {
        return unavailable("供应商不存在或已被删除");
    };
    let static_models = models_of(&rt);
    if !static_models.is_empty() {
        return ModelsCatalog {
            ids: Some(static_models),
            source: "builtin",
            fetched_at: None,
            note: None,
        };
    }
    fetch_provider_models_catalog(&rt).await
}

fn apply_fetched_model_filters(rt: &ProviderRuntime, models: Vec<String>) -> Vec<String> {
    let mut out = providers::apply_model_filters(&models, rt.model_filters.as_ref());
    out.sort();
    out.dedup();
    out
}

async fn fetch_provider_models_catalog(rt: &ProviderRuntime) -> ModelsCatalog {
    let now = config::now_ms();
    let cache_key = provider_models_cache_key(rt);
    if let Some(entry) = PROVIDER_MODELS_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()
        .and_then(|guard| guard.get(&cache_key).cloned())
    {
        if now - entry.fetched_at < provider_models_ttl(entry.failed) {
            return match entry.models {
                Some(ids) => ModelsCatalog {
                    ids: Some(ids),
                    source: "cached",
                    fetched_at: entry.last_success_at.or(Some(entry.fetched_at)),
                    note: entry
                        .failed
                        .then(|| "供应商模型目录刷新失败，使用上次缓存".to_string()),
                },
                None => ModelsCatalog {
                    ids: None,
                    source: "unavailable",
                    fetched_at: None,
                    note: Some("供应商未提供模型清单（请在供应商页填写模型列表并刷新）".to_string()),
                },
            };
        }
    }

    let candidates = providers::models_url_candidates_for_format(
        &rt.base_url,
        rt.models_url.as_deref(),
        &rt.api_format,
    );
    let fetched = if candidates.is_empty() {
        None
    } else {
        fetch_provider_models_now(rt, &candidates).await
    };

    let previous = PROVIDER_MODELS_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()
        .and_then(|guard| guard.get(&cache_key).cloned());
    let previous_models = previous.as_ref().and_then(|entry| entry.models.clone());
    let previous_success = previous
        .as_ref()
        .and_then(|entry| entry.last_success_at.or(entry.models.as_ref().map(|_| entry.fetched_at)));

    let (catalog, entry) = match fetched {
        Some(ids) => (
            ModelsCatalog {
                ids: Some(ids.clone()),
                source: "live",
                fetched_at: Some(now),
                note: None,
            },
            ProviderModelsCacheEntry {
                fetched_at: now,
                last_success_at: Some(now),
                models: Some(ids),
                failed: false,
            },
        ),
        None => match previous_models {
            Some(ids) => (
                ModelsCatalog {
                    ids: Some(ids.clone()),
                    source: "cached",
                    fetched_at: previous_success,
                    note: Some("供应商模型目录刷新失败，使用上次缓存".to_string()),
                },
                ProviderModelsCacheEntry {
                    fetched_at: now,
                    last_success_at: previous_success,
                    models: Some(ids),
                    failed: true,
                },
            ),
            None => (
                ModelsCatalog {
                    ids: None,
                    source: "unavailable",
                    fetched_at: None,
                    note: Some("供应商未提供模型清单（请在供应商页填写模型列表并刷新）".to_string()),
                },
                ProviderModelsCacheEntry {
                    fetched_at: now,
                    last_success_at: None,
                    models: None,
                    failed: true,
                },
            ),
        },
    };
    if let Ok(mut guard) = PROVIDER_MODELS_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        guard.insert(cache_key, entry);
    }
    catalog
}

#[allow(dead_code)]
async fn fetch_provider_models(rt: &ProviderRuntime) -> Option<Vec<String>> {
    fetch_provider_models_catalog(rt).await.ids
}

async fn fetch_provider_models_now(rt: &ProviderRuntime, candidates: &[String]) -> Option<Vec<String>> {
    let client = build_client(rt, "").ok()?;
    let wire = main_wire(&rt.api_format);
    for url in candidates {
        let mut request = client.get(url);
        request = apply_headers(
            request,
            wire,
            &rt.api_key,
            None,
            rt.request_headers.as_ref(),
            rt.user_agent.as_deref(),
            &[],
            None,
        );
        request = request.header(reqwest::header::ACCEPT, "application/json");
        // 超时覆盖 send + 读 body 全过程（只卡 send 会被慢 body 拖到 180s client 超时）。
        let outcome = tokio::time::timeout(PROVIDER_MODELS_FETCH_TIMEOUT, async {
            match request.send().await {
                Ok(response) => {
                    let status = response.status();
                    let text = if status.is_success() {
                        response.text().await.ok()
                    } else {
                        None
                    };
                    Some((status, text))
                }
                Err(_) => None,
            }
        })
        .await;
        let Ok(Some((status, text))) = outcome else {
            return None;
        };
        if status.is_success() {
            let value: Value =
                serde_json::from_str(&text.unwrap_or_default()).unwrap_or(Value::Null);
            let parsed = providers::parse_models_response(&value, rt.include_non_chat_models);
            if parsed.is_empty() {
                // 空清单 ⇒ 视为「拿不到」（None，直通），不缓存成「成功的空目录」。
                return None;
            }
            let filtered = apply_fetched_model_filters(rt, parsed);
            return (!filtered.is_empty()).then_some(filtered);
        }
        // 404 / 405：端点路径不对，换下一个候选；其余状态码直接失败。
        if status.as_u16() != 404 && status.as_u16() != 405 {
            return None;
        }
    }
    None
}

// ─────────────────────────────── 协议决策（纯函数） ───────────────────────────────

fn main_wire(api_format: &str) -> UpstreamWire {
    match api_format {
        "openai-responses" => UpstreamWire::Responses,
        "anthropic" => UpstreamWire::Anthropic,
        "gemini" => UpstreamWire::Gemini,
        _ => UpstreamWire::Chat,
    }
}

/// 槽位是否「有意义」：`base_url` 或 `api_key` 任一非空才算（空槽位不参与优先匹配）。
fn slot_alive(slot: Option<&ProviderSlot>) -> bool {
    match slot {
        Some(slot) => {
            slot.base_url.as_deref().map(str::trim).map(|u| !u.is_empty()).unwrap_or(false)
                || slot.api_key.as_deref().map(str::trim).map(|k| !k.is_empty()).unwrap_or(false)
        }
        None => false,
    }
}

/// 协议矩阵决策（§6.2）：入站协议 × 主 `api_format` × 槽位优先 / 回退。
///
/// P5 补齐为满矩阵（3 入站 × 4 上游线）：Chat 作为内部枢纽协议，非原生组合经
/// 组合翻译（入站→Chat→上游；上游→Chat→入站）实现，不再拒绝。
///
/// | 入站 | 主 openai-chat | 主 anthropic | 主 gemini | 主 openai-responses |
/// |:--|:--|:--|:--|:--|
/// | Chat | 原生 chat | relay chat→anthropic | relay chat→gemini | 组合 chat→responses |
/// | Messages | 组合 messages→chat→上游 | 原生 anthropic（槽位 anthropic 优先） | 组合 messages→chat→gemini | 组合 messages→chat→responses |
/// | Responses | 组合 responses→chat→上游 | 组合 responses→chat→anthropic | 组合 responses→chat→gemini | 原生 responses（槽位 responses 优先） |
fn plan_protocol(rt: &ProviderRuntime, inbound: InboundProtocol) -> Result<Plan, SourceError> {
    let main = main_wire(&rt.api_format);
    let slot_plan = |slot_key: &str, wire: UpstreamWire| Plan {
        upstream: wire,
        slot_key: Some(slot_key.to_string()),
    };
    match inbound {
        InboundProtocol::Chat => Ok(Plan { upstream: main, slot_key: None }),
        InboundProtocol::Messages => {
            if slot_alive(rt.slots.get("anthropic")) {
                return Ok(slot_plan("anthropic", UpstreamWire::Anthropic));
            }
            Ok(Plan { upstream: main, slot_key: None })
        }
        InboundProtocol::Responses => {
            if slot_alive(rt.slots.get("responses")) {
                return Ok(slot_plan("responses", UpstreamWire::Responses));
            }
            Ok(Plan { upstream: main, slot_key: None })
        }
    }
}

#[allow(dead_code)]
fn unsupported_err(inbound: InboundProtocol, rt: &ProviderRuntime) -> SourceError {
    SourceError::new(
        StatusCode::BAD_REQUEST,
        "invalid_request_error",
        "source_protocol_unsupported",
        format!(
            "供应商「{}」不支持 {} 入站（主协议 {}）",
            rt.id,
            inbound.label(),
            rt.api_format
        ),
    )
}

// ─────────────────────────────── 模型 / 端点 / 头（纯函数） ───────────────────────────────

/// 别名 → 上游 id 解析：`bare` 非空优先，否则取请求体 `model`；过滤器把别名反查为上游 id。
/// 请求侧模型名（用户请求的别名口径）：`bare` 非空优先，否则回退请求体 `model`。
///
/// 计费定价 / 决策台账 / 回包与流式 chunk 的 `model` 字段一律用这个口径，
/// 映射后的上游 id 只写进上游请求体（见 [`resolve_model`]）。
fn requested_model_label(bare: &str, body: &Value) -> String {
    let bare = bare.trim();
    if !bare.is_empty() {
        bare.to_string()
    } else {
        body.get("model")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    }
}

fn resolve_model(rt: &ProviderRuntime, bare: &str, body: &Value) -> String {
    let requested = requested_model_label(bare, body);
    // P4 `catalog.aliases`（别名 → 真实模型 id）：先于旧 `modelFilters.mappings` 反查；
    // 未命中 / 目标为空则原样进入旧映射链（与 `ResolvedCatalog::resolve_alias` 同义）。
    let aliased = rt
        .catalog
        .as_ref()
        .and_then(|catalog| catalog.aliases.get(&requested))
        .map(|target| target.trim())
        .filter(|target| !target.is_empty())
        .map(str::to_string)
        .unwrap_or(requested);
    rt.model_filters
        .as_ref()
        .map(|f| f.resolve_request_model(&aliased))
        .unwrap_or(aliased)
}

/// P6：上游协议线 → `pricing.endpointPriceRates` 的 API 键名。
fn upstream_wire_api(wire: UpstreamWire) -> &'static str {
    match wire {
        UpstreamWire::Chat => "chat",
        UpstreamWire::Responses => "responses",
        UpstreamWire::Anthropic => "anthropic",
        UpstreamWire::Gemini => "gemini",
    }
}

/// P4/P6 单次请求成本倍率：
/// `base_price_rate`（`keyPriceRates[key_ref]` → `endpointPriceRates[api]` →
/// `topUpRate × keyRateFactors[key_ref]` → `priceRate`）× `rateWindows[now]`
/// 再乘 `catalog.priceOverrides[model]`（按请求侧模型名优先，其次解析后的上游模型名）。
/// 覆盖值为非有限 / 负数时按 1.0 忽略；总结果非有限 / 负数回落 1.0。
fn effective_price_rate(
    rt: &ProviderRuntime,
    model_label: &str,
    upstream_model: &str,
    key_ref: Option<&str>,
    api: Option<&str>,
    now_ms: i64,
) -> f64 {
    // P4 `pricing.countFree`：免费模型成本倍率按 0（token 用量仍照常记账）。
    if rt.pricing.as_ref().and_then(|p| p.count_free).unwrap_or(false) {
        return 0.0;
    }
    let base = crate::provider_policy::price_multiplier_with(rt.pricing.as_ref(), key_ref, api, now_ms);
    let override_rate = rt
        .catalog
        .as_ref()
        .and_then(|catalog| {
            catalog
                .price_overrides
                .get(model_label)
                .or_else(|| catalog.price_overrides.get(upstream_model))
        })
        .copied()
        .filter(|rate| rate.is_finite() && *rate >= 0.0)
        .unwrap_or(1.0);
    let total = base * override_rate;
    if total.is_finite() && total >= 0.0 {
        total
    } else {
        1.0
    }
}

/// P4 `catalog.effortOverrides` + `request.additionalTools`：出站请求体的策略改写（纯改写、可单测）。
///
/// - effort 覆盖：先按请求侧 `model_label` 再按 `upstream_model` 查 `catalog.effortOverrides`，
///   仅改写请求体已有的思考档字段（见 `provider_policy::apply_effort_override`）；
/// - 附加工具：把 `request.additionalTools` 并入 `tools[]`（同值不重复，非数组不改）。
fn apply_catalog_and_tool_overrides(
    rt: &ProviderRuntime,
    request_cfg: Option<&buddy_switch_core::modules::providers::ProviderRequest>,
    model_label: &str,
    upstream_model: &str,
    upstream_body: &mut Value,
) {
    if let Some(effort) = rt.catalog.as_ref().and_then(|catalog| {
        catalog
            .effort_overrides
            .get(model_label)
            .or_else(|| catalog.effort_overrides.get(upstream_model))
    }) {
        crate::provider_policy::apply_effort_override(upstream_body, effort);
    }
    if let Some(cfg) = request_cfg.filter(|cfg| !cfg.additional_tools.is_empty()) {
        crate::provider_policy::apply_additional_tools(upstream_body, &cfg.additional_tools);
    }
    if let Some(cfg) = request_cfg {
        crate::provider_policy::apply_flex_tier(upstream_body, cfg.flex.unwrap_or(false));
    }
}

/// 把上游协议线映射成 `keys[].protocol` 的槽位 token。
fn protocol_slot_token(wire: UpstreamWire) -> &'static str {
    match wire {
        UpstreamWire::Chat => "chat",
        UpstreamWire::Responses => "responses",
        UpstreamWire::Anthropic => "anthropic",
        UpstreamWire::Gemini => "gemini",
    }
}

/// 选出本次请求的候选 Key（P4 `keys[].models` / `keys[].protocol` 过滤；`keys[].proxy` 在发送循环里按 Key 生效）。
///
/// 槽位自带独立 key 时不进池、不受池过滤影响；池内 Key 全部被过滤时返回 400
/// `provider_no_eligible_key`，而「没配池 / 池为空」仍交给旧路径报 502「供应商没有可用的 API Key」。
// 生产路径改走 `select_key_candidates_for_request`（带 maxAccounts / pinUpstream）；此签名保留给既有单测。
#[allow(dead_code)]
fn select_key_candidates(
    rt: &ProviderRuntime,
    slot_has_own_key: bool,
    api_key: &str,
    model_label: &str,
    upstream_model: &str,
    protocol: &str,
) -> Result<Vec<String>, SourceError> {
    if slot_has_own_key {
        return Ok(vec![api_key.to_string()]);
    }
    let candidates = super::key_pool::candidates_for_request(
        &rt.id,
        &rt.keys,
        api_key,
        rt.routing.as_deref(),
        buddy_switch_core::modules::config::now_ms(),
        model_label,
        upstream_model,
        protocol,
    );
    if candidates.is_empty() && super::key_pool::has_enabled_pool_key(&rt.keys) {
        return Err(SourceError::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "provider_no_eligible_key",
            format!(
                "供应商 `{}` 没有符合模型 / 协议限制的可用 API Key（模型 {}，协议 {}）。",
                rt.id, model_label, protocol
            ),
        ));
    }
    Ok(candidates)
}

/// P4：`limits.maxAccounts`（候选 Key 截断）与 `request.pinUpstream`（固定首个候选 Key，不轮换）。
///
/// 语义沿用 [`select_key_candidates`]；仅当 `max_accounts` 非 0 / `pin_upstream` 为真时收窄候选集。
#[allow(clippy::too_many_arguments)]
fn select_key_candidates_for_request(
    rt: &ProviderRuntime,
    slot_has_own_key: bool,
    api_key: &str,
    model_label: &str,
    upstream_model: &str,
    protocol: &str,
    max_accounts: Option<u32>,
    pin_upstream: bool,
) -> Result<Vec<String>, SourceError> {
    if slot_has_own_key {
        return Ok(vec![api_key.to_string()]);
    }
    let candidates = super::key_pool::candidates_for_request_limited(
        &rt.id,
        &rt.keys,
        api_key,
        rt.routing.as_deref(),
        buddy_switch_core::modules::config::now_ms(),
        model_label,
        upstream_model,
        protocol,
        max_accounts,
    );
    if candidates.is_empty() && super::key_pool::has_enabled_pool_key(&rt.keys) {
        return Err(SourceError::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "provider_no_eligible_key",
            format!(
                "供应商 `{}` 没有符合模型 / 协议限制的可用 API Key（模型 {}，协议 {}）。",
                rt.id, model_label, protocol
            ),
        ));
    }
    let mut candidates = candidates;
    if pin_upstream && candidates.len() > 1 {
        // 本仓无 Cline providerOptions 之类的上游固定头，等价语义 = 固定第一个候选 Key（不轮换）。
        candidates.truncate(1);
    }
    Ok(candidates)
}

/// P4 `failover.affinityTtlMs` + `limits.maxSessions`：供应商 Key 会话粘性表。
static PROVIDER_KEY_STICKY: OnceLock<Mutex<crate::sticky::StickyTable>> = OnceLock::new();

fn provider_sticky() -> &'static Mutex<crate::sticky::StickyTable> {
    PROVIDER_KEY_STICKY.get_or_init(|| Mutex::new(crate::sticky::StickyTable::new(0)))
}

fn set_model(body: &mut Value, model: &str) {
    if let Some(object) = body.as_object_mut() {
        object.insert("model".to_string(), json!(model));
    }
}

fn slot_base(rt: &ProviderRuntime, slot: Option<&ProviderSlot>) -> String {
    slot.and_then(|s| s.base_url.as_deref())
        .filter(|u| !u.trim().is_empty())
        .unwrap_or(rt.base_url.as_str())
        .to_string()
}

fn slot_api_key(rt: &ProviderRuntime, slot: Option<&ProviderSlot>) -> String {
    slot.and_then(|s| s.api_key.as_deref())
        .filter(|k| !k.trim().is_empty())
        .unwrap_or(rt.api_key.as_str())
        .to_string()
}

/// 拼接上游端点：base 已含 `/v1` 不重复补；尾斜杠先裁掉；无 `/v1` 按协议常规补 `/v1`。
fn join_endpoint(base: &str, suffix: &str) -> String {
    let base = base.trim_end_matches('/');
    if base.is_empty() {
        return format!("/{}", suffix.trim_start_matches('/'));
    }
    if base.ends_with("/v1") || base.ends_with("/v1beta") {
        format!("{base}{suffix}")
    } else {
        format!("{base}/v1{suffix}")
    }
}

/// P6 `transport.addresses`：把请求 URL 的原 base 前缀替换为备用根 URL。
///
/// 例：url=`https://api.x.com/v1/chat/completions`、原 base=`https://api.x.com/v1`、
/// 备用根=`https://backup.x.com/v1` → `https://backup.x.com/v1/chat/completions`。
/// 原 base 不带 `/v1` 而 `join_endpoint` 补了 `/v1` 时，若备用根已自带 `/v1` 则不重复拼接。
fn replace_base_prefix(url: &str, primary_base: &str, alternate_root: &str) -> Option<String> {
    let primary = primary_base.trim().trim_end_matches('/');
    let alternate = alternate_root.trim().trim_end_matches('/');
    if primary.is_empty() || alternate.is_empty() {
        return None;
    }
    let rest = if let Some(rest) = url.strip_prefix(&format!("{primary}/")) {
        rest
    } else if url == primary {
        ""
    } else {
        return None;
    };
    let rest = if let Some(stripped) = rest.strip_prefix("v1/") {
        if alternate.ends_with("/v1") {
            stripped
        } else {
            rest
        }
    } else {
        rest
    };
    if rest.is_empty() {
        Some(alternate.to_string())
    } else {
        Some(format!("{alternate}/{rest}"))
    }
}

/// 鉴权头 / 自定义头 / UA 装配。**不**透传客户端的 `Authorization` / `x-api-key`。
///
/// 用 `HeaderMap::insert` 保证后写覆盖先写（槽位 `anthropic-version` / 自定义头能真正覆盖默认值；
/// `RequestBuilder::header` 是 append，会发出同名双头，服务端取第一个 ⇒ 覆盖失效）。
#[allow(clippy::too_many_arguments)]
fn apply_headers(
    req: reqwest::RequestBuilder,
    wire: UpstreamWire,
    api_key: &str,
    slot: Option<&ProviderSlot>,
    request_headers: Option<&BTreeMap<String, String>>,
    user_agent: Option<&str>,
    pass_headers: &[String],
    inbound_headers: Option<&HeaderMap>,
) -> reqwest::RequestBuilder {
    fn set(headers: &mut HeaderMap, name: &str, value: &str) {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            headers.insert(name, value);
        }
    }
    let mut headers = HeaderMap::new();
    if !api_key.is_empty() {
        match wire {
            UpstreamWire::Anthropic => {
                set(&mut headers, "x-api-key", api_key);
                set(&mut headers, "anthropic-version", "2023-06-01");
            }
            UpstreamWire::Gemini => {
                set(&mut headers, "x-goog-api-key", api_key);
            }
            UpstreamWire::Chat | UpstreamWire::Responses => {
                set(&mut headers, "Authorization", &format!("Bearer {api_key}"));
            }
        }
    }

    // 槽位参数 → 附加协议头（在默认鉴权头之后，可覆盖 `anthropic-version` 等）。
    if let Some(slot) = slot {
        for (name, value) in &slot.params {
            set(&mut headers, name, value);
        }
    }

    // 供应商自定义请求头。
    if let Some(custom) = request_headers {
        for (name, value) in custom {
            set(&mut headers, name, value);
        }
    }

    // P4 `request.passHeaders`：把客户端请求里**白名单内**的头透传给上游
    // （鉴权 / 逐跳 / 网关重算的头由 `pass_header_allowed` 拒绝，不能被透传覆盖）。
    if let (Some(inbound), false) = (inbound_headers, pass_headers.is_empty()) {
        for name in pass_headers {
            if !crate::provider_policy::pass_header_allowed(name) {
                continue;
            }
            if let Some(value) = inbound.get(name.trim()) {
                if let Ok(value) = HeaderValue::from_bytes(value.as_bytes()) {
                    headers.insert(HeaderName::from_bytes(name.trim().as_bytes()).unwrap(), value);
                }
            }
        }
    }

    if let Some(ua) = user_agent.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(value) = HeaderValue::from_str(ua) {
            headers.insert(reqwest::header::USER_AGENT, value);
        }
    }
    let mut req = req;
    for (name, value) in headers {
        if let Some(name) = name {
            req = req.header(name, value);
        }
    }
    req
}

// ─────────────────────────────── 上游请求规划 ───────────────────────────────

fn plan_upstream(
    rt: &ProviderRuntime,
    plan: &Plan,
    inbound: InboundProtocol,
    body: &Value,
    requested: &str,
    want_stream: bool,
) -> Result<(String, Value), SourceError> {
    let slot = plan.slot(rt);
    let inbound_to_chat = |body: &Value| -> Value {
        match inbound {
            InboundProtocol::Chat => body.clone(),
            InboundProtocol::Messages => anthropic_proto::to_upstream_request(body),
            InboundProtocol::Responses => responses_proto::to_upstream_request(body),
        }
    };
    match plan.upstream {
        UpstreamWire::Chat => {
            let mut upstream_body = inbound_to_chat(body);
            set_model(&mut upstream_body, requested);
            Ok((join_endpoint(&slot_base(rt, slot), "/chat/completions"), upstream_body))
        }
        UpstreamWire::Responses => {
            if inbound == InboundProtocol::Responses {
                let mut upstream_body = body.clone();
                set_model(&mut upstream_body, requested);
                return Ok((join_endpoint(&slot_base(rt, slot), "/responses"), upstream_body));
            }
            let chat_body = inbound_to_chat(body);
            let upstream_body =
                super::responses_bridge::chat_to_responses_request(&chat_body, requested, want_stream);
            Ok((join_endpoint(&slot_base(rt, slot), "/responses"), upstream_body))
        }
        UpstreamWire::Anthropic => {
            if inbound == InboundProtocol::Messages {
                let mut upstream_body = body.clone();
                set_model(&mut upstream_body, requested);
                return Ok((join_endpoint(&slot_base(rt, slot), "/messages"), upstream_body));
            }
            let chat_body = inbound_to_chat(body);
            let adapter = UpstreamAdapter {
                protocol: "anthropic".into(),
                base_url: Some(slot_base(rt, slot)),
                auth_header: "x-api-key".into(),
                auth_scheme: None,
                models: Vec::new(),
            };
            let relay = upstream_relay::plan_request(&adapter, requested, &chat_body, want_stream)
                .map_err(|e| {
                    SourceError::new(
                        StatusCode::BAD_REQUEST,
                        "invalid_request_error",
                        "upstream_plan_failed",
                        e,
                    )
                })?;
            // URL 由 provider 自己的 base 规则拼（base 带不带 `/v1` 都只补一次）。
            Ok((join_endpoint(&slot_base(rt, slot), "/messages"), relay.body))
        }
        UpstreamWire::Gemini => {
            let chat_body = inbound_to_chat(body);
            let adapter = UpstreamAdapter {
                protocol: "gemini".into(),
                base_url: Some(slot_base(rt, slot)),
                auth_header: "x-goog-api-key".into(),
                auth_scheme: None,
                models: Vec::new(),
            };
            let relay = upstream_relay::plan_request(&adapter, requested, &chat_body, want_stream)
                .map_err(|e| {
                    SourceError::new(
                        StatusCode::BAD_REQUEST,
                        "invalid_request_error",
                        "upstream_plan_failed",
                        e,
                    )
                })?;
            let base = slot_base(rt, slot);
            Ok((gemini_url(&base, requested, want_stream), relay.body))
        }
    }
}

/// Gemini 上游 URL：base 带 `/v1beta`（或 `/v1`）直接用，没带版本段时补 `/v1beta`。
fn gemini_url(base: &str, model: &str, stream: bool) -> String {
    let root = base.trim().trim_end_matches('/');
    let root = if root.ends_with("/v1beta") || root.ends_with("/v1") {
        root.to_string()
    } else {
        format!("{root}/v1beta")
    };
    let action = if stream {
        "streamGenerateContent"
    } else {
        "generateContent"
    };
    // Gemini 的 streamGenerateContent 默认返回 JSON 数组；要 SSE 必须显式 `?alt=sse`。
    let query = if stream { "?alt=sse" } else { "" };
    format!("{root}/models/{model}:{action}{query}")
}

// ─────────────────────────────── HTTP 客户端 ───────────────────────────────

/// reqwest 客户端交给统一工厂 [`super::http_client::client_with_options`]
/// （按代理 / 超时 / 重定向 / 传输开关缓存复用）。
fn build_client(rt: &ProviderRuntime, model: &str) -> Result<reqwest::Client, SourceError> {
    build_client_with_proxy(rt, model, None)
}

/// `key_proxy`（P4 `keys[].proxy`）：Key 级代理覆盖，非空时优先于模型 / 供应商 / 全局代理。
fn build_client_with_proxy(
    rt: &ProviderRuntime,
    model: &str,
    key_proxy: Option<&str>,
) -> Result<reqwest::Client, SourceError> {
    // 代理优先级（§6.4）：Key 级 `keys[].proxy` → model_proxies 精确 → 最长通配 → `direct` / `global`
    // → proxy_url → 系统默认。
    // P4 `transport.proxy` 优先于旧 `proxyUrl`（`transport.proxy` 未设时才回落旧字段）。
    // `direct` 必须显式 `.no_proxy()`（reqwest 默认会自动读取环境/系统代理）；`None` 才走系统默认。
    let choice = match key_proxy.map(str::trim).filter(|proxy| !proxy.is_empty()) {
        Some(url) => ModelProxyChoice::Url(url.to_string()),
        None => crate::provider_policy::effective_proxy_choice(
            rt.transport.as_ref().and_then(|t| t.proxy.as_deref()),
            rt.proxy_url.as_deref(),
            rt.model_proxies.as_ref(),
            model,
        ),
    };
    let proxy = match choice {
        ModelProxyChoice::Url(url) => super::http_client::ProxyMode::Url(url.trim().to_string()),
        ModelProxyChoice::Direct => super::http_client::ProxyMode::Direct,
        ModelProxyChoice::Global => super::http_client::ProxyMode::Default,
    };
    // P4 `transport.insecureTls` / `transport.http1` / `serverCa` / `clientCert` / `clientKey` /
    // `serverPin`：参与客户端缓存键，与默认客户端不共用连接池。
    let (insecure_tls, http1) = crate::provider_policy::transport_flags(rt.transport.as_ref());
    let transport = rt.transport.as_ref();
    // 与 Qoder / Trae 的 SSE 客户端口径一致：不设总超时（长流式合法），只设连接 + 读间隔超时；
    // 模型探测的总超时由 `fetch_provider_models_now` 自己包。错误文案仍保持 provider 口径。
    super::http_client::client_with_options(
        proxy,
        super::http_client::ClientTimeouts::from_ms(None, None, None),
        super::http_client::RedirectMode::None,
        super::http_client::ClientOptions {
            insecure_tls,
            http1,
            server_ca: transport.and_then(|t| t.server_ca.clone()),
            client_cert: transport.and_then(|t| t.client_cert.clone()),
            client_key: transport.and_then(|t| t.client_key.clone()),
            server_pin: transport.and_then(|t| t.server_pin.clone()),
            resolve: transport.map(|t| t.resolve.clone()).unwrap_or_default(),
        },
    )
    .map_err(proxy_error)
}

fn proxy_error(message: String) -> SourceError {
    SourceError::new(
        StatusCode::BAD_GATEWAY,
        "upstream_error",
        "provider_upstream_error",
        message,
    )
}

// ─────────────────────────────── 非流式出口 ───────────────────────────────

#[allow(clippy::too_many_arguments)]
async fn relay_non_stream(
    state: &UnifiedGatewayState,
    actor: &KeyActor,
    inbound: InboundProtocol,
    plan: &Plan,
    model_label: &str,
    upstream: reqwest::Response,
    original_body: &Value,
    account: Option<&str>,
    price_rate: f64,
    billing: &ProviderBilling<'_>,
    reservation: Option<ProviderKeyReservation>,
) -> SourceResult {
    let upstream_status = upstream.status();
    let upstream_headers = upstream.headers().clone();
    let bytes = upstream
        .bytes()
        .await
        .map_err(|e| upstream_error(format!("读取上游响应失败：{e}")))?;
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);

    // 原生协议直通：响应体按上游原始字节原样回包（不经 serde 重排键序）。
    let mut raw_passthrough: Option<Bytes> = None;
    let is_native = Some(inbound) == native_inbound(plan.upstream);
    let outbound = if is_native {
        raw_passthrough = Some(bytes.clone());
        value.clone()
    } else {
        // 第一阶段：任意上游 → OpenAI chat 形状。
        let chat_value = match plan.upstream {
            UpstreamWire::Chat => value.clone(),
            UpstreamWire::Anthropic | UpstreamWire::Gemini => {
                let protocol = match plan.upstream {
                    UpstreamWire::Anthropic => RelayProtocol::Anthropic,
                    UpstreamWire::Gemini => RelayProtocol::Gemini,
                    _ => RelayProtocol::OpenAi,
                };
                let completion = upstream_relay::normalize_non_stream(protocol, &value);
                relay_completion_to_chat(&completion)
            }
            UpstreamWire::Responses => {
                super::responses_bridge::responses_json_to_chat(&value, model_label)
            }
        };
        // 第二阶段：OpenAI chat 形状 → 入站协议。
        match inbound {
            InboundProtocol::Chat => chat_value,
            InboundProtocol::Messages => {
                anthropic_proto::message_from_response(&chat_value, model_label)
            }
            InboundProtocol::Responses => {
                let accumulator = CompletionAccumulator::from_response(&chat_value);
                responses_proto::to_response_object(
                    &accumulator,
                    model_label,
                    &responses_proto::custom_tool_names(original_body),
                )
            }
        }
    };

    let usage = usage_from_json(&outbound).unwrap_or_default();
    // P4 `keys.caps.* / keys.id / keys.plan / pricing.billing`：响应后记账（含 keys 金额封顶水位）。
    bill_after_provider_response(
        actor,
        state,
        model_label,
        usage,
        config::now_ms(),
        account,
        price_rate,
        billing,
    );
    // P4 B8：实际金额已记账，释放在途预留（未走到这里就返回时由 `Drop` 释放）。
    if let Some(reservation) = reservation {
        reservation.settle();
    }

    let body = match raw_passthrough {
        Some(raw) => raw,
        None => serde_json::to_vec(&outbound).unwrap_or_default().into(),
    };
    let mut response = Response::new(Body::from(body));
    // 低 10：透传上游状态码与可安全复用的响应头（去掉逐跳/长度/编码头）。
    *response.status_mut() = upstream_status;
    copy_passthrough_headers(&mut response, &upstream_headers);
    if !is_native {
        response.headers_mut().insert(
            axum::http::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
    }
    Ok(response)
}

/// 上游线对应的原生入站协议（这几种组合直接逐字节透传）。
fn native_inbound(wire: UpstreamWire) -> Option<InboundProtocol> {
    match wire {
        UpstreamWire::Chat => Some(InboundProtocol::Chat),
        UpstreamWire::Anthropic => Some(InboundProtocol::Messages),
        UpstreamWire::Responses => Some(InboundProtocol::Responses),
        UpstreamWire::Gemini => None,
    }
}

/// `relay::normalize_non_stream` 结果 → OpenAI `chat.completion` JSON。
fn relay_completion_to_chat(completion: &upstream_relay::RelayCompletion) -> Value {
    let (prompt, completion_tokens, cached_tokens) = completion
        .usage
        .map(|u| (u.prompt, u.completion, u.cached))
        .unwrap_or((0, 0, 0));
    json!({
        "id": format!("chatcmpl_{}", uuid::Uuid::new_v4().simple()),
        "object": "chat.completion",
        "choices": [{
            "index": 0,
            "message": completion.openai_message(),
            "finish_reason": completion.finish_reason_or_stop(),
        }],
        "usage": {
            "prompt_tokens": prompt,
            "completion_tokens": completion_tokens,
            "total_tokens": prompt.saturating_add(completion_tokens),
            "prompt_tokens_details": { "cached_tokens": cached_tokens },
        },
    })
}

/// 透传上游响应头：跳过逐跳头、长度/编码头（reqwest 已解压，长度已变）。
fn copy_passthrough_headers(response: &mut Response, headers: &HeaderMap) {
    const SKIP: &[&str] = &[
        "content-length",
        "transfer-encoding",
        "connection",
        "keep-alive",
        "content-encoding",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailer",
        "upgrade",
    ];
    for (name, value) in headers {
        if SKIP.contains(&name.as_str()) {
            continue;
        }
        response.headers_mut().insert(name.clone(), value.clone());
    }
}

// ─────────────────────────────── 流式出口 ───────────────────────────────

type OutboundStream = Pin<Box<dyn Stream<Item = Result<Bytes, std::io::Error>> + Send>>;

#[allow(clippy::too_many_arguments)]
async fn relay_stream(
    state: &UnifiedGatewayState,
    actor: &KeyActor,
    rt: &ProviderRuntime,
    inbound: InboundProtocol,
    plan: &Plan,
    model_label: &str,
    upstream: reqwest::Response,
    original_body: &Value,
    account: Option<&str>,
    price_rate: f64,
    billing: &ProviderBilling<'_>,
    reservation: Option<ProviderKeyReservation>,
) -> SourceResult {
    let _ = rt;
    let tap_billing_provider = billing.provider_id.to_string();
    let tap_billing_key_ref = billing.key_ref.map(str::to_string);
    let upstream_stream: OutboundStream = Box::pin(
        upstream
            .bytes_stream()
            .map(|item| item.map_err(std::io::Error::other)),
    );

    let outbound: OutboundStream = if Some(inbound) == native_inbound(plan.upstream) {
        Box::pin(upstream_stream)
    } else {
        // 第一阶段：任意上游 SSE → OpenAI chat chunk SSE。
        let chat_stream: OutboundStream = match plan.upstream {
            UpstreamWire::Chat => Box::pin(upstream_stream),
            UpstreamWire::Anthropic | UpstreamWire::Gemini => {
                let protocol = match plan.upstream {
                    UpstreamWire::Anthropic => RelayProtocol::Anthropic,
                    UpstreamWire::Gemini => RelayProtocol::Gemini,
                    _ => RelayProtocol::OpenAi,
                };
                Box::pin(relay_openai_stream(upstream_stream, protocol, model_label))
            }
            UpstreamWire::Responses => Box::pin(
                super::responses_bridge::ResponsesToChatStream::new(upstream_stream, model_label),
            ),
        };
        // 第二阶段：OpenAI chat chunk SSE → 入站协议帧。
        match inbound {
            InboundProtocol::Chat => chat_stream,
            InboundProtocol::Messages => Box::pin(anthropic_proto::AnthropicSseStream::new(
                chat_stream,
                model_label.to_string(),
            )),
            InboundProtocol::Responses => Box::pin(responses_proto::ResponsesSseStream::new(
                chat_stream,
                model_label.to_string(),
                Arc::new(responses_proto::custom_tool_names(original_body)),
            )),
        }
    };

    // usage 记账：收尾时从头累积的 SSE 文本里解析用量（复用统一出口的解析口径）。
    let tap_actor = actor.clone();
    let tap_state = state.clone();
    let tap_model = model_label.to_string();
    let tap_account = account.map(str::to_string);
    let tap_rate = price_rate;
    let tap_billing_key_plan = billing.key_plan.map(str::to_string);
    let tap_billing_mode = billing.billing_mode.map(str::to_string);
    // P4 B8：预留随流一起持有 —— 流正常结束在记账后释放；客户端中断时随流 `Drop` 释放。
    let tap_reservation = reservation;
    let now = config::now_ms();
    let tapped = async_stream::stream! {
        let mut tail = String::new();
        let mut inner = outbound;
        while let Some(item) = inner.next().await {
            match item {
                Ok(chunk) => {
                    tail.push_str(&String::from_utf8_lossy(&chunk));
                    if tail.len() > 128 * 1024 {
                        let keep = tail.len() - 64 * 1024;
                        tail.drain(..keep);
                    }
                    yield Ok::<Bytes, std::io::Error>(chunk);
                }
                Err(error) => {
                    yield Err(std::io::Error::other(error));
                    break;
                }
            }
        }
        if let Some(breakdown) = crate::unified::usage_breakdown_from_sse_tail(&tail) {
            let usage = UsageTokens {
                input: breakdown.prompt,
                output: breakdown.completion,
                cached: breakdown.cached,
            };
            let billing = ProviderBilling {
                provider_id: &tap_billing_provider,
                key_ref: tap_billing_key_ref.as_deref(),
                key_plan: tap_billing_key_plan.as_deref(),
                billing_mode: tap_billing_mode.as_deref(),
            };
            bill_after_provider_response(
                &tap_actor,
                &tap_state,
                &tap_model,
                usage,
                now,
                tap_account.as_deref(),
                tap_rate,
                &billing,
            );
        }
        // P4 B8：流结束（无论是否解析到 usage）都释放在途预留；实际金额已由记账入口写入。
        drop(tap_reservation);
    };

    let mut response = Response::new(Body::from_stream(tapped));
    response.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache"),
    );
    Ok(response)
}

/// Chat 入站 → Anthropic / Gemini 上游的 SSE 帧转换：上游事件 → OpenAI chunk 帧。
///
/// 正文 / thinking（`reasoning_content`）/ 工具调用增量 / `finish_reason` / 收尾 usage 帧
/// 全部由 [`OpenAiStreamTranslator`] 统一翻译；上游 `[DONE]` 或流结束时调 `finish()`
/// 补发 usage 帧 + `data: [DONE]`（尾部缓冲因此能解析到用量）。
fn relay_openai_stream(
    upstream: OutboundStream,
    protocol: RelayProtocol,
    model: &str,
) -> impl Stream<Item = Result<Bytes, std::io::Error>> {
    struct RelayState {
        upstream: OutboundStream,
        buffer: String,
        translator: OpenAiStreamTranslator,
        done: bool,
    }

    stream::unfold(
        RelayState {
            upstream,
            buffer: String::new(),
            translator: OpenAiStreamTranslator::new(
                format!("chatcmpl_{}", uuid::Uuid::new_v4().simple()),
                model,
                protocol,
            ),
            done: false,
        },
        |mut state| async move {
            if state.done {
                return None;
            }
            loop {
                let event_end = state
                    .buffer
                    .find("\n\n")
                    .or_else(|| state.buffer.find("\r\n\r\n"));
                let Some(pos) = event_end else {
                    match state.upstream.next().await {
                        Some(Ok(bytes)) => {
                            state.buffer.push_str(&String::from_utf8_lossy(&bytes));
                            continue;
                        }
                        Some(Err(error)) => {
                            state.done = true;
                            return Some((Err(std::io::Error::other(error)), state));
                        }
                        None => {
                            state.done = true;
                            let tail = state.translator.finish();
                            if tail.is_empty() {
                                return None;
                            }
                            return Some((Ok(Bytes::from(tail)), state));
                        }
                    }
                };
                let sep_len = if state.buffer[pos..].starts_with("\r\n\r\n") { 4 } else { 2 };
                let event = state.buffer[..pos].to_string();
                state.buffer = state.buffer[pos + sep_len..].to_string();
                if is_done_event(&event) {
                    state.done = true;
                    let tail = state.translator.finish();
                    if tail.is_empty() {
                        return None;
                    }
                    return Some((Ok(Bytes::from(tail)), state));
                }
                if let Some((event_type, value)) = parse_sse_event(&event) {
                    let frame = state.translator.on_event(&event_type, &value);
                    if !frame.is_empty() {
                        return Some((Ok(Bytes::from(frame)), state));
                    }
                }
                // 无增量的事件（ping / content_block_stop / 空 data）继续读下一个。
            }
        },
    )
}

// ─────────────────────────────── 错误码 / 清单辅助 ───────────────────────────────

/// 上游状态 → 统一错误码（§5.3）：
/// - 401/403 → **502** `provider_unauthorized`（供应商 Key 被上游拒绝）；
/// - 其余非 2xx → **透传上游状态码** + `provider_upstream_error`（4xx 为客户端可修正的
///   请求错误，5xx/429 为上游侧故障，都保留原语义；状态码非法时兜底 502）。
fn classify_upstream_status(status: u16) -> (StatusCode, &'static str, &'static str) {
    match status {
        401 | 403 => (StatusCode::BAD_GATEWAY, "upstream_error", "provider_unauthorized"),
        other => {
            let passthrough = StatusCode::from_u16(other).unwrap_or(StatusCode::BAD_GATEWAY);
            let kind = if passthrough.is_client_error() && passthrough != StatusCode::TOO_MANY_REQUESTS {
                "invalid_request_error"
            } else {
                "upstream_error"
            };
            (passthrough, kind, "provider_upstream_error")
        }
    }
}

fn upstream_error(message: String) -> SourceError {
    SourceError::new(
        StatusCode::BAD_GATEWAY,
        "upstream_error",
        "provider_upstream_error",
        message,
    )
}

fn models_of(rt: &ProviderRuntime) -> Vec<String> {
    if rt.models.is_empty() {
        return Vec::new();
    }
    let mut out = providers::apply_model_filters(&rt.models, rt.model_filters.as_ref());
    out.sort();
    out.dedup();
    out
}

/// 为路由决策台账合成一条最小 Provider 来源（`relay_runtime` 不持有台账 spec）。
fn decision_spec(rt: &ProviderRuntime) -> SourceSpec {
    SourceSpec {
        id: rt.id.clone(),
        kind: SourceKind::Provider,
        source: SourceRef::Provider {
            provider_id: rt.id.clone(),
        },
        label_key: Cow::Borrowed("provider"),
        protocols: Vec::new(),
        default_on: false,
        order: 0,
        conflict: false,
    }
}

// ─────────────────────────────── 测试（不访问真实网络） ───────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::http_client;
    use buddy_switch_core::modules::providers::ModelFilterConfig;

    fn runtime(format: &str, slots: BTreeMap<String, ProviderSlot>) -> ProviderRuntime {
        ProviderRuntime {
            id: "prov-test".into(),
            name: "测试供应商".into(),
            enabled: true,
            base_url: "https://api.example.com/v1".into(),
            api_key: "sk-test".into(),
            api_format: format.into(),
            models: Vec::new(),
            models_url: None,
            slots,
            proxy_url: None,
            model_proxies: None,
            model_filters: None,
            request_headers: None,
            user_agent: None,
            include_non_chat_models: false,
            keys: Vec::new(),
            routing: None,
            ..ProviderRuntime::default()
        }
    }

    fn slot(base: Option<&str>, key: Option<&str>) -> ProviderSlot {
        ProviderSlot {
            base_url: base.map(str::to_string),
            models_url: None,
            api_key: key.map(str::to_string),
            params: BTreeMap::new(),
        }
    }

    #[test]
    fn chat_inbound_matrix() {
        assert_eq!(
            plan_protocol(&runtime("openai-chat", BTreeMap::new()), InboundProtocol::Chat)
                .unwrap()
                .upstream,
            UpstreamWire::Chat
        );
        assert_eq!(
            plan_protocol(&runtime("anthropic", BTreeMap::new()), InboundProtocol::Chat)
                .unwrap()
                .upstream,
            UpstreamWire::Anthropic
        );
        assert_eq!(
            plan_protocol(&runtime("gemini", BTreeMap::new()), InboundProtocol::Chat)
                .unwrap()
                .upstream,
            UpstreamWire::Gemini
        );
        // P5 满矩阵：主 openai-responses 也接 Chat 入站（组合 chat→responses）。
        assert_eq!(
            plan_protocol(
                &runtime("openai-responses", BTreeMap::new()),
                InboundProtocol::Chat
            )
            .unwrap()
            .upstream,
            UpstreamWire::Responses
        );
    }

    #[test]
    fn messages_inbound_matrix_prefers_slot() {
        // 有意义的 anthropic 槽位 → 原生打槽位（即使主记录是 openai-chat）。
        let mut slots = BTreeMap::new();
        slots.insert(
            "anthropic".into(),
            slot(Some("https://anthropic.slot/v1"), Some("k-slot")),
        );
        let plan = plan_protocol(&runtime("openai-chat", slots), InboundProtocol::Messages).unwrap();
        assert_eq!(plan.upstream, UpstreamWire::Anthropic);
        assert_eq!(plan.slot_key.as_deref(), Some("anthropic"));

        // 主 anthropic → 原生；主 openai-chat → 转换 messages→chat。
        assert_eq!(
            plan_protocol(&runtime("anthropic", BTreeMap::new()), InboundProtocol::Messages)
                .unwrap()
                .upstream,
            UpstreamWire::Anthropic
        );
        assert_eq!(
            plan_protocol(&runtime("openai-chat", BTreeMap::new()), InboundProtocol::Messages)
                .unwrap()
                .upstream,
            UpstreamWire::Chat
        );

        // P5 满矩阵：主 responses / gemini 也接 Messages 入站（组合 messages→chat→上游）。
        assert_eq!(
            plan_protocol(
                &runtime("openai-responses", BTreeMap::new()),
                InboundProtocol::Messages
            )
            .unwrap()
            .upstream,
            UpstreamWire::Responses
        );
        assert_eq!(
            plan_protocol(&runtime("gemini", BTreeMap::new()), InboundProtocol::Messages)
                .unwrap()
                .upstream,
            UpstreamWire::Gemini
        );
    }

    #[test]
    fn responses_inbound_matrix_prefers_slot() {
        let mut slots = BTreeMap::new();
        slots.insert("responses".into(), slot(Some("https://resp.slot/v1"), None));
        let plan = plan_protocol(&runtime("openai-chat", slots), InboundProtocol::Responses).unwrap();
        assert_eq!(plan.upstream, UpstreamWire::Responses);
        assert_eq!(plan.slot_key.as_deref(), Some("responses"));

        assert_eq!(
            plan_protocol(
                &runtime("openai-responses", BTreeMap::new()),
                InboundProtocol::Responses
            )
            .unwrap()
            .upstream,
            UpstreamWire::Responses
        );
        assert_eq!(
            plan_protocol(&runtime("openai-chat", BTreeMap::new()), InboundProtocol::Responses)
                .unwrap()
                .upstream,
            UpstreamWire::Chat
        );

        // P5 满矩阵：主 anthropic / gemini 也接 Responses 入站（组合 responses→chat→上游）。
        assert_eq!(
            plan_protocol(
                &runtime("anthropic", BTreeMap::new()),
                InboundProtocol::Responses
            )
            .unwrap()
            .upstream,
            UpstreamWire::Anthropic
        );
        assert_eq!(
            plan_protocol(&runtime("gemini", BTreeMap::new()), InboundProtocol::Responses)
                .unwrap()
                .upstream,
            UpstreamWire::Gemini
        );
    }

    #[test]
    fn slot_alive_requires_base_or_key() {
        assert!(!slot_alive(Some(&slot(None, None))));
        assert!(slot_alive(Some(&slot(Some("https://x"), None))));
        assert!(slot_alive(Some(&slot(None, Some("k")))));
        assert!(!slot_alive(None));
    }

    #[test]
    fn full_matrix_accepts_all_twelve_combinations() {
        let wires = [
            ("openai-chat", UpstreamWire::Chat),
            ("anthropic", UpstreamWire::Anthropic),
            ("gemini", UpstreamWire::Gemini),
            ("openai-responses", UpstreamWire::Responses),
        ];
        let inbounds = [
            InboundProtocol::Chat,
            InboundProtocol::Messages,
            InboundProtocol::Responses,
        ];
        for (api_format, expected) in wires {
            for inbound in inbounds {
                let rt = runtime(api_format, BTreeMap::new());
                let plan = plan_protocol(&rt, inbound)
                    .unwrap_or_else(|e| panic!("{inbound:?}→{api_format} 应可用：{e:?}"));
                assert_eq!(plan.upstream, expected, "{inbound:?}→{api_format}");
                // 满矩阵下每种组合都能完成请求规划（入站/上游双向转换可构造请求体）。
                let body = match inbound {
                    InboundProtocol::Chat => json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
                    InboundProtocol::Messages => json!({"model": "m", "max_tokens": 32, "messages": [{"role": "user", "content": "hi"}]}),
                    InboundProtocol::Responses => json!({"model": "m", "input": [{"role": "user", "content": "hi"}]}),
                };
                let planned = plan_upstream(&rt, &plan, inbound, &body, "m", true)
                    .unwrap_or_else(|e| panic!("{inbound:?}→{api_format} 请求规划失败：{e:?}"));
                if plan.upstream == UpstreamWire::Responses {
                    assert!(planned.0.ends_with("/responses"), "{inbound:?}→responses url={}", planned.0);
                    if inbound != InboundProtocol::Responses {
                        assert_eq!(planned.1["stream"], true, "{inbound:?}→responses 转换请求应带 stream");
                    }
                }
            }
        }
    }

    #[test]
    fn replace_base_prefix_swaps_primary_base_for_backup_root() {
        assert_eq!(
            replace_base_prefix(
                "https://api.example.com/v1/chat/completions",
                "https://api.example.com/v1",
                "https://backup.example.com/v1",
            )
            .as_deref(),
            Some("https://backup.example.com/v1/chat/completions")
        );
        // 原 base 无 `/v1`（join_endpoint 补了 `/v1`）：备用根带不带 `/v1` 都不重复拼接。
        assert_eq!(
            replace_base_prefix(
                "https://api.example.com/v1/chat/completions",
                "https://api.example.com",
                "https://backup.example.com",
            )
            .as_deref(),
            Some("https://backup.example.com/v1/chat/completions")
        );
        assert_eq!(
            replace_base_prefix(
                "https://api.example.com/v1/chat/completions",
                "https://api.example.com",
                "https://backup.example.com/v1",
            )
            .as_deref(),
            Some("https://backup.example.com/v1/chat/completions")
        );
        // 尾斜杠 / 空白归一化。
        assert_eq!(
            replace_base_prefix(
                "http://127.0.0.1:1/v1/messages",
                " http://127.0.0.1:1/v1/ ",
                " http://127.0.0.1:9000/v1/ ",
            )
            .as_deref(),
            Some("http://127.0.0.1:9000/v1/messages")
        );
        // 不匹配原前缀 / 空备用根 → None。
        assert_eq!(
            replace_base_prefix("https://other.example.com/v1/chat/completions", "https://api.example.com/v1", "https://backup.example.com/v1"),
            None
        );
        assert_eq!(
            replace_base_prefix("https://api.example.com/v1/chat/completions", "https://api.example.com/v1", "   "),
            None
        );
    }

    #[tokio::test]
    async fn p6_transport_addresses_falls_back_to_backup_when_primary_unreachable() {
        use buddy_switch_core::modules::providers::ProviderTransport;
        let (addr, handle) = p4_spawn_upstream(vec![(200, P4_CHAT_OK)]).await;
        let (state, dir) = p4_test_state("addr-fallback");
        let actor = p4_test_actor(&dir);
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-p6-addr-fallback".into();
        // 主地址不可达（保留端口 1 的连接拒绝）。
        rt.base_url = "http://127.0.0.1:1/v1".into();
        rt.transport = Some(ProviderTransport {
            addresses: vec![format!("http://{addr}/v1")],
            ..Default::default()
        });
        let response = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({})),
            "gpt-5",
            &actor,
        )
        .await
        .expect("主地址连接失败后应切到备用根 URL 并成功");
        assert_eq!(response.status(), StatusCode::OK);
        let requests = handle.await.unwrap();
        assert_eq!(requests.len(), 1, "备用地址应收到恰好一次请求");
        assert!(
            requests[0].starts_with("POST /v1/chat/completions HTTP/1.1"),
            "{}",
            requests[0]
        );
    }

    #[tokio::test]
    async fn p6_transport_addresses_do_not_switch_on_http_error_status() {
        use buddy_switch_core::modules::providers::ProviderTransport;
        let (primary_addr, primary_handle) = p4_spawn_upstream(vec![(500, r#"{"error":"boom"}"#)]).await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let backup_addr = listener.local_addr().unwrap();
        let backup_hit = tokio::spawn(async move {
            tokio::time::timeout(Duration::from_millis(300), listener.accept())
                .await
                .is_ok()
        });
        let (state, dir) = p4_test_state("addr-no-switch");
        let actor = p4_test_actor(&dir);
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-p6-addr-noswitch".into();
        rt.base_url = format!("http://{primary_addr}/v1");
        rt.transport = Some(ProviderTransport {
            addresses: vec![format!("http://{backup_addr}/v1")],
            ..Default::default()
        });
        let _error = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({})),
            "gpt-5",
            &actor,
        )
        .await
        .expect_err("主地址返回 HTTP 500 应报错而不是切换");
        assert!(!backup_hit.await.unwrap(), "HTTP 错误状态不应切换备用地址");
        let requests = primary_handle.await.unwrap();
        assert_eq!(requests.len(), 1, "主地址收到一次请求");
    }

    #[test]
    fn join_endpoint_handles_v1_and_trailing_slash() {
        assert_eq!(
            join_endpoint("https://api.x.com/v1", "/chat/completions"),
            "https://api.x.com/v1/chat/completions"
        );
        assert_eq!(
            join_endpoint("https://api.x.com/v1/", "/chat/completions"),
            "https://api.x.com/v1/chat/completions"
        );
        assert_eq!(
            join_endpoint("https://api.x.com", "/chat/completions"),
            "https://api.x.com/v1/chat/completions"
        );
        assert_eq!(
            join_endpoint("https://api.z.ai/api/anthropic", "/messages"),
            "https://api.z.ai/api/anthropic/v1/messages"
        );
    }

    #[test]
    fn converted_upstream_urls_are_well_formed() {
        // 主协议 anthropic + base 自带 `/v1`：chat→messages 不重复拼 `/v1`。
        let mut anthropic = runtime("anthropic", BTreeMap::new());
        anthropic.base_url = "https://api.anthropic.com/v1".into();
        let plan = Plan {
            upstream: UpstreamWire::Anthropic,
            slot_key: None,
        };
        let (url, body) = plan_upstream(
            &anthropic,
            &plan,
            InboundProtocol::Chat,
            &json!({ "messages": [{ "role": "user", "content": "hi" }] }),
            "claude-x",
            false,
        )
        .expect("anthropic plan");
        assert_eq!(url, "https://api.anthropic.com/v1/messages");
        assert_eq!(body["model"], "claude-x");

        // 主协议 gemini + base 不带版本段：补 `/v1beta`。
        let mut gemini = runtime("gemini", BTreeMap::new());
        gemini.base_url = "https://generativelanguage.googleapis.com".into();
        let plan = Plan {
            upstream: UpstreamWire::Gemini,
            slot_key: None,
        };
        let (url, _) = plan_upstream(
            &gemini,
            &plan,
            InboundProtocol::Chat,
            &json!({ "messages": [{ "role": "user", "content": "hi" }] }),
            "gemini-2.5-pro",
            true,
        )
        .expect("gemini plan");
        assert_eq!(
            url,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse"
        );
        // base 已带 `/v1beta` 不重复。
        assert_eq!(
            gemini_url("https://generativelanguage.googleapis.com/v1beta", "m", false),
            "https://generativelanguage.googleapis.com/v1beta/models/m:generateContent"
        );
    }

    #[test]
    fn apply_headers_overrides_protocol_defaults_instead_of_duplicating() {
        let slot = ProviderSlot {
            base_url: None,
            models_url: None,
            api_key: None,
            params: BTreeMap::from([("anthropic-version".into(), "2024-02-01".into())]),
        };
        let request = apply_headers(
            reqwest::Client::new().get("http://example.invalid"),
            UpstreamWire::Anthropic,
            "sk-anth",
            Some(&slot),
            Some(&BTreeMap::from([("x-custom".into(), "yes".into())])),
            Some("custom-ua/1.0"),
            &[],
            None,
        )
        .build()
        .expect("request");
        let versions: Vec<_> = request
            .headers()
            .get_all("anthropic-version")
            .iter()
            .map(|value| value.to_str().unwrap())
            .collect();
        assert_eq!(versions, vec!["2024-02-01"], "槽位参数应覆盖默认版本，不能发双头");
        assert_eq!(request.headers().get("x-api-key").unwrap(), "sk-anth");
        assert_eq!(request.headers().get("x-custom").unwrap(), "yes");
        assert_eq!(request.headers().get("user-agent").unwrap(), "custom-ua/1.0");
    }

    #[test]
    fn p4_pass_headers_forwards_whitelisted_and_blocks_auth_headers() {
        let mut inbound = HeaderMap::new();
        inbound.insert("x-request-id", HeaderValue::from_static("req-123"));
        inbound.insert("authorization", HeaderValue::from_static("Bearer client-secret"));
        inbound.insert("cookie", HeaderValue::from_static("sid=abc"));
        let pass = vec![
            "X-Request-Id".to_string(),
            "authorization".to_string(),
            "cookie".to_string(),
        ];
        let request = apply_headers(
            reqwest::Client::new().post("http://example.invalid"),
            UpstreamWire::Chat,
            "sk-upstream",
            None,
            None,
            None,
            &pass,
            Some(&inbound),
        )
        .build()
        .expect("request");
        assert_eq!(request.headers().get("x-request-id").unwrap(), "req-123");
        // 鉴权头只能是网关装配的上游 key，客户端凭据不可透传。
        assert_eq!(request.headers().get("authorization").unwrap(), "Bearer sk-upstream");
        assert!(request.headers().get("cookie").is_none());
    }

    #[test]
    fn p4_extra_body_and_stream_off_reach_planned_upstream_body() {
        let mut rt = runtime("openai-chat", BTreeMap::new());
        let mut extra = BTreeMap::new();
        extra.insert("reasoning_effort".to_string(), serde_json::json!("high"));
        extra.insert("model".to_string(), serde_json::json!("evil"));
        rt.request = Some(buddy_switch_core::modules::providers::ProviderRequest {
            extra_body: extra,
            stream_off: Some(true),
            ..Default::default()
        });
        let request_cfg = rt.request.as_ref();
        let body = serde_json::json!({"model":"gpt-5","stream":true,"messages":[]});
        let want_stream = crate::provider_policy::effective_stream(true, request_cfg);
        assert!(!want_stream, "streamOff 必须压掉流式");
        let plan = Plan { upstream: UpstreamWire::Chat, slot_key: None };
        let (url, mut upstream_body) =
            plan_upstream(&rt, &plan, InboundProtocol::Chat, &body, "gpt-5", want_stream).unwrap();
        crate::provider_policy::apply_extra_body(&mut upstream_body, Some(&request_cfg.unwrap().extra_body));
        assert_eq!(upstream_body["reasoning_effort"], serde_json::json!("high"));
        assert_eq!(upstream_body["model"], serde_json::json!("gpt-5"));
        assert!(url.ends_with("/chat/completions"));
    }

    #[test]
    fn resolve_model_maps_alias_to_upstream() {
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.model_filters = Some(ModelFilterConfig {
            include: Vec::new(),
            exclude: Vec::new(),
            mappings: BTreeMap::from([("upstream-id".into(), "alias".into())]),
        });
        assert_eq!(resolve_model(&rt, "alias", &json!({})), "upstream-id");
        assert_eq!(resolve_model(&rt, "upstream-id", &json!({})), "upstream-id");
        // bare 为空 → 回退请求体 model。
        assert_eq!(
            resolve_model(&rt, "", &json!({ "model": "alias" })),
            "upstream-id"
        );
        // 计费 / 决策 / 回包标签保持「请求侧别名」，不随映射变成上游 id。
        assert_eq!(requested_model_label("alias", &json!({ "model": "alias" })), "alias");
        assert_eq!(
            requested_model_label("", &json!({ "model": " alias " })),
            "alias"
        );
        assert_eq!(requested_model_label("", &json!({})), "");
    }

    #[test]
    fn resolve_model_maps_catalog_alias_to_real_model() {
        use buddy_switch_core::modules::providers::ProviderCatalog;
        let mut rt = runtime("openai-responses", BTreeMap::new());
        rt.catalog = Some(ProviderCatalog {
            aliases: BTreeMap::from([
                ("fast".to_string(), "gpt-5-real".to_string()),
                ("blank".to_string(), "  ".to_string()),
            ]),
            ..Default::default()
        });
        assert_eq!(resolve_model(&rt, "fast", &json!({})), "gpt-5-real");
        // 请求体 model 同样走别名。
        assert_eq!(
            resolve_model(&rt, "", &json!({ "model": "fast" })),
            "gpt-5-real"
        );
        // 未命中 / 空目标 → 原样。
        assert_eq!(resolve_model(&rt, "gpt-5-real", &json!({})), "gpt-5-real");
        assert_eq!(resolve_model(&rt, "blank", &json!({})), "blank");
        // 与旧 modelFilters.mappings 叠加：先别名（fast→gpt-5-real），再旧反查（展示别名→上游 id）。
        rt.model_filters = Some(ModelFilterConfig {
            include: Vec::new(),
            exclude: Vec::new(),
            mappings: BTreeMap::from([("gpt-5-upstream".into(), "gpt-5-real".into())]),
        });
        assert_eq!(resolve_model(&rt, "fast", &json!({})), "gpt-5-upstream");
    }

    #[test]
    fn catalog_price_override_multiplies_price_rate() {
        use buddy_switch_core::modules::providers::{ProviderCatalog, ProviderPricing};
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.pricing = Some(ProviderPricing {
            price_rate: Some(2.0),
            ..Default::default()
        });
        rt.catalog = Some(ProviderCatalog {
            price_overrides: BTreeMap::from([
                ("gpt-5".to_string(), 1.5),
                ("bad".to_string(), -3.0),
                ("zero".to_string(), 0.0),
            ]),
            ..Default::default()
        });
        let now = 1_700_000_000_000;
        // 请求模型命中：2.0 × 1.5 = 3.0。
        assert_eq!(effective_price_rate(&rt, "gpt-5", "gpt-5", None, None, now), 3.0);
        // 别名场景：请求侧名未命中，但解析后的上游模型命中。
        assert_eq!(effective_price_rate(&rt, "fast", "gpt-5", None, None, now), 3.0);
        // 未命中 → 只乘 priceRate。
        assert_eq!(effective_price_rate(&rt, "other", "other", None, None, now), 2.0);
        // 负数覆盖忽略；0 是合法倍率（免费模型）。
        assert_eq!(effective_price_rate(&rt, "bad", "bad", None, None, now), 2.0);
        assert_eq!(effective_price_rate(&rt, "zero", "zero", None, None, now), 0.0);
        // 无 pricing / 无 catalog → 1.0。
        let plain = runtime("openai-chat", BTreeMap::new());
        assert_eq!(effective_price_rate(&plain, "gpt-5", "gpt-5", None, None, now), 1.0);
    }

    #[test]
    fn p6_effective_price_rate_priority_key_endpoint_topup_windows_and_overrides() {
        use buddy_switch_core::modules::providers::{
            ProviderCatalog, ProviderPricing, ProviderRateWindow,
        };
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.pricing = Some(ProviderPricing {
            price_rate: Some(1.5),
            top_up_rate: Some(2.0),
            key_price_rates: BTreeMap::from([("k1".to_string(), 0.8)]),
            key_rate_factors: BTreeMap::from([("k2".to_string(), 0.5)]),
            endpoint_price_rates: BTreeMap::from([
                ("chat".to_string(), 1.1),
                ("anthropic".to_string(), 1.2),
            ]),
            rate_windows: vec![ProviderRateWindow {
                start: "09:00".into(),
                end: "18:00".into(),
                rate: 0.5,
            }],
            ..Default::default()
        });
        rt.catalog = Some(ProviderCatalog {
            price_overrides: BTreeMap::from([("over".to_string(), 2.0)]),
            ..Default::default()
        });
        let now = crate::provider_policy::local_ms(2026, 12, 26, 10, 30);
        let close = |actual: f64, expected: f64, label: &str| {
            assert!((actual - expected).abs() < 1e-9, "{label}: 期望 {expected}，实际 {actual}");
        };

        // keyPriceRates 最高：0.8 × 0.5 窗口 = 0.4（压过 endpoint 1.1 与 topUp×factor）。
        close(effective_price_rate(&rt, "m", "m", Some("k1"), Some("chat"), now), 0.4, "keyPriceRates");
        // endpointPriceRates 次之：1.1 × 0.5 = 0.55（无 key 也生效）。
        close(effective_price_rate(&rt, "m", "m", Some("k2"), Some("chat"), now), 0.55, "endpoint");
        close(effective_price_rate(&rt, "m", "m", None, Some("chat"), now), 0.55, "endpoint 无 key");
        // topUpRate × keyRateFactors：2.0 × 0.5 × 0.5 窗口 = 0.5；
        // 未配 factor 的 key 用缺省 1：2.0 × 1.0 × 0.5 = 1.0。
        close(effective_price_rate(&rt, "m", "m", Some("k2"), Some("gemini"), now), 0.5, "topUp×factor");
        close(effective_price_rate(&rt, "m", "m", Some("k3"), Some("gemini"), now), 1.0, "topUp×factor 缺省 1");
        // 无 key_ref 时 topUp 不生效 → priceRate 兜底：1.5 × 0.5 = 0.75。
        close(effective_price_rate(&rt, "m", "m", None, Some("gemini"), now), 0.75, "priceRate 无 key");
        // catalog.priceOverrides 最后乘：0.8 × 0.5 × 2.0 = 0.8。
        close(effective_price_rate(&rt, "over", "over", Some("k1"), Some("chat"), now), 0.8, "priceOverrides 最后乘");
        // countFree 仍为 0（压过一切倍率与窗口）。
        rt.pricing.as_mut().unwrap().count_free = Some(true);
        assert_eq!(effective_price_rate(&rt, "over", "over", Some("k1"), Some("chat"), now), 0.0);
    }

    #[test]
    fn upstream_error_classification() {
        // 401/403：Key 被上游拒绝 ⇒ 一律 502 provider_unauthorized。
        let (status, kind, code) = classify_upstream_status(401);
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(kind, "upstream_error");
        assert_eq!(code, "provider_unauthorized");
        let (status, _, code) = classify_upstream_status(403);
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(code, "provider_unauthorized");
        // 其余非 2xx：透传上游状态码，code 固定 provider_upstream_error。
        let (status, kind, code) = classify_upstream_status(400);
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(kind, "invalid_request_error");
        assert_eq!(code, "provider_upstream_error");
        let (status, kind, _) = classify_upstream_status(404);
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(kind, "invalid_request_error");
        let (status, kind, _) = classify_upstream_status(429);
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(kind, "upstream_error");
        let (status, _, _) = classify_upstream_status(500);
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        let (status, _, _) = classify_upstream_status(502);
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        // 非法状态码兜底 502。
        let (status, _, _) = classify_upstream_status(99);
        assert_eq!(status, StatusCode::BAD_GATEWAY);
    }

    #[test]
    fn proxy_builder_supports_http_https_socks5_and_socks5h() {
        for url in [
            "http://127.0.0.1:7890",
            "https://proxy.local:8443",
            "socks5://127.0.0.1:1080",
            "socks5h://user:Secret@[::1]:1080",
        ] {
            let proxy = http_client::build_proxy(url)
                .unwrap_or_else(|e| panic!("{url} 应可构造：{e}"));
            // 代理能挂进 reqwest Client 并成功构建。
            reqwest::Client::builder()
                .proxy(proxy)
                .build()
                .unwrap_or_else(|e| panic!("{url} 挂载失败：{e}"));
        }
        // 不支持的协议明确拒绝（不拖到连接阶段）。
        for bad in ["ftp://127.0.0.1:21", "socks4://127.0.0.1:1080", "not a url"] {
            let err = http_client::build_proxy(bad).expect_err(bad);
            assert!(err.contains("代理"), "错误应说明代理无效：{err}");
        }
    }

    #[tokio::test]
    async fn openai_stream_relays_reasoning_tool_calls_usage_and_done() {
        let chunks: Vec<Result<Bytes, std::io::Error>> = vec![
            Ok(Bytes::from(
                "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":5,\"output_tokens\":1}}}\n\n",
            )),
            Ok(Bytes::from(
                "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"思考\"}}\n\n",
            )),
            Ok(Bytes::from(
                "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_9\",\"name\":\"lookup\"}}\n\n",
            )),
            Ok(Bytes::from(
                "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"q\\\":1}\"}}\n\n",
            )),
            Ok(Bytes::from(
                "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":9}}\n\n",
            )),
            Ok(Bytes::from("event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n")),
        ];
        let upstream: OutboundStream = Box::pin(stream::iter(chunks));
        let frames: Vec<String> = relay_openai_stream(upstream, RelayProtocol::Anthropic, "alias-model")
            .map(|item| String::from_utf8_lossy(&item.expect("帧不应出错")).to_string())
            .collect()
            .await;
        let combined = frames.join("");
        assert!(combined.contains("\"reasoning_content\":\"思考\""));
        assert!(combined.contains("\"name\":\"lookup\""));
        assert!(combined.contains("\"arguments\":\"{\\\"q\\\":1}\""));
        assert!(combined.contains("\"finish_reason\":\"tool_calls\""));
        assert!(combined.contains("\"model\":\"alias-model\""), "chunk 的 model 用请求侧别名");
        let tail_usage = crate::unified::usage_breakdown_from_sse_tail(&combined)
            .expect("转换后的流应能解析 usage");
        assert_eq!((tail_usage.prompt, tail_usage.completion), (5, 9));
        assert!(combined.ends_with("data: [DONE]\n\n"));
    }

    #[test]
    fn models_apply_filters_and_dedupe() {
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.models = vec![
            "gpt-4o".into(),
            "gpt-4o-mini".into(),
            "deepseek-chat".into(),
        ];
        rt.model_filters = Some(ModelFilterConfig {
            include: vec!["gpt-*".into()],
            exclude: vec!["*-mini".into()],
            mappings: BTreeMap::from([("gpt-4o".into(), "alias-4o".into())]),
        });
        assert_eq!(models_of(&rt), vec!["alias-4o".to_string()]);
    }

    async fn serve_models_once(
        status_line: &'static str,
        body: &'static str,
    ) -> (
        std::net::SocketAddr,
        tokio::sync::oneshot::Receiver<String>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let n = socket.read(&mut buf).await.unwrap_or(0);
            let _ = tx.send(String::from_utf8_lossy(&buf[..n]).to_string());
            let response = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        });
        (addr, rx, handle)
    }

    #[tokio::test]
    async fn models_fetches_models_url_with_auth_headers_ua_and_caches() {
        let (addr, rx, handle) =
            serve_models_once("200 OK", r#"{"data":[{"id":"gpt-b"},{"id":"gpt-a"}]}"#).await;
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-models-http".into();
        rt.base_url = format!("http://{addr}/v1");
        rt.user_agent = Some("custom-ua/1.0".into());
        rt.request_headers = Some(BTreeMap::from([("x-custom".into(), "yes".into())]));

        let cache_key = provider_models_cache_key(&rt);
        PROVIDER_MODELS_CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap()
            .remove(&cache_key);

        // `models()` 先查 `providers::runtime(id)`；这里直接验证拉取实现，避免改真实台账。
        let fetched = fetch_provider_models(&rt).await.expect("应拉取到模型");
        assert_eq!(fetched, vec!["gpt-a".to_string(), "gpt-b".to_string()]);
        let request = rx.await.expect("服务端应收到请求");
        assert!(request.starts_with("GET /v1/models HTTP/1.1"), "{request}");
        assert!(request.to_ascii_lowercase().contains("authorization: bearer sk-test"));
        assert!(request.to_ascii_lowercase().contains("user-agent: custom-ua/1.0"));
        assert!(request.to_ascii_lowercase().contains("x-custom: yes"));

        // 第二次命中缓存，不再发请求（服务端已退出；若发请求会连接失败并回落到空）。
        assert_eq!(
            fetch_provider_models(&rt).await,
            Some(vec!["gpt-a".to_string(), "gpt-b".to_string()])
        );
        handle.await.unwrap();
        invalidate_models_cache(Some("prov-models-http"));
    }

    #[tokio::test]
    async fn models_empty_result_is_passthrough_and_failed_refresh_keeps_previous_success() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let responses = [
                ("200 OK", r#"{"data":[]}"#),
                ("500 Internal Server Error", r#"{"error":"boom"}"#),
            ];
            for (status, body) in responses {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                assert!(request.starts_with("GET /custom/models HTTP/1.1"), "{request}");
                assert!(request.to_ascii_lowercase().contains("x-api-key: sk-anth"));
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });

        let mut rt = runtime("anthropic", BTreeMap::new());
        rt.id = "prov-models-empty".into();
        rt.base_url = "http://placeholder".into();
        rt.models_url = Some(format!("http://{addr}/custom/models"));
        rt.api_key = "sk-anth".into();
        let cache_key = provider_models_cache_key(&rt);
        PROVIDER_MODELS_CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap()
            .remove(&cache_key);

        // 显式 modelsUrl 生效 + Anthropic 认证头；200 但空清单 ⇒ 直通 None，不缓存成「成功空目录」。
        let first = fetch_provider_models(&rt).await;
        assert!(first.is_none());
        let cached = PROVIDER_MODELS_CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap()
            .get(&cache_key)
            .cloned()
            .expect("应写入负缓存");
        assert!(cached.models.is_none());
        assert!(cached.failed);
        assert_eq!(provider_models_ttl(cached.failed), PROVIDER_MODELS_TTL_FAILURE_MS);

        // 人为放入「已过期的上次成功」，下一次刷新 500 失败仍应保留上次成功，
        // 但缓存元数据必须标 failed（TTL 按失败负缓存 60s，而不是误当成功缓存 10min）。
        PROVIDER_MODELS_CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap()
            .insert(
                cache_key.clone(),
                ProviderModelsCacheEntry {
                    fetched_at: 0,
                    last_success_at: Some(0),
                    models: Some(vec!["prev-model".to_string()]),
                    failed: false,
                },
            );
        let second = fetch_provider_models(&rt).await;
        assert_eq!(second, Some(vec!["prev-model".to_string()]));
        let after = PROVIDER_MODELS_CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap()
            .get(&cache_key)
            .cloned()
            .expect("刷新失败后应仍在缓存");
        assert!(after.failed);
        assert_eq!(after.models, Some(vec!["prev-model".to_string()]));
        assert_eq!(provider_models_ttl(after.failed), PROVIDER_MODELS_TTL_FAILURE_MS);
        server.await.unwrap();
        invalidate_models_cache(Some("prov-models-empty"));
    }

    #[test]
    fn direct_providers_json_edit_invalidates_models_cache() {
        let dir = std::env::temp_dir().join(format!("provider-ledger-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _home = crate::test_env::HomeEnvGuard::set(dir.clone());
        let store = buddy_switch_core::modules::config::store_dir();
        std::fs::create_dir_all(&store).expect("store dir");
        let ledger = store.join("providers.json");
        std::fs::write(&ledger, r#"{"version":1,"providers":[{"id":"p1","name":"P","baseUrl":"https://a","apiKey":"k","apiFormat":"openai-chat"}]}"#).unwrap();
        // 首次同步只记录指纹，不清已有缓存。
        let _ = sync_models_cache_with_ledger();
        let cache = PROVIDER_MODELS_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        cache.lock().unwrap().insert(
            "p1|https://a|openai-chat||false|0|0".to_string(),
            ProviderModelsCacheEntry {
                fetched_at: 1,
                last_success_at: Some(1),
                models: Some(vec!["gpt-4o".to_string()]),
                failed: false,
            },
        );
        assert!(!sync_models_cache_with_ledger(), "内容未变不应清缓存");
        assert_eq!(cache.lock().unwrap().len(), 1);
        // 绕过宿主直接改 providers.json（相同长度也应被内容指纹捕获）。
        std::fs::write(&ledger, r#"{"version":1,"providers":[{"id":"p1","name":"Q","baseUrl":"https://a","apiKey":"k","apiFormat":"openai-chat"}]}"#).unwrap();
        assert!(sync_models_cache_with_ledger(), "直接改文件应触发缓存失效");
        assert!(PROVIDER_MODELS_CACHE.get().unwrap().lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn protocol_slot_tokens_cover_all_wires() {
        assert_eq!(protocol_slot_token(UpstreamWire::Chat), "chat");
        assert_eq!(protocol_slot_token(UpstreamWire::Responses), "responses");
        assert_eq!(protocol_slot_token(UpstreamWire::Anthropic), "anthropic");
        assert_eq!(protocol_slot_token(UpstreamWire::Gemini), "gemini");
    }

    #[test]
    fn select_key_candidates_enforces_model_and_protocol_restrictions() {
        use buddy_switch_core::modules::providers::ProviderKey;
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-keys".into();
        rt.api_key = "kb".into();
        rt.routing = Some("order".into());
        let mut a = ProviderKey {
            api_key: "ka".into(),
            weight: 1,
            enabled: true,
            models: vec!["gpt-4o*".into()],
            protocol: Some("chat".into()),
            ..Default::default()
        };
        a.proxy = Some("http://127.0.0.1:7890".into());
        let b = ProviderKey {
            api_key: "kb".into(),
            weight: 1,
            enabled: true,
            models: vec!["claude-*".into()],
            protocol: Some("anthropic".into()),
            ..Default::default()
        };
        let c = ProviderKey {
            api_key: "kc".into(),
            weight: 1,
            enabled: true,
            protocol: Some("responses".into()),
            ..Default::default()
        };
        rt.keys = vec![a, b, c];

        // gpt-4o-mini + chat：只有 ka 合格；主 key = kb 在池内且被过滤 ⇒ 不兜底。
        let picked = select_key_candidates(&rt, false, &rt.api_key, "gpt-4o-mini", "gpt-4o-mini", "chat")
            .expect("应有合格 Key");
        assert_eq!(picked, vec!["ka".to_string()]);

        // 槽位自带独立 key：不走池、不受池限制。
        let own = select_key_candidates(&rt, true, "slot-key", "claude-x", "claude-x", "anthropic")
            .expect("槽位 key 不受池过滤");
        assert_eq!(own, vec!["slot-key".to_string()]);

        // 请求协议 anthropic + 模型 gpt-4o：ka 协议不符、kb 模型不符、kc 协议不符 ⇒ 400 无合格 Key。
        let error = select_key_candidates(&rt, false, &rt.api_key, "gpt-4o", "gpt-4o", "anthropic")
            .expect_err("全部被过滤应报错");
        assert_eq!(error.status, StatusCode::BAD_REQUEST);
        assert_eq!(error.code, "provider_no_eligible_key");
        assert!(error.message.contains("gpt-4o"), "{}", error.message);
        assert!(error.message.contains("anthropic"), "{}", error.message);

        // 没有池内 Key：保留旧行为，主 key 兜底。
        let mut no_pool = runtime("openai-chat", BTreeMap::new());
        no_pool.api_key = "only".into();
        assert_eq!(
            select_key_candidates(&no_pool, false, "only", "m", "m", "chat").unwrap(),
            vec!["only".to_string()]
        );
    }

    #[test]
    fn build_client_with_proxy_honors_key_proxy_and_reports_invalid_url() {
        let rt = runtime("openai-chat", BTreeMap::new());
        // 合法代理地址：客户端能构建（不发起连接）。
        let ok = build_client_with_proxy(&rt, "gpt-4o", Some("http://127.0.0.1:7890"));
        assert!(ok.is_ok(), "合法 key 级代理应可构建：{:?}", ok.err().map(|e| e.message));
        // 非法代理地址：报既有代理错误口径（502 provider_upstream_error），由调用方尝试下一把 Key。
        let error = build_client_with_proxy(&rt, "gpt-4o", Some("not a url")).expect_err("非法代理应报错");
        assert_eq!(error.code, "provider_upstream_error");
        assert_eq!(error.status, StatusCode::BAD_GATEWAY);
    }

    #[test]
    fn catalog_effort_override_and_additional_tools_reach_upstream_body() {
        use buddy_switch_core::modules::providers::{ProviderCatalog, ProviderRequest};
        use serde_json::json;
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.catalog = Some(ProviderCatalog {
            effort_overrides: BTreeMap::from([
                ("fast".to_string(), "high".to_string()),
                ("gpt-5-real".to_string(), "low".to_string()),
            ]),
            ..Default::default()
        });
        let tool = json!({"type": "function", "function": {"name": "extra_tool"}});
        let cfg = ProviderRequest {
            additional_tools: vec![tool.clone()],
            ..Default::default()
        };
        // 请求侧别名 fast 命中 → reasoning_effort 改写；tools 缺省时新建并追加。
        let mut body = json!({"model": "gpt-5-real", "reasoning_effort": "minimal"});
        apply_catalog_and_tool_overrides(&rt, Some(&cfg), "fast", "gpt-5-real", &mut body);
        assert_eq!(body["reasoning_effort"], json!("high"), "请求侧别名优先于上游 id");
        assert_eq!(body["tools"], json!([tool.clone()]));
        // 请求侧未命中、上游模型名命中 → 用上游模型名的覆盖值；已有 tools 数组追加不重复。
        let mut body2 = json!({"reasoning": {"effort": "minimal"}, "tools": [tool.clone()]});
        apply_catalog_and_tool_overrides(&rt, Some(&cfg), "alias-unlisted", "gpt-5-real", &mut body2);
        assert_eq!(body2["reasoning"]["effort"], json!("low"));
        assert_eq!(body2["tools"].as_array().unwrap().len(), 1, "同值工具不重复追加");
        // 没有覆盖配置 / 没有请求配置：请求体原样不动。
        let mut untouched = json!({"reasoning_effort": "minimal"});
        let plain = runtime("openai-chat", BTreeMap::new());
        apply_catalog_and_tool_overrides(&plain, None, "fast", "gpt-5-real", &mut untouched);
        assert_eq!(untouched, json!({"reasoning_effort": "minimal"}));
        // flex 开关：无 service_tier 时写 flex；调用方自带 priority 时保留。
        let flex_cfg = ProviderRequest {
            flex: Some(true),
            ..Default::default()
        };
        let mut flex_body = json!({"model": "m"});
        apply_catalog_and_tool_overrides(&plain, Some(&flex_cfg), "m", "m", &mut flex_body);
        assert_eq!(flex_body["service_tier"], json!("flex"));
        let mut priority_body = json!({"model": "m", "service_tier": "priority"});
        apply_catalog_and_tool_overrides(&plain, Some(&flex_cfg), "m", "m", &mut priority_body);
        assert_eq!(priority_body["service_tier"], json!("priority"));
    }

    #[test]
    fn build_client_surfaces_invalid_transport_tls_options() {
        use buddy_switch_core::modules::providers::ProviderTransport;
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.transport = Some(ProviderTransport {
            server_ca: Some("not a pem".into()),
            ..Default::default()
        });
        let error = build_client(&rt, "gpt-4o").expect_err("非法 serverCa 应报错");
        assert!(error.message.contains("serverCa"), "{}", error.message);
        let mut unpaired = runtime("openai-chat", BTreeMap::new());
        unpaired.transport = Some(ProviderTransport {
            client_cert: Some("cert-only".into()),
            ..Default::default()
        });
        let error = build_client(&unpaired, "gpt-4o").expect_err("缺少 clientKey 应报错");
        assert!(error.message.contains("成对"), "{}", error.message);

        // P4 `transport.serverPin`：非法指纹在 client 构建期就拒绝（不拖到请求阶段）。
        let mut pinned = runtime("openai-chat", BTreeMap::new());
        pinned.transport = Some(ProviderTransport {
            server_pin: Some("not-a-fingerprint".into()),
            ..Default::default()
        });
        let error = build_client(&pinned, "gpt-4o").expect_err("非法 serverPin 应报错");
        assert_eq!(error.status, StatusCode::BAD_GATEWAY);
        assert!(
            error.message.contains("指纹") || error.message.to_ascii_lowercase().contains("pin"),
            "{}",
            error.message
        );
    }

    // ─────────────────── Organizer：provider.rs 接线端到端（离线 mock）───────────────────

    fn p4_test_state(tag: &str) -> (UnifiedGatewayState, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-provider-p4-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = UnifiedGatewayState::with_parts(
            crate::unified::config::UnifiedGatewayConfig::default(),
            crate::unified::apikey::UnifiedApiKeyStore::new(dir.join("keys.json")),
            crate::key_usage::KeyUsageStore::new(dir.join("usage.json")),
        );
        state.budget = Arc::new(crate::key_budget::BudgetStore::new(dir.join("budgets.json")));
        (state, dir)
    }

    fn p4_test_actor(dir: &std::path::Path) -> KeyActor {
        let usage = Arc::new(crate::key_usage::KeyUsageStore::new(
            dir.join("actor-usage.json"),
        ));
        KeyActor::new(
            "key-provider-p4",
            crate::apikey::KeyPolicy::default(),
            usage,
            "unified",
        )
    }

    const P4_CHAT_OK: &str = r#"{"id":"chatcmpl-p4","object":"chat.completion","choices":[{"index":0,"message":{"role":"assistant","content":"hi"},"finish_reason":"stop"}],"usage":{"prompt_tokens":1000,"completion_tokens":500,"total_tokens":1500}}"#;

    /// 本地 mock 上游：按 `replies` 顺序逐个连接回包；返回地址与「收到的原始请求」句柄。
    async fn p4_spawn_upstream(
        replies: Vec<(u16, &'static str)>,
    ) -> (std::net::SocketAddr, tokio::task::JoinHandle<Vec<String>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let mut requests = Vec::new();
            for (status, body) in replies {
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
                requests.push(String::from_utf8_lossy(&buf).to_string());
                let response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.flush().await;
            }
            requests
        });
        (addr, handle)
    }

    /// 慢上游：接受连接并读完请求后延迟 `delay_ms` 再回 200（用于首字超时）。
    async fn p4_spawn_slow_upstream(delay_ms: u64) -> std::net::SocketAddr {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf).await;
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{P4_CHAT_OK}",
                    P4_CHAT_OK.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });
        addr
    }

    fn p4_chat_body(extra: Value) -> Bytes {
        let mut body = json!({"model":"gpt-5","messages":[{"role":"user","content":"hi"}]});
        if let (Some(object), Some(extra_object)) = (body.as_object_mut(), extra.as_object()) {
            for (name, value) in extra_object {
                object.insert(name.clone(), value.clone());
            }
        }
        Bytes::from(serde_json::to_vec(&body).unwrap())
    }

    #[tokio::test]
    async fn p4_relay_runtime_pass_errors_returns_upstream_error_without_rotating_keys() {
        use buddy_switch_core::modules::providers::{ProviderKey, ProviderRequest};
        let (addr, handle) = p4_spawn_upstream(vec![(503, r#"{"error":"overloaded"}"#)]).await;
        let (state, dir) = p4_test_state("pass-errors");
        let actor = p4_test_actor(&dir);
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-p4-passthrough".into();
        rt.base_url = format!("http://{addr}/v1");
        rt.keys = vec![
            ProviderKey { api_key: "k1".into(), weight: 1, enabled: true, ..Default::default() },
            ProviderKey { api_key: "k2".into(), weight: 1, enabled: true, ..Default::default() },
        ];
        rt.request = Some(ProviderRequest { pass_errors: Some(true), ..Default::default() });
        let response = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({})),
            "gpt-5",
            &actor,
        )
        .await
        .expect("passErrors 应原样返回上游错误响应");
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(&bytes[..], br#"{"error":"overloaded"}"#);
        let requests = handle.await.unwrap();
        assert_eq!(requests.len(), 1, "passErrors 不得换 Key 重试");
    }

    #[tokio::test]
    async fn b3_reject_learning_strips_unsupported_field_and_retries_same_key() {
        use buddy_switch_core::modules::providers::ProviderKey;
        crate::outbound::reject_learning::clear_learned();
        let (addr, handle) = p4_spawn_upstream(vec![
            (400, r#"{"error":{"message":"Unrecognized request argument supplied: reasoning_effort"}}"#),
            (200, P4_CHAT_OK),
        ])
        .await;
        let (state, dir) = p4_test_state("reject-learning");
        let actor = p4_test_actor(&dir);
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-b3".into();
        rt.base_url = format!("http://{addr}/v1");
        rt.api_key = "kb".into();
        rt.keys = vec![ProviderKey {
            api_key: "k-b3".into(),
            weight: 1,
            enabled: true,
            id: Some("k-b3".into()),
            ..Default::default()
        }];
        let response = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({"reasoning_effort": "high"})),
            "gpt-5",
            &actor,
        )
        .await
        .expect("去字段重试后应成功");
        assert_eq!(response.status(), StatusCode::OK);
        let requests = handle.await.unwrap();
        assert_eq!(requests.len(), 2, "400 后应同 Key 重试一次");
        assert!(
            requests[0].contains("reasoning_effort"),
            "首次请求应带着该字段"
        );
        assert!(
            !requests[1].contains("reasoning_effort"),
            "重试请求应已剥离该字段"
        );

        // 同 host + 同模型族的下一次请求：出站前直接不带该字段（进程内记忆，不落盘）。
        let (addr2, handle2) = p4_spawn_upstream(vec![(200, P4_CHAT_OK)]).await;
        rt.base_url = format!("http://{addr2}/v1");
        let response = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({"reasoning_effort": "low"})),
            "gpt-5",
            &actor,
        )
        .await
        .expect("记忆后请求应成功");
        assert_eq!(response.status(), StatusCode::OK);
        let requests = handle2.await.unwrap();
        assert_eq!(requests.len(), 1, "已学到的字段不应再触发 400 重试");
        assert!(
            !requests[0].contains("reasoning_effort"),
            "出站前应直接剥离已学字段"
        );
        crate::outbound::reject_learning::clear_learned();
    }

    #[tokio::test]
    async fn p4_relay_runtime_blocks_key_over_spend_cap_before_sending() {
        use buddy_switch_core::modules::providers::{ProviderKey, ProviderKeyCaps};
        let (state, dir) = p4_test_state("key-cap");
        let actor = p4_test_actor(&dir);
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-p4-keycap".into();
        // 不可达地址：若真发请求会得到 502，而不是预算拦截的 429。
        rt.base_url = "http://127.0.0.1:1/v1".into();
        // 主 Key 即池内这把受封顶约束的 Key（否则主 Key 会被当兜底候选追加，不配封顶）。
        rt.api_key = "k-cap".into();
        rt.keys = vec![ProviderKey {
            api_key: "k-cap".into(),
            weight: 1,
            enabled: true,
            id: Some("key-alpha".into()),
            caps: Some(ProviderKeyCaps { daily_amount: Some(1.0), ..Default::default() }),
            ..Default::default()
        }];
        // 预先记账超限（keys.id 归因 `key-alpha`，账本键 `provider:{id}:key-alpha`）。
        state.budget.record_provider_key_usage(&rt.id, "key-alpha", 5.0, 100, 0);
        let error = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({})),
            "gpt-5",
            &actor,
        )
        .await
        .expect_err("超限 Key 应被前置拦截");
        assert_eq!(error.status, StatusCode::TOO_MANY_REQUESTS, "code={} msg={}", error.code, error.message);
        assert_eq!(error.code, "provider_key_budget_exhausted");
    }

    #[tokio::test]
    async fn p5_quota_budget_and_key_spend_caps_block_before_sending() {
        use buddy_switch_core::modules::providers::{ProviderKey, ProviderQuota};
        let (state, dir) = p4_test_state("quota-caps");
        let actor = p4_test_actor(&dir);
        // 不可达地址：若真发请求会得到 502，而不是预算拦截的 429。
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-p5-quota".into();
        rt.base_url = "http://127.0.0.1:1/v1".into();
        rt.api_key = "k-quota".into();
        rt.quota = Some(ProviderQuota {
            budget: Some(1.0),
            ..Default::default()
        });
        // 供应商级汇总：记两笔共 2.0（同时落 `provider:{id}` 与 Key 级）。
        state.budget.record_provider_key_usage(&rt.id, "key-quota", 1.2, 100, 0);
        state.budget.record_provider_key_usage(&rt.id, "key-quota", 0.8, 100, 0);
        let error = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({})),
            "gpt-5",
            &actor,
        )
        .await
        .expect_err("月度预算用尽应被前置拦截");
        assert_eq!(error.status, StatusCode::TOO_MANY_REQUESTS, "code={} msg={}", error.code, error.message);
        assert_eq!(error.code, "provider_budget_exhausted");

        // quota.keySpendCaps：按 Key 归因名（id）封顶；供应商预算不设卡，仅 Key 封顶拦截。
        rt.quota = Some(ProviderQuota {
            budget: None,
            key_spend_caps: BTreeMap::from([("key-quota".to_string(), 1.0)]),
            ..Default::default()
        });
        rt.keys = vec![ProviderKey {
            api_key: "k-quota".into(),
            weight: 1,
            enabled: true,
            id: Some("key-quota".into()),
            ..Default::default()
        }];
        let error = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({})),
            "gpt-5",
            &actor,
        )
        .await
        .expect_err("quota.keySpendCaps 超限应被前置拦截");
        assert_eq!(error.status, StatusCode::TOO_MANY_REQUESTS, "code={} msg={}", error.code, error.message);
        assert_eq!(error.code, "provider_key_budget_exhausted");

        // 预算远高于已用：放行到上游（不可达地址 ⇒ 502，而非 429 预算拦截）。
        rt.quota = Some(ProviderQuota {
            budget: Some(100.0),
            key_spend_caps: BTreeMap::from([("key-quota".to_string(), 50.0)]),
            ..Default::default()
        });
        let error = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({})),
            "gpt-5",
            &actor,
        )
        .await
        .expect_err("不可达上游应返回网关错误");
        assert_eq!(error.status, StatusCode::BAD_GATEWAY, "code={} msg={}", error.code, error.message);
    }

    #[tokio::test]
    async fn p4_relay_runtime_pin_upstream_keeps_single_candidate_key() {
        use buddy_switch_core::modules::providers::{ProviderKey, ProviderRequest};
        let (addr, handle) = p4_spawn_upstream(vec![(503, r#"{"error":"busy"}"#)]).await;
        let (state, dir) = p4_test_state("pin-upstream");
        let actor = p4_test_actor(&dir);
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-p4-pin".into();
        rt.base_url = format!("http://{addr}/v1");
        rt.keys = vec![
            ProviderKey { api_key: "k1".into(), weight: 1, enabled: true, ..Default::default() },
            ProviderKey { api_key: "k2".into(), weight: 1, enabled: true, ..Default::default() },
        ];
        rt.request = Some(ProviderRequest { pin_upstream: Some(true), ..Default::default() });
        let error = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({})),
            "gpt-5",
            &actor,
        )
        .await
        .expect_err("pinUpstream 只打首个候选，503 直接返回不换 Key");
        assert_eq!(error.status, StatusCode::SERVICE_UNAVAILABLE, "{}", error.message);
        let requests = handle.await.unwrap();
        assert_eq!(requests.len(), 1, "pinUpstream 不得轮换到第二把 Key");
    }

    #[tokio::test]
    async fn p4_relay_runtime_patience_retries_same_key_after_failure() {
        use buddy_switch_core::modules::providers::{ProviderFailover, ProviderKey};
        let (addr, handle) = p4_spawn_upstream(vec![
            (500, r#"{"error":"transient"}"#),
            (200, P4_CHAT_OK),
        ])
        .await;
        let (state, dir) = p4_test_state("patience");
        let actor = p4_test_actor(&dir);
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-p4-patience".into();
        rt.base_url = format!("http://{addr}/v1");
        rt.api_key = "kb".into();
        rt.keys = vec![ProviderKey {
            api_key: "k-only".into(),
            weight: 1,
            enabled: true,
            ..Default::default()
        }];
        rt.keys[0].api_key = "k-only".into();
        rt.failover = Some(ProviderFailover { patience_ms: Some(800), ..Default::default() });
        rt.routing = Some("order".into());
        let response = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({})),
            "gpt-5",
            &actor,
        )
        .await
        .expect("耐心期内应重试并成功");
        assert_eq!(response.status(), StatusCode::OK);
        let requests = handle.await.unwrap();
        assert_eq!(requests.len(), 2, "patienceMs 应触发同一 Key 再试一轮");
    }

    #[tokio::test]
    async fn p4_relay_runtime_first_token_timeout_returns_gateway_error() {
        use buddy_switch_core::modules::providers::ProviderFailover;
        let addr = p4_spawn_slow_upstream(400).await;
        let (state, dir) = p4_test_state("first-token");
        let actor = p4_test_actor(&dir);
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-p4-first-token".into();
        rt.base_url = format!("http://{addr}/v1");
        rt.failover = Some(ProviderFailover {
            first_token_timeout_ms: Some(60),
            ..Default::default()
        });
        let error = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({})),
            "gpt-5",
            &actor,
        )
        .await
        .expect_err("首字超时应失败");
        assert_eq!(error.status, StatusCode::BAD_GATEWAY);
        assert!(error.message.contains("首字超时"), "{}", error.message);
    }

    #[tokio::test]
    async fn p4_relay_runtime_records_key_id_plan_and_billing_scopes() {
        use buddy_switch_core::modules::providers::{ProviderKey, ProviderPricing};
        let (addr, handle) = p4_spawn_upstream(vec![(200, P4_CHAT_OK)]).await;
        let (state, dir) = p4_test_state("bill");
        let actor = p4_test_actor(&dir);
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-p4-bill".into();
        rt.base_url = format!("http://{addr}/v1");
        rt.api_key = "kb".into();
        rt.keys = vec![ProviderKey {
            api_key: "k-bill".into(),
            weight: 1,
            enabled: true,
            id: Some("key-bill".into()),
            plan: Some("pro".into()),
            ..Default::default()
        }];
        rt.pricing = Some(ProviderPricing {
            count_free: Some(true),
            billing: Some("plan".into()),
            ..Default::default()
        });
        let response = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({})),
            "gpt-5",
            &actor,
        )
        .await
        .expect("应成功回包");
        assert_eq!(response.status(), StatusCode::OK);
        let _ = handle.await.unwrap();
        // countFree：成本封顶按 0 记。
        let (today, month, total) = state.budget.provider_key_spent("prov-p4-bill", "key-bill");
        assert_eq!((today, month, total), (0.0, 0.0, 0.0));
        // 归因/归集作用域均已落账（tokens 仍记账：1500）。
        let persisted = std::fs::read_to_string(dir.join("budgets.json")).expect("budgets.json");
        let value: Value = serde_json::from_str(&persisted).expect("budgets.json 应合法");
        let keys = value["keys"].as_object().expect("keys map");
        let key_entry = keys
            .get("provider:prov-p4-bill:key-bill")
            .unwrap_or_else(|| panic!("缺 keys.id 归因作用域，keys={:?}", keys.keys().collect::<Vec<_>>()));
        let window_usage = key_entry["windowUsage"].as_object().expect("windowUsage");
        assert!(
            window_usage.values().any(|v| v.as_f64().unwrap_or(0.0) >= 1500.0),
            "key 作用域应记入 tokens 用量：{window_usage:?}"
        );
        // 供应商级汇总键 `provider:{id}`：与 providers_quota.rs 预算状态 / 用量探针读取口径一致。
        let aggregate = keys
            .get("provider:prov-p4-bill")
            .unwrap_or_else(|| panic!("缺供应商级汇总作用域，keys={:?}", keys.keys().collect::<Vec<_>>()));
        let aggregate_usage = aggregate["windowUsage"].as_object().expect("windowUsage");
        assert!(
            aggregate_usage.values().any(|v| v.as_f64().unwrap_or(0.0) >= 1500.0),
            "供应商级汇总应记入 tokens 用量：{aggregate_usage:?}"
        );
        assert!(
            keys.contains_key("provplan:prov-p4-bill:key-bill@pro"),
            "缺 keys.plan 套餐归因作用域：{:?}",
            keys.keys().collect::<Vec<_>>()
        );
        assert!(
            keys.contains_key("billing:prov-p4-bill:plan"),
            "缺 pricing.billing 计费模式归集作用域：{:?}",
            keys.keys().collect::<Vec<_>>()
        );
    }

    #[tokio::test]
    async fn p4_relay_runtime_binds_session_sticky_key_after_success() {
        let (addr, handle) = p4_spawn_upstream(vec![(200, P4_CHAT_OK)]).await;
        let (state, dir) = p4_test_state("sticky");
        let actor = p4_test_actor(&dir);
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-p4-sticky".into();
        rt.base_url = format!("http://{addr}/v1");
        rt.api_key = "kb".into();
        let response = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({"metadata": {"conversation_id": "sess-p4-1"}})),
            "gpt-5",
            &actor,
        )
        .await
        .expect("应成功回包");
        assert_eq!(response.status(), StatusCode::OK);
        let _ = handle.await.unwrap();
        let binding_key = "prov|prov-p4-sticky|sess-p4-1";
        let now = buddy_switch_core::modules::config::now_ms();
        let table = provider_sticky().lock().unwrap();
        assert_eq!(
            table.get(binding_key, now),
            Some("kb"),
            "成功后应把本次使用的 Key 写入会话粘性表"
        );
    }

    #[tokio::test]
    async fn p4_relay_runtime_delegates_account_pool_providers() {
        use buddy_switch_core::modules::providers::ProviderAccountPool;
        let (state, dir) = p4_test_state("account-pool");
        let actor = p4_test_actor(&dir);
        let mut rt = runtime("openai-chat", BTreeMap::new());
        rt.id = "prov-p4-pool".into();
        // 配置了 `accountPool.agentId`：relay_runtime 应委派账号池转发（作用域过滤后无账号）。
        rt.account_pool = Some(ProviderAccountPool {
            agent_id: Some("grokbuild".into()),
            scopes: vec!["p4-no-such-scope".into()],
            ..Default::default()
        });
        let error = relay_runtime(
            &state,
            &rt,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            p4_chat_body(json!({})),
            "grok-4",
            &actor,
        )
        .await
        .expect_err("账号池无合格账号应报错");
        assert_eq!(error.code, "upstream_no_account");
    }
}
