//! 上游账本（2API）driver —— 多账号选号 / 冷却 / 三协议入站 / 模型清单探测 / 统一记账。
//!
//! 设计依据：`docs/specs/GATEWAY-ALL-SOURCES.md` §5（请求管线）/ §6.1（driver 规格）。
//!
//! # 两类入口
//! - [`relay`]：统一入口轮换模式。读账号池 → 白名单 / 固定账号过滤 → 粘性 + LRU 选号 →
//!   逐候选转发（命中冷却跳过、429/401/5xx 分类记账）→ 成功记账并写粘性绑定。
//! - [`relay_fixed`]：独立兼容端口薄壳。只试调用方给定的单个账号（转发前若账本账号临期且
//!   有刷新令牌则先续期写回），不写冷却、不写 `last_error`、不轮换；成功照常记账。
//!
//! # 入站 × 上游协议矩阵（§6.2）
//!
//! | 上游协议 | Chat 入站 | Messages 入站 | Responses 入站 |
//! |:--|:--|:--|:--|
//! | `openai` | 原生 chat 透传 | `protocol::anthropic` 转 chat，回包转 Anthropic | `protocol::responses` 转 chat，回包转 Responses |
//! | `anthropic` | `upstream_relay` chat→anthropic，归一化回 OpenAI chat | 原生 Anthropic messages | 400 `source_protocol_unsupported` |
//! | `gemini` | `upstream_relay` chat→gemini，归一化回 OpenAI chat | 400 | 400 |

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::stream::BoxStream;
use futures_util::{Stream, StreamExt};
use serde_json::{json, Value};

use buddy_switch_core::modules::auth_center::adapters;
use buddy_switch_core::modules::auth_center::http::HttpRequest;
use buddy_switch_core::modules::config;
use buddy_switch_core::modules::gateway_rests::{self, RestReason};
use buddy_switch_core::modules::gateway_sources::{self, SourceKind, SourceRef, SourceSpec};
use buddy_switch_core::modules::providers::{ProviderAccountPool, ProviderRuntime};
use buddy_switch_core::modules::upstream_accounts::{self, AuthorizedAccountInput, AccountRuntime};
use buddy_switch_core::modules::upstream_providers::{self, UpstreamAdapter};
use buddy_switch_core::modules::upstream_relay::{self as relay, RelayProtocol};

use crate::account_strategy::{self, PoolRelayConstraint};
use crate::apikey::KeyActor;
use crate::protocol::anthropic::{self as anth_protocol};
use crate::protocol::openai::CompletionAccumulator;
use crate::protocol::responses::{self as resp_protocol};
use crate::session_headers;
use crate::unified::state::UnifiedGatewayState;
use super::stream_convert::{is_done_event, parse_sse_event, OpenAiStreamTranslator};
use super::{
    bill_after_response_with_account, record_source_decision, usage_from_json, InboundProtocol, SourceError,
    SourceResult, UsageTokens,
};

/// 统一入口内部响应头：携带本次命中的上游账号 id，由 `unified::routes` 读出写请求日志后移除。
pub const ACCOUNT_HEADER: &str = "x-buddy-upstream-account";

/// 轮换模式的选号 / 轮换开关。
#[derive(Debug, Clone)]
pub struct RelayOptions {
    /// 固定只用该账号（绕过选号 / 冷却 / 轮换）；找不到 → 400 `upstream_no_account`。
    pub fixed_account: Option<String>,
    /// Key 策略下发的账号白名单（`scope_mode=Selected`）；`None` 不过滤。
    pub account_whitelist: Option<Vec<String>>,
    /// 单次请求最多尝试几个账号。
    pub max_rotate: usize,
    /// 粘性绑定 TTL（毫秒）；`<= 0` 表示不写粘性。
    pub sticky_ttl_ms: i64,
}

/// 首字节前的失败分类（决定是否换号 / 写哪一类冷却 / 报错映射）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailureClass {
    /// 401 / 一般 403：凭据失效，写账号 `last_error`，不冷却。
    Unauthorized,
    /// 403 账号停用 / 封禁（`account_inactive` 等）：按 [`RestReason::Suspended`] 长冷却，
    /// **不写凭据吊销**（账号没被吊销，只是被上游停用），换下一个账号。
    AccountInactive,
    /// 429 普通限流：按退避阶梯冷却。
    RateLimit,
    /// 429 / 402 配额耗尽：固定窗口冷却。
    Quota,
    /// 5xx / 连接失败 / 超时：不冷却，换下一个。
    Transient,
    /// 其它 4xx：客户端错误，**不换号**，原样透传。
    FatalRequest,
}

/// 一次候选尝试的失败结果。
#[derive(Debug, Clone)]
struct AttemptFailure {
    class: FailureClass,
    status: u16,
    message: String,
    retry_after: Option<u64>,
}

/// 选号结果（进程内，纯函数产出）。
#[derive(Debug, Clone)]
struct Picked {
    account_id: String,
    reason: &'static str,
}

/// 进程内粘性表：`{source_id}|{session}` → `(account_id, expires_at_ms)`。
static STICKY: OnceLock<Mutex<HashMap<String, (String, i64)>>> = OnceLock::new();

/// 进程内 LRU 近似：`(source_id, account_id)` → 最近一次被选中的毫秒时间戳（重启清零）。
/// 同毫秒内并列时按账号列表顺序（稳定排序）。
static LAST_USED: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();

fn last_used_key(source_id: &str, account_id: &str) -> String {
    format!("{source_id}|{account_id}")
}

fn last_used_snapshot() -> HashMap<String, i64> {
    LAST_USED
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

fn mark_last_used(source_id: &str, account_id: &str, now: i64) {
    if let Ok(mut guard) = LAST_USED.get_or_init(|| Mutex::new(HashMap::new())).lock() {
        guard.insert(last_used_key(source_id, account_id), now);
    }
}

#[derive(Clone)]
struct ModelsCacheEntry {
    fetched_at: i64,
    /// 最近一次成功取得清单的时间（刷新失败保留旧值时仍指向真正的成功时间）。
    last_success_at: Option<i64>,
    models: Option<Vec<String>>,
    /// 最近一次刷新是否失败（失败但保留上次成功时，TTL 仍按失败负缓存 60s 算）。
    failed: bool,
}

/// 上游模型目录快照（低 7）：来源标记与时间必须反映真实缓存状态。
#[derive(Debug, Clone, Default)]
pub struct ModelsCatalog {
    /// 模型 ids；`None` = 拿不到（unavailable）。
    pub ids: Option<Vec<String>>,
    /// `live`（本次实时拉取）/ `cached`（命中本地缓存或上次成功值）/ `builtin`（adapter 静态表）/ `unavailable`。
    pub source: &'static str,
    pub fetched_at: Option<i64>,
    pub note: Option<String>,
}
/// 模型清单缓存：cache key → 条目；`models = None` 为失败负缓存。
static MODELS_CACHE: OnceLock<Mutex<HashMap<String, ModelsCacheEntry>>> = OnceLock::new();

/// 流式记账回调槽：流结束（`Ok` 尾帧 / `Err` / 被 drop 前显式调用）时弹出执行一次。
type BillSlot = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;
/// SSE 尾部缓冲（已转发帧的最近 `TAIL_LIMIT` 字符），流末用于提取 usage。
type TailBuf = Arc<Mutex<String>>;
/// 上游字节流（`reqwest::Response::bytes_stream()` 的统一装箱形态）。
type UpstreamBytes = Pin<Box<dyn Stream<Item = Result<Bytes, reqwest::Error>> + Send>>;

const MODELS_TTL_SUCCESS_MS: i64 = 10 * 60 * 1000;
const MODELS_TTL_FAILURE_MS: i64 = 60 * 1000;
/// 粘性 / 模型缓存尾部保留上限（字符），避免长 SSE 把内存顶爆。
const TAIL_LIMIT: usize = 64 * 1024;

// ─────────────────────────── 公开入口：轮换模式 ───────────────────────────

/// 统一入口上游账本转发：选号 → 逐候选转发 → 成功记账 / 粘性绑定。
/// 统一入口上游账本转发（无账号池约束，行为与既有路径零变化）。
#[allow(clippy::too_many_arguments)]
pub async fn relay(
    state: &UnifiedGatewayState,
    spec: &SourceSpec,
    inbound: InboundProtocol,
    headers: &HeaderMap,
    body: Bytes,
    bare: &str,
    actor: &KeyActor,
    options: RelayOptions,
) -> SourceResult {
    relay_inner(state, spec, inbound, headers, body, bare, actor, options, None, None).await
}

/// 统一入口内部转发：`pool` 为 `Some` 时应用账号池筛选 / 封顶 / 专属代理 / 续期 / 记账；
/// `server_pin` 为 provider `transport.serverPin`（仅 provider 池入口透传，普通路由为 `None`）。
#[allow(clippy::too_many_arguments)]
async fn relay_inner(
    state: &UnifiedGatewayState,
    spec: &SourceSpec,
    inbound: InboundProtocol,
    headers: &HeaderMap,
    body: Bytes,
    bare: &str,
    actor: &KeyActor,
    options: RelayOptions,
    pool: Option<&PoolRelayConstraint>,
    server_pin: Option<&str>,
) -> SourceResult {
    let agent_id = match &spec.source {
        SourceRef::Upstream { agent_id } => agent_id.clone(),
        _ => {
            return Err(SourceError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "api_error",
                "upstream_source_invalid",
                "来源不是上游账本（Upstream）",
            ));
        }
    };
    let client_cfg = state.config_snapshot().await;
    let build_client = |total: Option<Duration>| {
        outbound_client_for(&client_cfg, total).map_err(|error| {
            SourceError::new(
                StatusCode::BAD_GATEWAY,
                "api_error",
                "upstream_client_failed",
                format!("上游出站客户端初始化失败：{error}"),
            )
        })
    };

    let wait = Duration::from_millis(client_cfg.queue_max_wait_ms.max(1));
    let source_key = format!(
        "up|src|{}|c{}|r{}",
        spec.id, client_cfg.source_max_concurrency, client_cfg.source_max_rpm
    );
    let _source_permit = match super::throttle::acquire(
        &source_key,
        client_cfg.source_max_concurrency,
        client_cfg.source_max_rpm,
        wait,
    )
    .await
    {
        Ok(permit) => permit,
        Err(reason) => {
            record_source_decision(spec, bare, &[], None, Some(actor));
            return Err(SourceError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limit_error",
                "source_rate_limited",
                format!("来源 `{}` 排队超时（{reason}），请稍后再试。", spec.id),
            ));
        }
    };

    let body_json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let stream = body_json
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let Some(adapter) = upstream_providers::adapter_for(&agent_id) else {
        record_source_decision(spec, bare, &[], None, Some(actor));
        return Err(SourceError::new(
            StatusCode::BAD_GATEWAY,
            "api_error",
            "upstream_adapter_missing",
            "未找到该上游的协议适配器",
        ));
    };

    let mut accounts = gateway_sources::upstream_accounts(&agent_id);
    if let Some(list) = &options.account_whitelist {
        let whitelist: HashSet<&str> = list.iter().map(String::as_str).collect();
        accounts.retain(|account| whitelist.contains(account.id.as_str()));
    }
    // P4 账号池静态筛选：scopes / accountIds / accountModels。
    if let Some(pool) = pool {
        accounts = account_strategy::filter_pool_accounts(&accounts, &pool.pool, bare);
    }

    // 固定账号：不走选号 / 冷却 / 轮换；失败不写 last_error / 不冷却（§5.6）。
    if let Some(fixed) = &options.fixed_account {
        let Some(account) = accounts
            .iter()
            .find(|account| &account.id == fixed && account.enabled && !account.credential.is_empty())
        else {
            record_source_decision(spec, bare, &[], None, Some(actor));
            return Err(SourceError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "api_error",
                "upstream_no_account",
                "固定账号不可用：请在「上游账本」页添加或启用该账号。",
            ));
        };
        let attempts = vec![(account.id.clone(), "fixed")];
        let client = match build_client(None) {
            Ok(client) => client,
            Err(error) => {
                record_source_decision(spec, bare, &attempts, None, Some(actor));
                return Err(error.with_account(Some(account.id.clone())));
            }
        };
        let _account_permit = match super::throttle::acquire(
            &format!(
                "up|acct|{}|{}|c{}|r{}",
                spec.id,
                account.id,
                client_cfg.account_max_concurrency,
                client_cfg.account_max_rpm
            ),
            client_cfg.account_max_concurrency,
            client_cfg.account_max_rpm,
            wait,
        )
        .await
        {
            Ok(permit) => permit,
            Err(reason) => {
                record_source_decision(spec, bare, &attempts, None, Some(actor));
                return Err(SourceError::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "rate_limit_error",
                    "source_rate_limited",
                    format!("上游账号 `{}` 排队超时（{reason}），请稍后再试。", account.id),
                )
                .with_account(Some(account.id.clone())));
            }
        };
        // B2 onProvider / onAccount：每次账号尝试各一次（HMAC 假名，不含正文）。
        if let Err(error) =
            super::run_attempt_hooks(&spec.id, bare, 0, &account.id, inbound.path()).await
        {
            record_source_decision(spec, bare, &attempts, None, Some(actor));
            return Err(error.with_account(Some(account.id.clone())));
        }
        let result = try_account(
            state,
            &adapter,
            account,
            inbound,
            headers,
            &body_json,
            stream,
            bare,
            actor,
            &client,
            None,
        )
        .await;
        match result {
            Ok(mut response) => {
                if let Ok(value) = axum::http::HeaderValue::from_str(&account.id) {
                    response.headers_mut().insert(ACCOUNT_HEADER, value);
                }
                super::attach_decision_headers(&mut response, &attempts, Some(&account.id));
                record_source_decision(
                    spec,
                    bare,
                    &attempts,
                    Some(&account.id),
                    Some(actor),
                );
                return Ok(response);
            }
            Err(error) => {
                record_source_decision(spec, bare, &attempts, None, Some(actor));
                return Err(try_error_to_source(error, false).with_account(Some(account.id.clone())));
            }
        }
    }

    let available: Vec<AccountRuntime> = accounts
        .into_iter()
        .filter(|account| account.enabled && !account.credential.is_empty())
        .filter(|account| match pool {
            Some(pool) => {
                let window_cap = pool.pool.window_caps.get(&account.id).copied();
                let amount_cap = pool.pool.amounts.get(&account.id).copied();
                state.budget.account_pool_within_caps(
                    &pool.provider_id,
                    &account.id,
                    window_cap,
                    amount_cap,
                )
            }
            None => true,
        })
        .collect();
    if available.is_empty() {
        record_source_decision(spec, bare, &[], None, Some(actor));
        return Err(SourceError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "api_error",
            "upstream_no_account",
            "没有可用上游账号：请在「上游账本」页添加或启用账号（或检查该 API Key 的账号白名单）。",
        ));
    }

    let now = config::now_ms();
    let resting = gateway_rests::resting_until_ms(&spec.id, now);
    let session_key = session_headers::session_key_of(&body_json, headers);
    let sticky_account = sticky_lookup(&spec.id, session_key.as_deref(), now);
    let last_used = last_used_snapshot();

    let mut budget_policy = actor.policy.budget_policy();
    budget_policy.windows = actor.budget_windows.clone();
    let has_account_windows = budget_policy.windows.iter().any(|limit| limit.account.is_some());
    // 按 Key 路由优先于来源级 `upstream_routing`（移植 magpie `access.Key.Routing`）。
    let routing_raw = actor
        .routing
        .as_deref()
        .or_else(|| client_cfg.upstream_routing.get(&spec.id).map(String::as_str));
    let route_namespace = format!("up|{}", spec.id);
    let all_candidates = pick_candidates_with_strategy(
        &spec.id,
        &available,
        &resting,
        sticky_account.as_deref(),
        &last_used,
        routing_raw,
        now,
    );
    let candidates: Vec<Picked> = if has_account_windows {
        all_candidates
            .into_iter()
            .filter(|candidate| {
                state.budget.account_within_budget_scoped(
                    "unified",
                    &actor.key_id,
                    &budget_policy,
                    &candidate.account_id,
                )
            })
            .collect()
    } else {
        all_candidates
    };
    if has_account_windows && candidates.is_empty() {
        record_source_decision(spec, bare, &[], None, Some(actor));
        return Err(SourceError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limit_error",
            "key_budget_exceeded",
            "API Key 预算失败：所有候选账号的账号窗口预算均已耗尽（window_budget）",
        ));
    }
    if candidates.is_empty() {
        // 一个候选都没试（无可用账号 / 白名单滤空 / 全部停用）：503 upstream_no_account（§5.2 第 6 步）。
        record_source_decision(spec, bare, &[], None, Some(actor));
        return Err(SourceError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "api_error",
            "upstream_no_account",
            "没有可用上游账号：请在「上游账本」页添加或启用账号（或检查该 API Key 的账号白名单）。",
        ));
    }

    // 条件路由规则子集（移植 magpie `grouprule.go`）：来源 id 命中规则时提前 `use` / `more`
    // 账号、移出被 `pause` 的账号（全部暂停时回落原候选）。固定账号路径不受规则影响。
    let candidates = match client_cfg.routing_rules.get(&spec.id) {
        Some(rules) if !rules.is_empty() => {
            use chrono::Timelike;
            let hour = chrono::Local::now().hour() as u8;
            let (ordered, _decision) = crate::routing_rules::apply_routing_rules(
                rules,
                &body_json,
                hour,
                candidates,
                |candidate| candidate.account_id.as_str(),
            );
            ordered
        }
        _ => candidates,
    };

    let max_rotate = match pool {
        Some(pool) if account_strategy::pool_auto_switch_off(&pool.pool) => 1,
        _ => options.max_rotate.max(1),
    };
    let mut attempts: Vec<(String, &'static str)> = Vec::new();
    let mut failures: Vec<AttemptFailure> = Vec::new();

    for candidate in candidates.iter().take(max_rotate) {
        let Some(account_ref) = available.iter().find(|account| account.id == candidate.account_id)
        else {
            continue;
        };
        let mut account = account_ref.clone();
        attempts.push((account.id.clone(), candidate.reason));
        mark_last_used(&spec.id, &account.id, now);
        super::routing::record_use(&route_namespace, &account.id);
        let send_started = std::time::Instant::now();

        // 转发前续期：codex/xai 且有刷新令牌、临期时先刷新写回；普通路由（无池）也自动续期，
        // 仅池 `keep_login == Some(false)` 显式 opt-out。刷新失败按 Unauthorized 换下一候选，不伪造成功。
        if should_refresh_before_forward(&account, pool, now) {
            match refresh_account_credential(&account).await {
                Ok(RefreshOutcome::Refreshed(updated)) => account = updated,
                Ok(RefreshOutcome::Unsupported) => {}
                Err(error) => {
                    failures.push(AttemptFailure {
                        class: FailureClass::Unauthorized,
                        status: 0,
                        message: format!("凭据续期失败：{error}"),
                        retry_after: None,
                    });
                    continue;
                }
            }
        }

        let account_concurrency = pool.map_or(client_cfg.account_max_concurrency, |pool| {
            account_strategy::pool_account_concurrency(
                &pool.pool,
                &account.id,
                client_cfg.account_max_concurrency,
            )
        });
        let account_proxy = pool.and_then(|pool| {
            account_strategy::pool_account_proxy(&pool.pool, &account.id)
        });
        let client = match pool_client_for(&client_cfg, account_proxy.as_deref(), None, server_pin) {
            Ok(client) => client,
            Err(error) => {
                record_source_decision(spec, bare, &attempts, None, Some(actor));
                return Err(SourceError::new(
                    StatusCode::BAD_GATEWAY,
                    "api_error",
                    "upstream_client_failed",
                    format!("账号 `{}` 出站客户端初始化失败：{error}", account.id),
                )
                .with_account(Some(account.id.clone())));
            }
        };
        let _account_permit = match super::throttle::acquire(
            &format!(
                "up|acct|{}|{}|c{}|r{}",
                spec.id,
                account.id,
                account_concurrency,
                client_cfg.account_max_rpm
            ),
            account_concurrency,
            client_cfg.account_max_rpm,
            wait,
        )
        .await
        {
            Ok(permit) => permit,
            Err(reason) => {
                record_source_decision(
                    spec,
                    bare,
                    &attempts,
                    None,
                    Some(actor),
                );
                return Err(SourceError::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "rate_limit_error",
                    "source_rate_limited",
                    format!("上游账号 `{}` 排队超时（{reason}），请稍后再试。", account.id),
                )
                .with_account(Some(account.id.clone())));
            }
        };
        // 排队阶段：从本轮尝试开始到拿到并发/RPM 槽位（含凭据续期与槽位等待）。
        let queue_ms = crate::timing::round_tenth(send_started.elapsed().as_secs_f64() * 1000.0);

        // B2 onProvider / onAccount：每次账号尝试各一次（attempt = 已尝试次数）。
        if let Err(error) = super::run_attempt_hooks(
            &spec.id,
            bare,
            attempts.len() as u32,
            &account.id,
            inbound.path(),
        )
        .await
        {
            record_source_decision(spec, bare, &attempts, None, Some(actor));
            return Err(error.with_account(Some(account.id.clone())));
        }

        let upstream_started = std::time::Instant::now();
        match try_account(
            state,
            &adapter,
            &account,
            inbound,
            headers,
            &body_json,
            stream,
            bare,
            actor,
            &client,
            pool,
        )
        .await
        {
            Ok(mut response) => {
                if let Ok(value) = axum::http::HeaderValue::from_str(&account.id) {
                    response.headers_mut().insert(ACCOUNT_HEADER, value);
                }
                super::attach_decision_headers(&mut response, &attempts, Some(&account.id));
                // 出站耗时拆解：排队（等槽位）+ 上游（发出 → 响应头），其余归网关自有。
                crate::timing::attach(
                    &mut response,
                    crate::timing::UpstreamTiming {
                        queue_ms,
                        upstream_ms: crate::timing::round_tenth(
                            upstream_started.elapsed().as_secs_f64() * 1000.0,
                        ),
                        asks: attempts.len() as u32,
                    },
                );
                gateway_rests::note_success(&spec.id, &account.id);
                super::routing::record_latency(
                    &route_namespace,
                    &account.id,
                    send_started.elapsed().as_millis() as i64,
                );
                if let Some(session) = &session_key {
                    sticky_bind(&spec.id, session, &account.id, options.sticky_ttl_ms, now);
                }
                // 成功即清掉账号上一次的错误标记（best-effort）。
                if account.last_error.is_some() {
                    let _ =
                        buddy_switch_core::modules::upstream_accounts::set_last_error(&account.id, None);
                    gateway_sources::invalidate_upstream_accounts();
                }
                record_source_decision(
                    spec,
                    bare,
                    &attempts,
                    Some(&account.id),
                    Some(actor),
                );
                return Ok(response);
            }
            Err(TryError::Source(error)) => {
                // 协议不支持 / 上游 base 缺失等「请求本身不可发」：不冷却、不换号，原样返回。
                record_source_decision(spec, bare, &attempts, None, Some(actor));
                return Err(error.with_account(Some(account.id.clone())));
            }
            Err(TryError::Attempt(fail)) => {
                apply_failure(&spec.id, &account, &fail, now);
                super::routing::forget_drain(&route_namespace, &account.id);
                let fatal = fail.class == FailureClass::FatalRequest;
                // 客户端错误（400/404/422 等）不换号，直接按统一错误信封透传上游状态与信息（§5.3）。
                if fatal {
                    record_source_decision(spec, bare, &attempts, None, Some(actor));
                    return Err(
                        fail_to_source_error(&fail, false).with_account(Some(account.id.clone()))
                    );
                }
                failures.push(fail);
            }
        }
    }

    let all_auth = failures.iter().all(|fail| {
        matches!(
            fail.class,
            FailureClass::Unauthorized | FailureClass::AccountInactive
        )
    });
    let any_inactive = failures
        .iter()
        .any(|fail| fail.class == FailureClass::AccountInactive);
    let (status, code) = if all_auth && any_inactive {
        (StatusCode::BAD_GATEWAY, "upstream_account_suspended")
    } else if all_auth {
        (StatusCode::BAD_GATEWAY, "upstream_account_unauthorized")
    } else {
        (StatusCode::BAD_GATEWAY, "upstream_all_accounts_failed")
    };
    let message = summarize_failures(&failures);
    record_source_decision(spec, bare, &attempts, None, Some(actor));
    let last_account = attempts.last().map(|(id, _)| id.clone());
    Err(SourceError::new(status, "api_error", code, message).with_account(last_account))
}

// ─────────────────────────── P4 账号池：公开入口 + keepLogin 续期 ───────────────────────────

/// 对外入口：Provider 账号池转发（`accountPool.*`）。
///
/// 内部按 `pool.agent_id` 组织 provider 专属上游 `SourceSpec`（不依赖注册表），把账号池约束与
/// `rt.failover.affinity_ttl_ms`（若 `Some > 0`）带进 relay；未配置账号池的既有 `relay()` 路径不受影响。
#[allow(clippy::too_many_arguments)]
pub async fn relay_provider_pool(
    state: &UnifiedGatewayState,
    rt: &ProviderRuntime,
    pool: &ProviderAccountPool,
    inbound: InboundProtocol,
    headers: &HeaderMap,
    body: Bytes,
    bare: &str,
    actor: &KeyActor,
) -> SourceResult {
    let agent_id = pool.agent_id.clone().unwrap_or_else(|| rt.id.clone());
    let spec = SourceSpec {
        id: format!("provider-pool:{}", rt.id),
        kind: SourceKind::Provider,
        source: SourceRef::Upstream { agent_id: agent_id.clone() },
        label_key: Cow::Borrowed("provider"),
        protocols: Vec::new(),
        default_on: false,
        order: 0,
        conflict: false,
    };
    let sticky_ttl_ms = rt
        .failover
        .as_ref()
        .and_then(|failover| failover.affinity_ttl_ms)
        .filter(|ttl| *ttl > 0)
        .map(|ttl| ttl as i64)
        .unwrap_or(0);
    let options = RelayOptions {
        fixed_account: None,
        account_whitelist: None,
        max_rotate: usize::MAX,
        sticky_ttl_ms,
    };
    let constraint = PoolRelayConstraint {
        provider_id: rt.id.clone(),
        pool: pool.clone(),
    };
    let server_pin = rt
        .transport
        .as_ref()
        .and_then(|transport| transport.server_pin.as_deref());
    relay_inner(
        state,
        &spec,
        inbound,
        headers,
        body,
        bare,
        actor,
        options,
        Some(&constraint),
        server_pin,
    )
    .await
}

/// 凭据续期结果。
#[derive(Debug)]
enum RefreshOutcome {
    /// 刷新成功：账号凭据已更新并写回台账。
    Refreshed(AccountRuntime),
    /// 该 Agent 暂无可用刷新适配器（沿用现有凭据，不伪造成功）。
    Unsupported,
}

/// 账号所属的凭据刷新适配器：codex → codex；xAI OAuth → xai。
///
/// 真实账本里 xAI OAuth 账号落在 `grokbuild`（`secret_kind = "xai-oauth"`，见授权中心
/// `poll_xai_device`），同时兼容测试 / 旧数据里直接写 `agent_id = "xai"` 的形态。
fn refresh_adapter_for(account: &AccountRuntime) -> Option<&'static str> {
    if account.agent_id == "codex" {
        Some("codex")
    } else if account.agent_id == "xai" || account.secret_kind.as_deref() == Some("xai-oauth") {
        Some("xai")
    } else {
        None
    }
}

/// 转发前是否需要先续期。
///
/// 条件：账号属于 codex / xAI OAuth；`refresh_credential` 非空；凭据已临近/已过期；
/// 且账号池未显式 `keep_login == Some(false)`（无池普通路由、池 `None`/`true` 都自动续期）。
fn should_refresh_before_forward(
    account: &AccountRuntime,
    pool: Option<&PoolRelayConstraint>,
    now_ms: i64,
) -> bool {
    if refresh_adapter_for(account).is_none() {
        return false;
    }
    if account.refresh_credential.trim().is_empty() {
        return false;
    }
    if pool.and_then(|p| p.pool.keep_login) == Some(false) {
        return false;
    }
    account_strategy::pool_needs_refresh(account, now_ms, account_strategy::KEEP_LOGIN_REFRESH_THRESHOLD_MS)
}

/// 账号池 `keepLogin`：按账号 `agent_id` 选择适配器刷新凭据；成功后经既有台账入口写回。
async fn refresh_account_credential(account: &AccountRuntime) -> Result<RefreshOutcome, String> {
    match refresh_adapter_for(account) {
        Some("codex") => refresh_via_codex(account).await,
        Some("xai") => refresh_via_xai(account).await,
        // 其余 adapter（如 Copilot：GitHub OAuth token 无 refresh_token，短时 Copilot token
        // 由 `copilot_token_for` 按缓存过期自动重新交换）不发起凭据刷新、不伪造成功。
        _ => Ok(RefreshOutcome::Unsupported),
    }
}

async fn refresh_via_codex(account: &AccountRuntime) -> Result<RefreshOutcome, String> {
    let mut request = adapters::codex::refresh_request(&account.refresh_credential);
    // 仅用于离线 mock / 私有反代：用环境变量覆盖 codex 刷新端点（生产默认走 adapter 内硬编码 URL）。
    if let Some(url) = codex_refresh_url_override() {
        request.url = url;
    }
    let body = send_auth_request(&request).await?;
    let tokens = adapters::codex::parse_token_response(&body)?;
    persist_refreshed(account, &tokens.access_token, tokens.refresh_token.as_deref(), tokens.expires_at)?;
    let mut updated = account.clone();
    updated.credential = tokens.access_token;
    if let Some(refresh) = tokens.refresh_token {
        updated.refresh_credential = refresh;
    }
    updated.expires_at = tokens.expires_at;
    Ok(RefreshOutcome::Refreshed(updated))
}

async fn refresh_via_xai(account: &AccountRuntime) -> Result<RefreshOutcome, String> {
    let mut discovery_request = adapters::xai::discovery_request();
    if let Some(url) = xai_discovery_url_override() {
        discovery_request.url = url;
    }
    let discovery = send_auth_request(&discovery_request).await?;
    let discovery = adapters::xai::parse_discovery(&discovery)?;
    let mut request = adapters::xai::refresh_request(&discovery, &account.refresh_credential);
    if let Some(url) = xai_refresh_url_override() {
        request.url = url;
    }
    let body = send_auth_request(&request).await?;
    let tokens = adapters::xai::parse_token_response(&body)?;
    persist_refreshed(account, &tokens.access_token, tokens.refresh_token.as_deref(), tokens.expires_at)?;
    let mut updated = account.clone();
    updated.credential = tokens.access_token;
    if let Some(refresh) = tokens.refresh_token {
        updated.refresh_credential = refresh;
    }
    updated.expires_at = tokens.expires_at;
    Ok(RefreshOutcome::Refreshed(updated))
}

/// 经既有 `add_authorized`（`relogin_account_id = Some(account_id)`）原地写回新凭据并使缓存失效。
fn persist_refreshed(
    account: &AccountRuntime,
    access_token: &str,
    refresh_token: Option<&str>,
    expires_at: Option<i64>,
) -> Result<(), String> {
    let record = upstream_accounts::get_record(&account.id)
        .ok_or_else(|| format!("账号 `{}` 台账记录不存在，无法写回新凭据", account.id))?;
    // OAuth 刷新响应可能不回新 refresh_token（不轮换）；此时保留旧刷新令牌，避免写回清空后无法再续期。
    let refresh = refresh_token
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            let existing = account.refresh_credential.trim();
            (!existing.is_empty()).then_some(existing)
        });
    let input = AuthorizedAccountInput {
        agent_id: &account.agent_id,
        scope: &record.scope,
        name: &record.name,
        credential_kind: record.credential_kind.as_deref().unwrap_or("oauth"),
        secret_kind: record.secret_kind.as_deref().unwrap_or("oauth"),
        credential: access_token,
        refresh_credential: refresh,
        secret_envelope: record.secret_envelope.as_deref(),
        identity: record.identity.clone(),
        quota: record.quota.clone(),
        expires_at,
        native_slot: record.native_slot.as_deref(),
        relogin_account_id: Some(&account.id),
    };
    upstream_accounts::add_authorized(input)?;
    gateway_sources::invalidate_upstream_accounts();
    Ok(())
}

/// 读取 `BUDDY_SWITCH_CODEX_REFRESH_URL`：覆盖 codex 刷新端点（trim 后非空才生效；仅供离线测试 /
/// 私有反代，生产不设此变量即沿用 adapter 内默认端点）。
fn codex_refresh_url_override() -> Option<String> {
    std::env::var("BUDDY_SWITCH_CODEX_REFRESH_URL")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// 读取 `BUDDY_SWITCH_XAI_DISCOVERY_URL` / `BUDDY_SWITCH_XAI_REFRESH_URL`：覆盖 xAI discovery 与
/// token 刷新端点（trim 后非空才生效；仅供离线测试 / 私有反代，discovery 文档仍按 xAI 域名白名单校验）。
fn xai_discovery_url_override() -> Option<String> {
    std::env::var("BUDDY_SWITCH_XAI_DISCOVERY_URL")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn xai_refresh_url_override() -> Option<String> {
    std::env::var("BUDDY_SWITCH_XAI_REFRESH_URL")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// 发送授权中心请求（短超时；不携带业务代理），返回解析后的 JSON。
async fn send_auth_request(request: &HttpRequest) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| format!("刷新凭据客户端初始化失败：{error}"))?;
    let method = if request.method == "GET" {
        reqwest::Method::GET
    } else {
        reqwest::Method::POST
    };
    let mut builder = client.request(method, &request.url);
    for (key, value) in &request.headers {
        builder = builder.header(key, value);
    }
    if let Some(form) = &request.form {
        builder = builder.form(form);
    }
    if let Some(json) = &request.json_body {
        builder = builder.json(json);
    }
    if let Some(raw) = &request.raw_body {
        builder = builder.body(raw.clone());
    }
    let response = builder
        .send()
        .await
        .map_err(|error| format!("刷新凭据请求失败：{error}"))?;
    let status = response.status().as_u16();
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("读取刷新凭据响应失败：{error}"))?;
    if !(200..300).contains(&status) {
        return Err(format!("刷新凭据失败：HTTP {status}"));
    }
    serde_json::from_slice(&bytes).map_err(|error| format!("刷新凭据响应解析失败：{error}"))
}

// ─────────────────────────── 公开入口：固定账号薄壳 ───────────────────────────

/// 固定账号薄壳使用的账号运行时：`secret_envelope` 仅保留 trim 后非空值（供 Copilot GHES 域推导 token 端点）。
fn fixed_account_runtime(
    account_id: &str,
    agent_id: &str,
    credential: &str,
    secret_envelope: Option<&str>,
) -> AccountRuntime {
    AccountRuntime {
        id: account_id.to_string(),
        agent_id: agent_id.to_string(),
        scope: String::new(),
        name: String::new(),
        credential: credential.to_string(),
        refresh_credential: String::new(),
        secret_envelope: secret_envelope
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string),
        enabled: true,
        last_error: None,
        quota_limit: None,
        quota_used: None,
        quota_reset_at: None,
        expires_at: None,
        weight: None,
        ..AccountRuntime::default()
    }
}

/// 独立兼容端口薄壳：只试给定的单个账号；不写冷却、不写 `last_error`、不轮换；成功照常记账。
///
/// 若同 id 账号存在于账本运行时（真实 dedicated_port 场景），沿用其最新凭据 / `refresh_credential` /
/// `expires_at` / `secret_envelope`；转发前临期且有刷新令牌时按 codex / xAI 适配器续期并写回台账，
/// 续期失败返回 502 `upstream_account_unauthorized`（不写冷却 / `last_error`）。
#[allow(clippy::too_many_arguments)]
pub async fn relay_fixed(
    state: &UnifiedGatewayState,
    _source_id: &str,
    agent_id: &str,
    account_id: &str,
    credential: &str,
    secret_envelope: Option<&str>,
    adapter: &UpstreamAdapter,
    inbound: InboundProtocol,
    headers: &HeaderMap,
    body: Bytes,
    bare: &str,
    actor: &KeyActor,
) -> SourceResult {
    let body_json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let stream = body_json
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let mut account = fixed_account_runtime(account_id, agent_id, credential, secret_envelope);
    if let Some(runtime) = gateway_sources::upstream_accounts(agent_id)
        .into_iter()
        .find(|candidate| candidate.id == account_id)
    {
        if !runtime.credential.trim().is_empty() {
            account.credential = runtime.credential;
        }
        account.refresh_credential = runtime.refresh_credential;
        account.expires_at = runtime.expires_at;
        if account.secret_envelope.is_none() {
            account.secret_envelope = runtime.secret_envelope;
        }
        account.secret_kind = runtime.secret_kind;
        account.scope = runtime.scope;
        account.name = runtime.name;
    }
    if should_refresh_before_forward(&account, None, config::now_ms()) {
        match refresh_account_credential(&account).await {
            Ok(RefreshOutcome::Refreshed(updated)) => account = updated,
            Ok(RefreshOutcome::Unsupported) => {}
            Err(error) => {
                return Err(SourceError::new(
                    StatusCode::BAD_GATEWAY,
                    "api_error",
                    "upstream_account_unauthorized",
                    format!("凭据续期失败：{error}"),
                )
                .with_account(Some(account.id.clone())));
            }
        }
    }

    let client_cfg = state.config_snapshot().await;
    let client = outbound_client_for(&client_cfg, None).map_err(|error| {
        SourceError::new(
            StatusCode::BAD_GATEWAY,
            "api_error",
            "upstream_client_failed",
            format!("上游出站客户端初始化失败：{error}"),
        )
    })?;
    let wait = Duration::from_millis(client_cfg.queue_max_wait_ms.max(1));
    let source_key = format!(
        "up|src|{}|c{}|r{}",
        _source_id, client_cfg.source_max_concurrency, client_cfg.source_max_rpm
    );
    let _source_permit = match super::throttle::acquire(
        &source_key,
        client_cfg.source_max_concurrency,
        client_cfg.source_max_rpm,
        wait,
    )
    .await
    {
        Ok(permit) => permit,
        Err(reason) => {
            return Err(SourceError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limit_error",
                "source_rate_limited",
                format!("来源 `{}` 排队超时（{reason}），请稍后再试。", _source_id),
            ));
        }
    };
    let account_key = format!(
        "up|acct|{}|{}|c{}|r{}",
        _source_id,
        account.id,
        client_cfg.account_max_concurrency,
        client_cfg.account_max_rpm
    );
    let _account_permit = match super::throttle::acquire(
        &account_key,
        client_cfg.account_max_concurrency,
        client_cfg.account_max_rpm,
        wait,
    )
    .await
    {
        Ok(permit) => permit,
        Err(reason) => {
            return Err(SourceError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limit_error",
                "source_rate_limited",
                format!("上游账号 `{}` 排队超时（{reason}），请稍后再试。", account.id),
            )
            .with_account(Some(account.id.clone())));
        }
    };
    // B2 onProvider / onAccount：单账号尝试各一次（HMAC 假名，不含正文）。
    if let Err(error) =
        super::run_attempt_hooks(_source_id, bare, 0, &account.id, inbound.path()).await
    {
        return Err(error.with_account(Some(account.id.clone())));
    }
    match try_account(
        state,
        adapter,
        &account,
        inbound,
        headers,
        &body_json,
        stream,
        bare,
        actor,
        &client,
        None,
    )
    .await
    {
        Ok(response) => Ok(response),
        Err(error) => Err(try_error_to_source(error, true)),
    }
}

/// 单账号尝试的错误：`Source` = 请求未发出（协议不支持 / 上游 base 缺失，保留状态码与错误码）；
/// `Attempt` = 已发出并按 §5.3 分类的失败。
enum TryError {
    Source(SourceError),
    Attempt(AttemptFailure),
}

fn try_error_to_source(error: TryError, fixed: bool) -> SourceError {
    match error {
        TryError::Source(source) => source,
        TryError::Attempt(fail) => fail_to_source_error(&fail, fixed),
    }
}

// ─────────────────────────── 单账号转发（两入口共用） ───────────────────────────

/// 单账号转发：协议适配 → 发请求 → 首字节前分类；成功即记账。
#[allow(clippy::too_many_arguments)]
async fn try_account(
    state: &UnifiedGatewayState,
    adapter: &UpstreamAdapter,
    account: &AccountRuntime,
    inbound: InboundProtocol,
    _headers: &HeaderMap,
    body: &Value,
    stream: bool,
    bare: &str,
    actor: &KeyActor,
    client: &reqwest::Client,
    pool: Option<&PoolRelayConstraint>,
) -> Result<Response, TryError> {
    let account_id = account.id.clone();
    let codex = is_codex_account(account);
    let copilot = is_copilot_account(account);
    // Prompt cache 断点注入开关（默认关，热读配置；只在出站协议为 Anthropic 时生效）。
    let cache_injection = state.config_snapshot().await.cache_injection;
    let mut planned = if codex {
        // Codex OAuth：ChatGPT Codex 后端只提供 Responses API（`{base}/responses`）。
        plan_codex_responses(adapter, inbound, bare, body, stream).map_err(TryError::Source)?
    } else {
        plan_upstream(adapter, inbound, bare, body, stream).map_err(TryError::Source)?
    };
    if copilot && planned.protocol == RelayProtocol::OpenAi {
        // Copilot 的 OpenAI 兼容端点不带 `/v1` 前缀。
        if let Some(base) = adapter.base_url.as_deref() {
            planned.url = copilot_chat_url(base);
        }
    }
    if codex {
        // `Authorization: Bearer <access token>` +（JWT 可解析时）`chatgpt-account-id`。
        apply_codex_credential(adapter, &mut planned.headers, &account.credential);
    } else if copilot {
        // 账本 `credential` 是 GitHub OAuth token，出站前交换（并缓存）Copilot token；
        // chat 请求补齐 Copilot 官方客户端身份头（对齐 cc-switch build_copilot_request_headers）。
        let token = copilot_token_for(client, account).await.map_err(TryError::Attempt)?;
        apply_credential(adapter, &mut planned.headers, &token);
        apply_copilot_request_headers(&mut planned.headers);
    } else {
        apply_credential(adapter, &mut planned.headers, &account.credential);
    }

    // Prompt cache 断点注入（移植 cc-switch `cache_injector.rs`）：仅 Anthropic 出站协议，
    // 且需用户显式开启 `cache_injection`；已有断点原样保留、最多补到 4 个。
    if cache_injection && planned.protocol == RelayProtocol::Anthropic {
        crate::cache_inject::inject(&mut planned.body);
    }

    let mut request = client.post(&planned.url).json(&planned.body);
    for (key, value) in &planned.headers {
        request = request.header(key, value);
    }

    let response = match request.send().await {
        Ok(response) => response,
        Err(error) => {
            return Err(TryError::Attempt(AttemptFailure {
                class: FailureClass::Transient,
                status: 0,
                message: format!("连接上游失败：{error}"),
                retry_after: None,
            }));
        }
    };

    let status = response.status();
    if !status.is_success() {
        let failure_headers = response.headers().clone();
        let bytes = response.bytes().await.unwrap_or_default();
        let body_text = String::from_utf8_lossy(&bytes).to_string();
        let body_json: Value = serde_json::from_str(&body_text).unwrap_or(Value::Null);
        let class = classify_failure(status.as_u16(), &failure_headers, &body_json);
        let retry_after = parse_retry_after(&failure_headers, &body_json);
        let message = upstream_message(status.as_u16(), &body_json);
        return Err(TryError::Attempt(AttemptFailure {
            class,
            status: status.as_u16(),
            message,
            retry_after,
        }));
    }

    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let reply_status = status;

    let shape = if planned.responses {
        responses_reply_shape(inbound)
    } else {
        reply_shape(planned.protocol, inbound)
    };
    match shape {
        ReplyShape::NativePassthrough => {
            build_native_passthrough(state, actor, &account_id, bare, response, stream, content_type, reply_status, pool).await
        }
        ReplyShape::OpenAiFromRelay => build_relay_openai_reply(
            state, actor, &account_id, bare, response, planned.protocol, stream, content_type, pool,
        ).await,
        ReplyShape::AnthropicFromOpenAi => build_anthropic_reply(
            state, actor, &account_id, bare, response, body, stream, content_type, pool,
        ).await,
        ReplyShape::ResponsesFromOpenAi => build_responses_reply(
            state, actor, &account_id, bare, response, body, stream, content_type, pool,
        ).await,
        ReplyShape::AnthropicFromRelay => build_anthropic_from_relay_reply(
            state, actor, &account_id, bare, response, planned.protocol, stream, content_type, pool,
        ).await,
        ReplyShape::ResponsesFromRelay => build_responses_from_relay_reply(
            state, actor, &account_id, bare, response, planned.protocol, body, stream, content_type, pool,
        ).await,
        ReplyShape::ChatFromResponses => build_chat_from_responses_reply(
            state, actor, &account_id, bare, response, stream, content_type, pool,
        ).await,
        ReplyShape::AnthropicFromResponses => build_anthropic_from_responses_reply(
            state, actor, &account_id, bare, response, stream, content_type, pool,
        ).await,
    }
    .map_err(TryError::Attempt)
}

/// 回包形状：决定响应侧如何转换。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplyShape {
    /// 上游与入站同协议，原样透传（openai/chat；anthropic/messages；responses/responses）。
    NativePassthrough,
    /// 入站 chat → anthropic/gemini 上游，归一化回 OpenAI chat。
    OpenAiFromRelay,
    /// 入站 messages → openai 上游，回包转 Anthropic。
    AnthropicFromOpenAi,
    /// 入站 responses → openai 上游，回包转 Responses。
    ResponsesFromOpenAi,
    /// 入站 messages → anthropic/gemini 上游（经 chat 枢纽），回包先归一到 OpenAI 再转 Anthropic。
    AnthropicFromRelay,
    /// 入站 responses → anthropic/gemini 上游（经 chat 枢纽），回包先归一到 OpenAI 再转 Responses。
    ResponsesFromRelay,
    /// 入站 chat → responses 上游（codex），回包经 `responses_bridge` 转 OpenAI chat。
    ChatFromResponses,
    /// 入站 messages → responses 上游（codex），回包先转 OpenAI chat 再转 Anthropic。
    AnthropicFromResponses,
}

fn reply_shape(protocol: RelayProtocol, inbound: InboundProtocol) -> ReplyShape {
    match (protocol, inbound) {
        (RelayProtocol::OpenAi, InboundProtocol::Chat)
        | (RelayProtocol::Anthropic, InboundProtocol::Messages) => ReplyShape::NativePassthrough,
        (RelayProtocol::OpenAi, InboundProtocol::Messages) => ReplyShape::AnthropicFromOpenAi,
        (RelayProtocol::OpenAi, InboundProtocol::Responses) => ReplyShape::ResponsesFromOpenAi,
        (_, InboundProtocol::Chat) => ReplyShape::OpenAiFromRelay,
        (_, InboundProtocol::Messages) => ReplyShape::AnthropicFromRelay,
        (_, InboundProtocol::Responses) => ReplyShape::ResponsesFromRelay,
    }
}

/// Responses 上游（codex）回包形状：Responses 入站原样透传；Chat / Messages 入站先归一 chat。
fn responses_reply_shape(inbound: InboundProtocol) -> ReplyShape {
    match inbound {
        InboundProtocol::Responses => ReplyShape::NativePassthrough,
        InboundProtocol::Chat => ReplyShape::ChatFromResponses,
        InboundProtocol::Messages => ReplyShape::AnthropicFromResponses,
    }
}

/// 规划上游请求：URL / 鉴权头 / 请求体 / 协议。
fn plan_upstream(
    adapter: &UpstreamAdapter,
    inbound: InboundProtocol,
    bare: &str,
    body: &Value,
    stream: bool,
) -> Result<Planned, SourceError> {
    let protocol = RelayProtocol::parse(adapter.protocol.as_str());
    let Some(base) = adapter.base_url.as_deref() else {
        return Err(SourceError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "api_error",
            "upstream_base_missing",
            "上游 base URL 未配置",
        ));
    };

    // P5：3×3 协议矩阵已满覆盖，不再保留 unsupported 分支。

    let mut headers = auth_headers(adapter, "");
    if stream {
        headers.insert("Accept".into(), "text/event-stream".into());
    }

    match (protocol, inbound) {
        (RelayProtocol::OpenAi, InboundProtocol::Chat) => {
            let mut out = body.clone();
            set_model(&mut out, bare);
            Ok(Planned {
                url: openai_chat_url(base),
                headers,
                body: out,
                protocol,
                responses: false,
            })
        }
        (RelayProtocol::OpenAi, InboundProtocol::Messages) => {
            let mut out = anth_protocol::to_upstream_request(body);
            set_model(&mut out, bare);
            Ok(Planned {
                url: openai_chat_url(base),
                headers,
                body: out,
                protocol,
                responses: false,
            })
        }
        (RelayProtocol::OpenAi, InboundProtocol::Responses) => {
            let mut out = resp_protocol::to_upstream_request(body);
            set_model(&mut out, bare);
            Ok(Planned {
                url: openai_chat_url(base),
                headers,
                body: out,
                protocol,
                responses: false,
            })
        }
        (RelayProtocol::Anthropic, InboundProtocol::Messages) => {
            let mut out = body.clone();
            set_model(&mut out, bare);
            headers.insert("anthropic-version".into(), "2023-06-01".into());
            Ok(Planned {
                url: anthropic_messages_url(base),
                headers,
                body: out,
                protocol,
                responses: false,
            })
        }
        (protocol, inbound) => {
            // 其余组合（chat/messages/responses × anthropic/gemini）：先转 OpenAI chat 再走 relay 规划。
            let chat_body = match inbound {
                InboundProtocol::Chat => body.clone(),
                InboundProtocol::Messages => anth_protocol::to_upstream_request(body),
                InboundProtocol::Responses => resp_protocol::to_upstream_request(body),
            };
            let plan = relay::plan_request(adapter, bare, &chat_body, stream).map_err(|error| {
                SourceError::new(
                    StatusCode::BAD_GATEWAY,
                    "api_error",
                    "upstream_plan_failed",
                    error,
                )
            })?;
            Ok(Planned {
                url: plan.url,
                headers: plan.headers,
                body: plan.body,
                protocol,
                responses: false,
            })
        }
    }
}

/// Codex OAuth 账号的上游线规划：ChatGPT Codex 后端只提供 Responses API（`{base}/responses`）；
/// 入站 Responses 仅替换 model，Chat / Messages 经 `responses_bridge` 转成 Responses 请求体。
fn plan_codex_responses(
    adapter: &UpstreamAdapter,
    inbound: InboundProtocol,
    bare: &str,
    body: &Value,
    stream: bool,
) -> Result<Planned, SourceError> {
    let Some(base) = adapter.base_url.as_deref() else {
        return Err(SourceError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "api_error",
            "upstream_base_missing",
            "上游 base URL 未配置",
        ));
    };
    let mut headers = auth_headers(adapter, "");
    if stream {
        headers.insert("Accept".into(), "text/event-stream".into());
    }
    let body = match inbound {
        InboundProtocol::Responses => {
            let mut out = body.clone();
            set_model(&mut out, bare);
            out
        }
        InboundProtocol::Chat => {
            super::responses_bridge::chat_to_responses_request(body, bare, stream)
        }
        InboundProtocol::Messages => {
            let chat = anth_protocol::to_upstream_request(body);
            super::responses_bridge::chat_to_responses_request(&chat, bare, stream)
        }
    };
    Ok(Planned {
        url: codex_responses_url(base),
        headers,
        body,
        protocol: RelayProtocol::OpenAi,
        responses: true,
    })
}

/// Codex 账号判定（按账本 `agent_id`）：其上游固定是 ChatGPT Codex 后端。
fn is_codex_account(account: &AccountRuntime) -> bool {
    account.agent_id == "codex"
}

/// Copilot 账号判定（按账本 `agent_id`）：GitHub OAuth token 需先交换 Copilot token。
fn is_copilot_account(account: &AccountRuntime) -> bool {
    account.agent_id == "copilot"
}

/// Codex Responses 端点：base 已带 `/responses` 时不重复拼。
fn codex_responses_url(base: &str) -> String {
    let base = base.trim_end_matches('/');
    if base.ends_with("/responses") {
        base.to_string()
    } else {
        format!("{base}/responses")
    }
}

/// 解码 JWT payload（base64url，可无 padding）；非三段式 / 解码失败 / 非 JSON 返回 None。
fn decode_jwt_payload(token: &str) -> Option<Value> {
    let mut parts = token.trim().split('.');
    let _header = parts.next()?;
    let payload = parts.next()?;
    let _signature = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// 从 Codex access token JWT 解析 `chatgpt_account_id`：优先
/// `https://api.openai.com/auth.chatgpt_account_id`（对齐授权中心 codex adapter 的 claim 口径），
/// 其次顶层 `chatgpt_account_id`；解析不到 / 空串返回 None（调用方省略该头，不伪造）。
fn codex_chatgpt_account_id(access_token: &str) -> Option<String> {
    let claims = decode_jwt_payload(access_token)?;
    let nested = claims
        .get("https://api.openai.com/auth")
        .and_then(|auth| auth.get("chatgpt_account_id"))
        .and_then(Value::as_str);
    let top_level = claims.get("chatgpt_account_id").and_then(Value::as_str);
    // 尾部直接返回该表达式会因临时借用 `claims` 触发 E0597，保留 let 绑定。
    #[allow(clippy::let_and_return)]
    let account_id = [nested, top_level]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|value| !value.is_empty())
        .map(str::to_string);
    account_id
}

/// Codex OAuth 官方客户端身份头：对齐 cc-switch `codex_oauth_auth.rs` 的
/// `CODEX_OAUTH_ORIGINATOR` / `CODEX_OAUTH_CLIENT_VERSION`（ChatGPT 按此做模型 cohort 路由）。
const CODEX_OAUTH_ORIGINATOR: &str = "codex_cli_rs";
const CODEX_OAUTH_CLIENT_VERSION: &str = "0.177.3";

/// Codex 出站鉴权注入：`Authorization: Bearer <access token>` +（能解析时）`chatgpt-account-id`
/// + 官方 `originator` / `version` 客户端头。
fn apply_codex_credential(
    adapter: &UpstreamAdapter,
    headers: &mut HashMap<String, String>,
    access_token: &str,
) {
    apply_credential(adapter, headers, access_token);
    headers.insert("originator".into(), CODEX_OAUTH_ORIGINATOR.into());
    headers.insert("version".into(), CODEX_OAUTH_CLIENT_VERSION.into());
    if let Some(account_id) = codex_chatgpt_account_id(access_token) {
        headers.insert("chatgpt-account-id".into(), account_id);
    }
}

/// Copilot 出站注入：账本 `credential` 是 GitHub OAuth token，需先交换 Copilot token。
const COPILOT_TOKEN_URL: &str = "https://api.github.com/copilot_internal/v2/token";
/// Copilot 官方客户端身份头（对齐 cc-switch `copilot_auth.rs` 常量）。
const COPILOT_EDITOR_VERSION: &str = "vscode/1.110.1";
const COPILOT_PLUGIN_VERSION: &str = "copilot-chat/0.38.2";
const COPILOT_USER_AGENT: &str = "GitHubCopilotChat/0.38.2";
const COPILOT_API_VERSION: &str = "2025-10-01";
const COPILOT_INTEGRATION_ID: &str = "vscode-chat";

/// 给 Copilot 出站请求补齐官方客户端身份头（token 交换与 chat 转发共用，失败口相同）。
fn apply_copilot_identity_headers(request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    request
        .header("User-Agent", COPILOT_USER_AGENT)
        .header("Editor-Version", COPILOT_EDITOR_VERSION)
        .header("Editor-Plugin-Version", COPILOT_PLUGIN_VERSION)
}

fn apply_copilot_request_headers(headers: &mut HashMap<String, String>) {
    let request_id = uuid::Uuid::new_v4().to_string();
    for (name, value) in [
        ("User-Agent", COPILOT_USER_AGENT.to_string()),
        ("Editor-Version", COPILOT_EDITOR_VERSION.to_string()),
        ("Editor-Plugin-Version", COPILOT_PLUGIN_VERSION.to_string()),
        ("Copilot-Integration-Id", COPILOT_INTEGRATION_ID.to_string()),
        ("X-GitHub-Api-Version", COPILOT_API_VERSION.to_string()),
        ("OpenAI-Intent", "conversation-agent".to_string()),
        ("X-Initiator", "user".to_string()),
        ("X-Interaction-Type", "conversation-agent".to_string()),
        ("X-Vscode-User-Agent-Library-Version", "electron-fetch".to_string()),
        ("X-Request-Id", request_id.clone()),
        ("X-Agent-Task-Id", request_id),
    ] {
        headers.insert(name.to_string(), value);
    }
}
/// Copilot token 到期前 60s 视为过期（与授权中心口径一致）。
const COPILOT_TOKEN_REFRESH_SKEW_MS: i64 = 60_000;
/// 交换响应未带 `expires_at` 时的保守缓存 TTL。
const COPILOT_TOKEN_FALLBACK_TTL_MS: i64 = 5 * 60 * 1000;

/// 交换得到的 Copilot token 与过期时间（Unix 毫秒）。
#[derive(Clone, Debug, PartialEq, Eq)]
struct CopilotToken {
    token: String,
    expires_at_ms: i64,
}

/// 进程内 Copilot token 缓存：`{url}|{github token 指纹}` → token。
static COPILOT_TOKENS: OnceLock<Mutex<HashMap<String, CopilotToken>>> = OnceLock::new();

fn copilot_token_cache() -> &'static Mutex<HashMap<String, CopilotToken>> {
    COPILOT_TOKENS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_copilot_cache<T>(slot: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 解析 Copilot token 交换响应 `{ "token": "...", "expires_at": <Unix 秒> }`。
/// `token` 缺失 / 空串返回 None；`expires_at` 缺失时按保守 TTL 缓存。
fn parse_copilot_token(value: &Value, now_ms: i64) -> Option<CopilotToken> {
    let token = value
        .get("token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())?
        .to_string();
    let expires_at_ms = match value.get("expires_at").and_then(|raw| {
        raw.as_i64()
            .or_else(|| raw.as_f64().map(|secs| secs as i64))
    }) {
        Some(secs) => secs.saturating_mul(1000),
        None => now_ms.saturating_add(COPILOT_TOKEN_FALLBACK_TTL_MS),
    };
    Some(CopilotToken {
        token,
        expires_at_ms,
    })
}

/// Copilot token 交换端点：`#[cfg(test)]` 覆盖槽 > 环境变量 `BUDDY_SWITCH_COPILOT_TOKEN_URL` >
/// 账号信封 `domain`（GHES 走 `/api/v3`）> GitHub.com 默认。
fn copilot_token_url(secret_envelope: Option<&str>) -> String {
    #[cfg(test)]
    if let Some(url) = copilot_token_url_override() {
        return url;
    }
    if let Ok(url) = std::env::var("BUDDY_SWITCH_COPILOT_TOKEN_URL") {
        let trimmed = url.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    copilot_token_url_for_envelope(secret_envelope)
}

/// 按 Copilot 账号信封里的 GitHub 域推导 token 交换端点（无信封 / github.com → 默认）。
fn copilot_token_url_for_envelope(secret_envelope: Option<&str>) -> String {
    let domain = secret_envelope
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|value| value.get("domain").and_then(Value::as_str).map(str::to_string))
        .map(|raw| {
            raw.trim()
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .trim_end_matches('/')
                .to_ascii_lowercase()
        })
        .filter(|domain| !domain.is_empty());
    match domain.as_deref() {
        None | Some("github.com") => COPILOT_TOKEN_URL.to_string(),
        Some(other) => format!("https://{other}/api/v3/copilot_internal/v2/token"),
    }
}

/// GitHub OAuth token → Copilot token 交换（`GET`；`Authorization: token <github token>`）。
async fn exchange_copilot_token(
    client: &reqwest::Client,
    github_token: &str,
    url: &str,
) -> Result<CopilotToken, AttemptFailure> {
    let request = apply_copilot_identity_headers(
        client
            .get(url)
            .header("Authorization", format!("token {}", github_token.trim()))
            .header("Accept", "application/json"),
    );
    let response = match request.send().await {
        Ok(response) => response,
        Err(error) => {
            return Err(AttemptFailure {
                class: FailureClass::Transient,
                status: 0,
                message: format!("Copilot token 交换请求失败：{error}"),
                retry_after: None,
            });
        }
    };
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.bytes().await.unwrap_or_default();
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if !status.is_success() {
        let class = classify_failure(status.as_u16(), &headers, &value);
        let retry_after = parse_retry_after(&headers, &value);
        let message = upstream_message(status.as_u16(), &value);
        return Err(AttemptFailure {
            class,
            status: status.as_u16(),
            message: format!("Copilot token 交换失败：{message}"),
            retry_after,
        });
    }
    parse_copilot_token(&value, config::now_ms()).ok_or_else(|| AttemptFailure {
        class: FailureClass::Unauthorized,
        status: status.as_u16(),
        message: "Copilot token 交换响应缺少 token".to_string(),
        retry_after: None,
    })
}

/// 取（或刷新）账号的 Copilot token：进程内按「端点 + GitHub token 指纹」缓存，
/// 距过期不足 60s 时重新交换；槽锁只在读写缓存时短持，不跨 `await`。
async fn copilot_token_for(
    client: &reqwest::Client,
    account: &AccountRuntime,
) -> Result<String, AttemptFailure> {
    let url = copilot_token_url(account.secret_envelope.as_deref());
    let cache_key = format!("{}|{:x}", url, fnv1a_text(&account.credential));
    let now = config::now_ms();
    if let Some(cached) = lock_copilot_cache(copilot_token_cache())
        .get(&cache_key)
        .cloned()
    {
        if cached.expires_at_ms - COPILOT_TOKEN_REFRESH_SKEW_MS > now {
            return Ok(cached.token);
        }
    }
    let fetched = exchange_copilot_token(client, &account.credential, &url).await?;
    lock_copilot_cache(copilot_token_cache()).insert(cache_key, fetched.clone());
    Ok(fetched.token)
}

/// Copilot 的 OpenAI 兼容端点不带 `/v1` 前缀（`https://api.githubcopilot.com/chat/completions`）。
fn copilot_chat_url(base: &str) -> String {
    let base = base.trim_end_matches('/');
    let base = base.strip_suffix("/v1").unwrap_or(base);
    format!("{base}/chat/completions")
}

#[cfg(test)]
fn copilot_token_url_override() -> Option<String> {
    copilot_test_url_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
fn copilot_test_url_slot() -> &'static Mutex<Option<String>> {
    static SLOT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

struct Planned {
    url: String,
    headers: HashMap<String, String>,
    body: Value,
    protocol: RelayProtocol,
    /// 上游线是否为 Responses API（codex）：回包形状走 `responses_reply_shape`。
    responses: bool,
}

/// 鉴权头：按 adapter 的头名 / 方案前缀填凭据；不转发客户端 Authorization / x-api-key。
fn auth_headers(adapter: &UpstreamAdapter, credential: &str) -> HashMap<String, String> {
    let mut headers = HashMap::new();
    let value = match adapter.auth_scheme.as_deref() {
        Some(scheme) if !scheme.is_empty() => format!("{scheme} {credential}"),
        _ => credential.to_string(),
    };
    headers.insert(adapter.auth_header.clone(), value);
    headers.insert("Content-Type".into(), "application/json".into());
    headers
}

/// 把账号凭据填进规划好的鉴权头（plan_request 产出的头名 / 方案前缀已固定，令牌留空）。
fn apply_credential(adapter: &UpstreamAdapter, headers: &mut HashMap<String, String>, credential: &str) {
    let value = match adapter.auth_scheme.as_deref() {
        Some(scheme) if !scheme.is_empty() => format!("{scheme} {credential}"),
        _ => credential.to_string(),
    };
    headers.insert(adapter.auth_header.clone(), value);
}

fn openai_chat_url(base: &str) -> String {
    let base = base.trim_end_matches('/');
    if base.ends_with("/v1") {
        format!("{base}/chat/completions")
    } else {
        format!("{base}/v1/chat/completions")
    }
}

/// Anthropic 的 API 根（`{base}` 或 `{base}/v1` 都接受，统一成不带 `/v1` 的根）。
fn anthropic_root(base: &str) -> String {
    let base = base.trim_end_matches('/');
    base.strip_suffix("/v1").unwrap_or(base).to_string()
}

fn anthropic_messages_url(base: &str) -> String {
    format!("{}/v1/messages", anthropic_root(base))
}

fn anthropic_models_url(base: &str) -> String {
    format!("{}/v1/models", anthropic_root(base))
}

fn set_model(body: &mut Value, model: &str) {
    if let Some(object) = body.as_object_mut() {
        object.insert("model".into(), json!(model));
    }
}

// ─────────────────────────── 回包构造 ───────────────────────────

/// 原生协议透传：流式保留上游 SSE 字节；非流式读整包解析 usage 后透传。
#[allow(clippy::too_many_arguments)]
async fn build_native_passthrough(
    state: &UnifiedGatewayState,
    actor: &KeyActor,
    account_id: &str,
    bare: &str,
    response: reqwest::Response,
    stream: bool,
    content_type: Option<String>,
    status: StatusCode,
    pool: Option<&PoolRelayConstraint>,
) -> Result<Response, AttemptFailure> {
    if stream {
        let tail = Arc::new(Mutex::new(String::new()));
        let bill = make_bill(state, actor, bare, tail.clone(), Some(account_id), pool);
        let inner = Box::pin(response.bytes_stream());
        let tapped = tap_tail(inner, tail, bill);
        Ok(stream_response(status, content_type, tapped))
    } else {
        let bytes = response.bytes().await.map_err(|error| AttemptFailure {
            class: FailureClass::Transient,
            status: 0,
            message: format!("读取上游响应失败：{error}"),
            retry_after: None,
        })?;
        let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if let Some(usage) = usage_from_json(&value) {
            bill_now(state, actor, bare, usage, Some(account_id), pool);
        }
        Ok(passthrough_bytes(status, content_type, bytes))
    }
}

/// chat 入站 → anthropic/gemini 上游：归一化回 OpenAI chat JSON / SSE。
#[allow(clippy::too_many_arguments)]
async fn build_relay_openai_reply(
    state: &UnifiedGatewayState,
    actor: &KeyActor,
    account_id: &str,
    bare: &str,
    response: reqwest::Response,
    protocol: RelayProtocol,
    stream: bool,
    _content_type: Option<String>,
    pool: Option<&PoolRelayConstraint>,
) -> Result<Response, AttemptFailure> {
    if stream {
        let tail = Arc::new(Mutex::new(String::new()));
        let bill = make_bill(state, actor, bare, tail.clone(), Some(account_id), pool);
        let inner = Box::pin(response.bytes_stream());
        let translated = translate_relay(inner, tail, bill, protocol, bare);
        Ok(stream_response(
            StatusCode::OK,
            Some("text/event-stream".into()),
            translated,
        ))
    } else {
        let bytes = response.bytes().await.map_err(|error| AttemptFailure {
            class: FailureClass::Transient,
            status: 0,
            message: format!("读取上游响应失败：{error}"),
            retry_after: None,
        })?;
        let text = String::from_utf8_lossy(&bytes).to_string();
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let completion = relay::normalize_non_stream(protocol, &value);
        let usage = completion.usage.map(|u| UsageTokens {
            input: u.prompt,
            output: u.completion,
            cached: u.cached,
        });
        if let Some(usage) = usage {
            bill_now(state, actor, bare, usage, Some(account_id), pool);
        }
        let out = json!({
            "id": format!("upstream-{bare}"),
            "object": "chat.completion",
            "choices": [{
                "index": 0,
                "message": completion.openai_message(),
                "finish_reason": completion.finish_reason_or_stop(),
            }],
            "usage": usage_json(usage),
        });
        Ok(json_response(StatusCode::OK, out))
    }
}

/// messages 入站 → openai 上游：回包转 Anthropic message。
#[allow(clippy::too_many_arguments)]
async fn build_anthropic_reply(
    state: &UnifiedGatewayState,
    actor: &KeyActor,
    account_id: &str,
    bare: &str,
    response: reqwest::Response,
    request_body: &Value,
    stream: bool,
    content_type: Option<String>,
    pool: Option<&PoolRelayConstraint>,
) -> Result<Response, AttemptFailure> {
    if stream {
        let tail = Arc::new(Mutex::new(String::new()));
        let bill = make_bill(state, actor, bare, tail.clone(), Some(account_id), pool);
        let inner = Box::pin(response.bytes_stream());
        let tapped = tap_tail(inner, tail, bill);
        let converted = anth_protocol::AnthropicSseStream::new(tapped, bare.to_string());
        Ok(stream_response(
            StatusCode::OK,
            Some("text/event-stream".into()),
            converted,
        ))
    } else {
        let bytes = response.bytes().await.map_err(|error| AttemptFailure {
            class: FailureClass::Transient,
            status: 0,
            message: format!("读取上游响应失败：{error}"),
            retry_after: None,
        })?;
        let text = String::from_utf8_lossy(&bytes).to_string();
        let is_sse = looks_like_sse(content_type.as_deref(), &text);
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let usage = if is_sse {
            let acc = CompletionAccumulator::from_sse(&text);
            usage_from_accumulator(&acc)
        } else {
            usage_from_json(&value)
        };
        if let Some(usage) = usage {
            bill_now(state, actor, bare, usage, Some(account_id), pool);
        }
        let out = if is_sse {
            anth_protocol::aggregate_message(&text, bare)
        } else {
            anth_protocol::message_from_response(&value, bare)
        };
        // 保留入站请求里的 system 等元信息由转换层处理；这里仅透传 JSON。
        let _ = request_body;
        Ok(json_response(StatusCode::OK, out))
    }
}

/// responses 入站 → openai 上游：回包转 Responses 对象。
#[allow(clippy::too_many_arguments)]
async fn build_responses_reply(
    state: &UnifiedGatewayState,
    actor: &KeyActor,
    account_id: &str,
    bare: &str,
    response: reqwest::Response,
    request_body: &Value,
    stream: bool,
    content_type: Option<String>,
    pool: Option<&PoolRelayConstraint>,
) -> Result<Response, AttemptFailure> {
    if stream {
        let tail = Arc::new(Mutex::new(String::new()));
        let bill = make_bill(state, actor, bare, tail.clone(), Some(account_id), pool);
        let inner = Box::pin(response.bytes_stream());
        let tapped = tap_tail(inner, tail, bill);
        let custom = Arc::new(resp_protocol::custom_tool_names(request_body));
        let converted = resp_protocol::ResponsesSseStream::new(tapped, bare.to_string(), custom);
        Ok(stream_response(
            StatusCode::OK,
            Some("text/event-stream".into()),
            converted,
        ))
    } else {
        let bytes = response.bytes().await.map_err(|error| AttemptFailure {
            class: FailureClass::Transient,
            status: 0,
            message: format!("读取上游响应失败：{error}"),
            retry_after: None,
        })?;
        let text = String::from_utf8_lossy(&bytes).to_string();
        let is_sse = looks_like_sse(content_type.as_deref(), &text);
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let acc = if is_sse {
            CompletionAccumulator::from_sse(&text)
        } else {
            CompletionAccumulator::from_response(&value)
        };
        if let Some(usage) = usage_from_accumulator(&acc) {
            bill_now(state, actor, bare, usage, Some(account_id), pool);
        }
        let custom = resp_protocol::custom_tool_names(request_body);
        let out = resp_protocol::to_response_object(&acc, bare, &custom);
        Ok(json_response(StatusCode::OK, out))
    }
}

/// `relay::normalize_non_stream` 结果 → OpenAI `chat.completion` JSON（供二次转换复用）。
fn relay_completion_chat_value(completion: &relay::RelayCompletion) -> Value {
    let (prompt, completion_tokens, cached_tokens) = completion
        .usage
        .map(|u| (u.prompt, u.completion, u.cached))
        .unwrap_or((0, 0, 0));
    json!({
        "id": format!("chatcmpl-{}", uuid::Uuid::new_v4().simple()),
        "object": "chat.completion",
        "model": "",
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

/// messages 入站 → anthropic/gemini 上游（经 chat 枢纽）：回包先归一成 OpenAI chat 再转 Anthropic。
#[allow(clippy::too_many_arguments)]
async fn build_anthropic_from_relay_reply(
    state: &UnifiedGatewayState,
    actor: &KeyActor,
    account_id: &str,
    bare: &str,
    response: reqwest::Response,
    protocol: RelayProtocol,
    stream: bool,
    content_type: Option<String>,
    pool: Option<&PoolRelayConstraint>,
) -> Result<Response, AttemptFailure> {
    if stream {
        let tail = Arc::new(Mutex::new(String::new()));
        let bill = make_bill(state, actor, bare, tail.clone(), Some(account_id), pool);
        let inner = Box::pin(response.bytes_stream());
        let translated = translate_relay(inner, tail, bill, protocol, bare);
        let converted = anth_protocol::AnthropicSseStream::new(translated, bare.to_string());
        return Ok(stream_response(
            StatusCode::OK,
            Some("text/event-stream".into()),
            converted,
        ));
    }
    let bytes = response.bytes().await.map_err(|error| AttemptFailure {
        class: FailureClass::Transient,
        status: 0,
        message: format!("读取上游响应失败：{error}"),
        retry_after: None,
    })?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    let is_sse = looks_like_sse(content_type.as_deref(), &text);
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let (out, usage) = if is_sse {
        let acc = CompletionAccumulator::from_sse(&text);
        (
            anth_protocol::aggregate_message(&text, bare),
            usage_from_accumulator(&acc),
        )
    } else {
        let completion = relay::normalize_non_stream(protocol, &value);
        let usage = completion.usage.map(|u| UsageTokens {
            input: u.prompt,
            output: u.completion,
            cached: u.cached,
        });
        let chat_value = relay_completion_chat_value(&completion);
        (
            anth_protocol::message_from_response(&chat_value, bare),
            usage,
        )
    };
    if let Some(usage) = usage {
        bill_now(state, actor, bare, usage, Some(account_id), pool);
    }
    Ok(json_response(StatusCode::OK, out))
}

/// responses 入站 → anthropic/gemini 上游（经 chat 枢纽）：回包先归一成 OpenAI chat 再转 Responses。
#[allow(clippy::too_many_arguments)]
async fn build_responses_from_relay_reply(
    state: &UnifiedGatewayState,
    actor: &KeyActor,
    account_id: &str,
    bare: &str,
    response: reqwest::Response,
    protocol: RelayProtocol,
    request_body: &Value,
    stream: bool,
    content_type: Option<String>,
    pool: Option<&PoolRelayConstraint>,
) -> Result<Response, AttemptFailure> {
    if stream {
        let tail = Arc::new(Mutex::new(String::new()));
        let bill = make_bill(state, actor, bare, tail.clone(), Some(account_id), pool);
        let inner = Box::pin(response.bytes_stream());
        let translated = translate_relay(inner, tail, bill, protocol, bare);
        let custom = Arc::new(resp_protocol::custom_tool_names(request_body));
        let converted =
            resp_protocol::ResponsesSseStream::new(translated, bare.to_string(), custom);
        return Ok(stream_response(
            StatusCode::OK,
            Some("text/event-stream".into()),
            converted,
        ));
    }
    let bytes = response.bytes().await.map_err(|error| AttemptFailure {
        class: FailureClass::Transient,
        status: 0,
        message: format!("读取上游响应失败：{error}"),
        retry_after: None,
    })?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    let is_sse = looks_like_sse(content_type.as_deref(), &text);
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let (acc, usage) = if is_sse {
        let acc = CompletionAccumulator::from_sse(&text);
        let usage = usage_from_accumulator(&acc);
        (acc, usage)
    } else {
        let completion = relay::normalize_non_stream(protocol, &value);
        let usage = completion.usage.map(|u| UsageTokens {
            input: u.prompt,
            output: u.completion,
            cached: u.cached,
        });
        let chat_value = relay_completion_chat_value(&completion);
        let acc = CompletionAccumulator::from_response(&chat_value);
        let usage = usage.or_else(|| usage_from_accumulator(&acc));
        (acc, usage)
    };
    if let Some(usage) = usage {
        bill_now(state, actor, bare, usage, Some(account_id), pool);
    }
    let custom = resp_protocol::custom_tool_names(request_body);
    let out = resp_protocol::to_response_object(&acc, bare, &custom);
    Ok(json_response(StatusCode::OK, out))
}

/// responses 上游（codex）→ chat 入站：非流式转 `chat.completion`；流式转 chat chunk SSE。
#[allow(clippy::too_many_arguments)]
async fn build_chat_from_responses_reply(
    state: &UnifiedGatewayState,
    actor: &KeyActor,
    account_id: &str,
    bare: &str,
    response: reqwest::Response,
    stream: bool,
    content_type: Option<String>,
    pool: Option<&PoolRelayConstraint>,
) -> Result<Response, AttemptFailure> {
    if stream {
        let tail = Arc::new(Mutex::new(String::new()));
        let bill = make_bill(state, actor, bare, tail.clone(), Some(account_id), pool);
        let inner = Box::pin(response.bytes_stream());
        let tapped = tap_tail(inner, tail, bill);
        let converted =
            super::responses_bridge::ResponsesToChatStream::new(tapped, bare.to_string());
        Ok(stream_response(
            StatusCode::OK,
            Some("text/event-stream".into()),
            converted,
        ))
    } else {
        let bytes = read_upstream_bytes(response).await?;
        let text = String::from_utf8_lossy(&bytes).to_string();
        let value = responses_json_from_text(&text, content_type.as_deref());
        let out = super::responses_bridge::responses_json_to_chat(&value, bare);
        if let Some(usage) = usage_from_json(&out) {
            bill_now(state, actor, bare, usage, Some(account_id), pool);
        }
        Ok(json_response(StatusCode::OK, out))
    }
}

/// responses 上游（codex）→ messages 入站：先经 `responses_bridge` 归一到 OpenAI chat，
/// 再用既有 Anthropic 转换（非流式 `message_from_response`；流式 `AnthropicSseStream`）。
#[allow(clippy::too_many_arguments)]
async fn build_anthropic_from_responses_reply(
    state: &UnifiedGatewayState,
    actor: &KeyActor,
    account_id: &str,
    bare: &str,
    response: reqwest::Response,
    stream: bool,
    content_type: Option<String>,
    pool: Option<&PoolRelayConstraint>,
) -> Result<Response, AttemptFailure> {
    if stream {
        let tail = Arc::new(Mutex::new(String::new()));
        let bill = make_bill(state, actor, bare, tail.clone(), Some(account_id), pool);
        let inner = Box::pin(response.bytes_stream());
        let tapped = tap_tail(inner, tail, bill);
        let chat_stream =
            super::responses_bridge::ResponsesToChatStream::new(tapped, bare.to_string());
        let converted = anth_protocol::AnthropicSseStream::new(chat_stream, bare.to_string());
        Ok(stream_response(
            StatusCode::OK,
            Some("text/event-stream".into()),
            converted,
        ))
    } else {
        let bytes = read_upstream_bytes(response).await?;
        let text = String::from_utf8_lossy(&bytes).to_string();
        let value = responses_json_from_text(&text, content_type.as_deref());
        let chat = super::responses_bridge::responses_json_to_chat(&value, bare);
        if let Some(usage) = usage_from_json(&chat) {
            bill_now(state, actor, bare, usage, Some(account_id), pool);
        }
        Ok(json_response(
            StatusCode::OK,
            anth_protocol::message_from_response(&chat, bare),
        ))
    }
}

async fn read_upstream_bytes(response: reqwest::Response) -> Result<Bytes, AttemptFailure> {
    response.bytes().await.map_err(|error| AttemptFailure {
        class: FailureClass::Transient,
        status: 0,
        message: format!("读取上游响应失败：{error}"),
        retry_after: None,
    })
}

/// Responses 非流式响应体：正常是 JSON；若上游仍回了 SSE（`response.completed` 等事件
/// 带 `response` 对象），取最后一个 `response` 对象，避免误当空对象。
fn responses_json_from_text(text: &str, content_type: Option<&str>) -> Value {
    if !looks_like_sse(content_type, text) {
        return serde_json::from_str(text).unwrap_or(Value::Null);
    }
    let mut last = Value::Null;
    for line in text.lines() {
        let Some(data) = line.trim_start().strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if let Some(response) = event.get("response").filter(|response| response.is_object()) {
            last = response.clone();
        }
    }
    last
}

fn looks_like_sse(content_type: Option<&str>, text: &str) -> bool {
    let ct = content_type.unwrap_or("").to_ascii_lowercase();
    if ct.contains("event-stream") {
        return true;
    }
    text.trim_start().starts_with("data:")
}

fn usage_from_accumulator(acc: &CompletionAccumulator) -> Option<UsageTokens> {
    let input = acc.prompt_tokens.unwrap_or(0);
    let output = acc.completion_tokens.unwrap_or(0);
    if input == 0 && output == 0 {
        return None;
    }
    let cached = acc
        .raw_usage
        .as_ref()
        .and_then(|usage| {
            usage
                .get("prompt_tokens_details")
                .and_then(|details| details.get("cached_tokens"))
                .or_else(|| {
                    usage
                        .get("input_tokens_details")
                        .and_then(|details| details.get("cached_tokens"))
                })
                .or_else(|| usage.get("cache_read_input_tokens"))
                .and_then(Value::as_u64)
        })
        .unwrap_or(0);
    Some(UsageTokens {
        input,
        output,
        cached,
    })
}

fn usage_json(usage: Option<UsageTokens>) -> Value {
    match usage {
        Some(usage) => json!({
            "prompt_tokens": usage.input,
            "completion_tokens": usage.output,
            "total_tokens": usage.input.saturating_add(usage.output),
            "cached_tokens": usage.cached,
        }),
        None => json!({ "prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0 }),
    }
}

fn bill_now(
    state: &UnifiedGatewayState,
    actor: &KeyActor,
    model: &str,
    usage: UsageTokens,
    account: Option<&str>,
    pool: Option<&PoolRelayConstraint>,
) {
    bill_after_response_with_account(actor, state, model, usage, config::now_ms(), account);
    // P4 账号池记账：作用域 `pool:{provider_id}`，按 usage 折算 USD 记一笔。
    if let (Some(pool), Some(account_id)) = (pool, account) {
        let usd = state.prices.cost_usd(model, usage.input, usage.output, usage.cached);
        state.budget.record_account_pool_usage(
            &pool.provider_id,
            account_id,
            usd,
            usage.total(),
            usage.cached,
        );
    }
}

/// 流结束（正常结束 / 出错）时按 SSE 尾部 usage 记一笔账。
fn make_bill(
    state: &UnifiedGatewayState,
    actor: &KeyActor,
    model: &str,
    tail: TailBuf,
    account: Option<&str>,
    pool: Option<&PoolRelayConstraint>,
) -> BillSlot {
    let state = state.clone();
    let actor = actor.clone();
    let model = model.to_string();
    let account = account.map(str::to_string);
    let pool = pool.cloned();
    Arc::new(Mutex::new(Some(Box::new(move || {
        let text = tail.lock().map(|guard| guard.clone()).unwrap_or_default();
        if let Some(breakdown) =
            crate::unified::routes::usage_breakdown_from_sse_tail(&text)
        {
            let usage = UsageTokens {
                input: breakdown.prompt,
                output: breakdown.completion,
                cached: breakdown.cached,
            };
            bill_after_response_with_account(
                &actor,
                &state,
                &model,
                usage,
                config::now_ms(),
                account.as_deref(),
            );
            if let (Some(pool), Some(account_id)) = (&pool, account.as_deref()) {
                let usd = state.prices.cost_usd(
                    &model,
                    usage.input,
                    usage.output,
                    usage.cached,
                );
                state.budget.record_account_pool_usage(
                    &pool.provider_id,
                    account_id,
                    usd,
                    usage.input.saturating_add(usage.output),
                    usage.cached,
                );
            }
        }
    }))))
}

/// 原样转发上游字节流，同时把原始文本追加到尾部缓冲（限长），流末触发记账。
fn tap_tail<S>(
    inner: S,
    tail: TailBuf,
    bill: BillSlot,
) -> BoxStream<'static, Result<Bytes, std::io::Error>>
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
{
    futures_util::stream::unfold(
        (Box::pin(inner), tail, bill),
        |(mut inner, tail, bill)| async move {
            match inner.next().await {
                Some(Ok(bytes)) => {
                    if let Ok(mut guard) = tail.lock() {
                        guard.push_str(&String::from_utf8_lossy(&bytes));
                        if guard.len() > TAIL_LIMIT {
                            let start = guard.len() - TAIL_LIMIT;
                            *guard = guard[start..].to_string();
                        }
                    }
                    Some((Ok(bytes), (inner, tail, bill)))
                }
                Some(Err(error)) => {
                    fire_bill(&bill);
                    Some((
                        Err(std::io::Error::other(error.to_string())),
                        (inner, tail, bill),
                    ))
                }
                None => {
                    fire_bill(&bill);
                    None
                }
            }
        },
    )
    .boxed()
}

/// 把 anthropic/gemini 上游 SSE 事件翻译成 OpenAI `chat.completion.chunk` 帧。
///
/// 翻译与供应商 driver 共用 [`OpenAiStreamTranslator`]（正文 / thinking / 工具调用增量 /
/// finish_reason / usage 收尾）；`tail` 记录的是**转换后的帧**，收尾的 usage 帧因此能
/// 被 `usage_breakdown_from_sse_tail` 解析（Gemini 的 `usageMetadata` 上游形状本解析器不认）。
fn translate_relay(
    inner: UpstreamBytes,
    tail: TailBuf,
    bill: BillSlot,
    protocol: RelayProtocol,
    id: &str,
) -> BoxStream<'static, Result<Bytes, std::io::Error>> {
    futures_util::stream::unfold(
        TranslateState {
            inner,
            buf: String::new(),
            tail,
            bill,
            translator: OpenAiStreamTranslator::new(id.to_string(), "", protocol),
            done: false,
        },
        |mut state| async move {
            if state.done {
                return None;
            }
            loop {
                let sep = state
                    .buf
                    .find("\r\n\r\n")
                    .map(|pos| ("\r\n\r\n", pos))
                    .or_else(|| state.buf.find("\n\n").map(|pos| ("\n\n", pos)));
                if let Some((sep, pos)) = sep {
                    let event: String = state.buf[..pos].to_string();
                    state.buf = state.buf[pos + sep.len()..].to_string();
                    if is_done_event(&event) {
                        state.done = true;
                        let tail_frame = state.translator.finish();
                        append_tail(&state.tail, &tail_frame);
                        fire_bill(&state.bill);
                        return Some((Ok(Bytes::from(tail_frame)), state));
                    }
                    if let Some((event_type, value)) = parse_sse_event(&event) {
                        let frame = state.translator.on_event(&event_type, &value);
                        if !frame.is_empty() {
                            append_tail(&state.tail, &frame);
                            return Some((Ok(Bytes::from(frame)), state));
                        }
                    }
                    continue;
                }
                match state.inner.next().await {
                    Some(Ok(bytes)) => {
                        state.buf.push_str(&String::from_utf8_lossy(&bytes));
                    }
                    Some(Err(error)) => {
                        state.done = true;
                        fire_bill(&state.bill);
                        return Some((Err(std::io::Error::other(error.to_string())), state));
                    }
                    None => {
                        state.done = true;
                        let tail_frame = state.translator.finish();
                        append_tail(&state.tail, &tail_frame);
                        fire_bill(&state.bill);
                        return Some((Ok(Bytes::from(tail_frame)), state));
                    }
                }
            }
        },
    )
    .boxed()
}

struct TranslateState {
    inner: UpstreamBytes,
    buf: String,
    tail: TailBuf,
    bill: BillSlot,
    translator: OpenAiStreamTranslator,
    done: bool,
}

fn append_tail(tail: &TailBuf, event: &str) {
    if let Ok(mut guard) = tail.lock() {
        guard.push_str(event);
        guard.push_str("\n\n");
        if guard.len() > TAIL_LIMIT {
            let start = guard.len() - TAIL_LIMIT;
            *guard = guard[start..].to_string();
        }
    }
}

fn fire_bill(bill: &BillSlot) {
    if let Ok(mut guard) = bill.lock() {
        if let Some(callback) = guard.take() {
            callback();
        }
    }
}

// ─────────────────────────── 失败分类 / 选号纯函数 ───────────────────────────

/// 响应文本是否像「额度耗尽」（§5.3：402，或 403/400/429 信封按关键字判配额耗尽）。
///
/// 注意不收裸 `insufficient`：403 `insufficient permissions` 是权限问题，必须留在
/// `Unauthorized`；只认真实的额度 / 余额措辞。
fn is_quota_text(lower_text: &str) -> bool {
    const QUOTA_MARKERS: [&str; 9] = [
        "quota",
        "exhausted",
        "insufficient balance",
        "insufficient_quota",
        "balance",
        "billing",
        "额度",
        "余额",
        "credit",
    ];
    QUOTA_MARKERS
        .iter()
        .any(|marker| lower_text.contains(marker))
}

/// 403 是否是「账号本身被停用 / 封禁」而不是凭据失效或额度耗尽（移植 magpie
/// `gateway/account_inactive.go` 与 `provider/account_suspended.go` 的核心判定）。
///
/// 只认 403：其它状态码的同款字样可能是请求参数 / 模型 / 计费问题。命中任一即算：
/// - `error.code` 或顶层 `code` 等于 `account_inactive`（忽略大小写）；
/// - 上游原话只有一句 `account is not active`（允许前导 vendor 名称与句号）；
/// - 已知封禁措辞：`TEMPORARILY_SUSPENDED`（Kiro）、`account has been banned` /
///   code `410004`（AutoClaw）、`*-blocked:suspended`（xAI）。
fn is_account_inactive(body: &Value, text_lower: &str) -> bool {
    let code_text = body
        .pointer("/error/code")
        .and_then(Value::as_str)
        .or_else(|| body.get("code").and_then(Value::as_str));
    if code_text
        .map(|code| code.trim().eq_ignore_ascii_case("account_inactive"))
        .unwrap_or(false)
    {
        return true;
    }
    let reason = body
        .pointer("/error/reason")
        .and_then(Value::as_str)
        .or_else(|| body.get("reason").and_then(Value::as_str))
        .unwrap_or_default()
        .trim();
    if reason
        .to_ascii_lowercase()
        .contains("temporarily_suspended")
    {
        return true;
    }
    // 只有「account is not active」这一句才算：带 billing 等附加说明的属于额度问题。
    let first_line = text_lower.lines().next().unwrap_or("").trim();
    let sentence = first_line
        .rsplit_once(": ")
        .map(|(_, rest)| rest)
        .unwrap_or(first_line)
        .trim_end_matches('.')
        .trim();
    if sentence == "account is not active" {
        return true;
    }
    // 已知封禁措辞（见函数文档）。xAI 的 `blocked:suspended` 用子串匹配兜住族名。
    text_lower.contains("temporarily_suspended")
        || text_lower.contains("account has been banned")
        || text_lower.contains("blocked:suspended")
        || body
            .pointer("/error/code")
            .map(|code| code.as_i64() == Some(410004) || code.as_str() == Some("410004"))
            .unwrap_or(false)
        || body
            .get("code")
            .map(|code| code.as_i64() == Some(410004) || code.as_str() == Some("410004"))
            .unwrap_or(false)
}

/// 按 HTTP 状态 + 响应片段分类失败（首字节前判定，§5.3）。
fn classify_failure(status: u16, _headers: &HeaderMap, body: &Value) -> FailureClass {
    let text = upstream_message(status, body).to_ascii_lowercase();
    match status {
        401 => FailureClass::Unauthorized,
        403 => {
            if is_quota_text(&text) {
                FailureClass::Quota
            } else if is_account_inactive(body, &text) {
                FailureClass::AccountInactive
            } else {
                FailureClass::Unauthorized
            }
        }
        402 => FailureClass::Quota,
        400 => {
            if is_quota_text(&text) {
                FailureClass::Quota
            } else {
                FailureClass::FatalRequest
            }
        }
        429 => {
            if is_quota_text(&text) {
                FailureClass::Quota
            } else {
                FailureClass::RateLimit
            }
        }
        404 | 413 | 422 => FailureClass::FatalRequest,
        s if s >= 500 => FailureClass::Transient,
        _ => FailureClass::FatalRequest,
    }
}

/// 提取 `Retry-After` 头或 body 里的 `retry_after` / `retryDelay` / `retry_after_secs`（秒）。
fn parse_retry_after(headers: &HeaderMap, body: &Value) -> Option<u64> {
    if let Some(raw) = headers
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
    {
        if let Ok(secs) = raw.trim().parse::<u64>() {
            return Some(secs);
        }
    }
    for key in ["retry_after", "retryDelay", "retry_after_secs", "retry_after_seconds"] {
        if let Some(secs) = body
            .get(key)
            .and_then(|value| value.as_u64().or_else(|| value.as_f64().map(|f| f as u64)))
        {
            return Some(secs);
        }
    }
    None
}

/// 选号：粘性命中且可用排第一；其余按 LRU（进程内 `last_used`，从未用过视为最旧）排序，
/// 并列保持账号列表顺序；在冷却中的跳过。
///
/// 全在冷却（非冷却候选为空）时按 §5.2 第 5 步兜底：取 `rest_until` 最早解冻的
/// **一个**可用账号试一次（`reason = "resting-only"`），避免长时全拒。
/// 只有「没有任何 enabled 且有 credential 的账号」才返回空（→ 503 `upstream_no_account`）。
#[cfg(test)]
fn pick_candidates(
    source_id: &str,
    accounts: &[AccountRuntime],
    resting: &HashMap<String, i64>,
    sticky_account: Option<&str>,
    last_used: &HashMap<String, i64>,
) -> Vec<Picked> {
    pick_candidates_at(source_id, accounts, resting, sticky_account, last_used, config::now_ms())
}

/// P5 账号级额度 / 续期 / 过期感知选号：
/// - 过期账号（`expires_at <= now`）不参与；
/// - 额度耗尽账号（`quota_limit > 0` 且续期前已用 >= 上限）仅在无健康账号时兜底（`quota-exhausted`）；
/// - 健康账号按剩余额度比例降序，再按 sticky / last_used 排序。
#[cfg(test)]
fn pick_candidates_at(
    source_id: &str,
    accounts: &[AccountRuntime],
    resting: &HashMap<String, i64>,
    sticky_account: Option<&str>,
    last_used: &HashMap<String, i64>,
    now: i64,
) -> Vec<Picked> {
    pick_candidates_with_strategy(
        source_id,
        accounts,
        resting,
        sticky_account,
        last_used,
        None,
        now,
    )
}

/// 可配置策略的账号选号（`routing` 空 / `smart` / 未知 = 原有额度比例 + sticky/LRU）。
///
/// 显式策略（`order` / `rotate` / `usage` / `pace` / `weight` / `fast` / `drain` /
/// `pace-drain` / `cheap` 等）在过滤停用 / 过期 / 额度耗尽 / 冷却后按
/// `sources::routing` 排序；`cheap` / `free` / `expiring` / `free-cheap` / `fit`
/// 在同一来源内无价格/上下文差异，退化为账号列表顺序。
#[allow(clippy::too_many_arguments)]
fn pick_candidates_with_strategy(
    source_id: &str,
    accounts: &[AccountRuntime],
    resting: &HashMap<String, i64>,
    sticky_account: Option<&str>,
    last_used: &HashMap<String, i64>,
    routing_raw: Option<&str>,
    now: i64,
) -> Vec<Picked> {
    let mut healthy: Vec<&AccountRuntime> = Vec::new();
    let mut resting_candidates: Vec<(&AccountRuntime, i64)> = Vec::new();
    let mut exhausted_candidates: Vec<&AccountRuntime> = Vec::new();
    for account in accounts {
        if !account.enabled || account.credential.is_empty() {
            continue;
        }
        if account.expires_at.is_some_and(|expires| expires <= now) {
            continue;
        }
        let quota_remaining = account.quota_limit.filter(|limit| *limit > 0.0).map(|limit| {
            let renewed = account.quota_reset_at.is_some_and(|reset| reset <= now);
            let used = if renewed { 0.0 } else { account.quota_used.unwrap_or(0.0) };
            limit - used
        });
        if quota_remaining.is_some_and(|remaining| remaining <= 0.0) {
            exhausted_candidates.push(account);
            continue;
        }
        if let Some(until) = resting.get(&account.id) {
            resting_candidates.push((account, *until));
            continue;
        }
        healthy.push(account);
    }
    let strategy = super::routing::RoutingStrategy::parse(routing_raw);
    let mut candidates: Vec<Picked> = if let Some(strategy) = strategy {
        let namespace = format!("up|{source_id}");
        let items: Vec<super::routing::RankItem> = healthy
            .iter()
            .enumerate()
            .map(|(index, account)| super::routing::RankItem {
                id: account.id.clone(),
                weight: account.weight.unwrap_or(1).clamp(1, 100),
                pace: super::routing::pace_score(
                    account.quota_limit,
                    account.quota_used,
                    account.quota_reset_at,
                    now,
                ),
                used: super::routing::usage(&namespace, &account.id),
                latency_ms: super::routing::latency_ms(&namespace, &account.id),
                index,
            })
            .collect();
        super::routing::order_items(strategy, &namespace, items, now)
            .into_iter()
            .map(|account_id| Picked {
                account_id,
                reason: strategy.as_str(),
            })
            .collect()
    } else {
        let mut selected: Vec<Picked> = healthy
            .iter()
            .map(|account| Picked {
                account_id: account.id.clone(),
                reason: if Some(account.id.as_str()) == sticky_account {
                    "sticky"
                } else {
                    "lru"
                },
            })
            .collect();
        let quota_ratio = |id: &str| -> f64 {
        accounts
            .iter()
            .find(|account| account.id == id)
            .and_then(|account| {
                let limit = account.quota_limit.filter(|limit| *limit > 0.0)?;
                let renewed = account.quota_reset_at.is_some_and(|reset| reset <= now);
                let used = if renewed { 0.0 } else { account.quota_used.unwrap_or(0.0) };
                Some(((limit - used) / limit).clamp(0.0, 1.0))
            })
            .unwrap_or(1.0)
    };
        // sticky 优先；其余按剩余额度比例降序，再按 last_used 升序（最久未用最先），未用过 = 0 最旧。
        // 稳定排序保持并列时的账号列表顺序。
        selected.sort_by(|left, right| {
            let left_sticky = (left.reason == "sticky") as u8;
            let right_sticky = (right.reason == "sticky") as u8;
            right_sticky
                .cmp(&left_sticky)
                .then_with(|| quota_ratio(&right.account_id).partial_cmp(&quota_ratio(&left.account_id)).unwrap_or(std::cmp::Ordering::Equal))
                .then_with(|| {
                    let left_used = last_used
                        .get(&last_used_key(source_id, &left.account_id))
                        .copied()
                        .unwrap_or(0);
                    let right_used = last_used
                        .get(&last_used_key(source_id, &right.account_id))
                        .copied()
                        .unwrap_or(0);
                    left_used.cmp(&right_used)
                })
        });
        selected
    };
    if candidates.is_empty() {
        if let Some((account, _)) = resting_candidates
            .into_iter()
            .min_by_key(|(account, until)| (*until, account.id.as_str()))
        {
            candidates.push(Picked {
                account_id: account.id.clone(),
                reason: "resting-only",
            });
        } else if let Some(account) = exhausted_candidates.into_iter().min_by_key(|account| {
            account.quota_reset_at.unwrap_or(i64::MAX)
        }) {
            // 全部账号额度耗尽：优先最早续期的账号兜底，reason 标 `quota-exhausted`。
            candidates.push(Picked {
                account_id: account.id.clone(),
                reason: "quota-exhausted",
            });
        }
    }
    candidates
}

/// 把一次失败写进冷却 / 错误台账（轮换模式专用；固定端口不调用）。
fn apply_failure(source_id: &str, account: &AccountRuntime, fail: &AttemptFailure, now: i64) {
    match fail.class {
        FailureClass::Unauthorized => {
            // §5.3：写账号 last_error + credential_health（不冷却）。
            gateway_sources::note_upstream_account_error(&account.id, &fail.message);
            buddy_switch_core::modules::credential_health::record_revocation(
                "upstream",
                &account.agent_id,
                &account.id,
                Some(i64::from(fail.status)),
                None,
                "unified_gateway",
                &fail.message,
            );
        }
        FailureClass::AccountInactive => {
            // 403 停用 / 封禁：写 last_error（便于账号行展示），按 Suspended 长冷却，
            // **不写 credential_health 吊销**（凭据未被吊销），并记下独立限流提示。
            gateway_sources::note_upstream_account_error(&account.id, &fail.message);
            gateway_rests::note_failure(
                source_id,
                &account.id,
                RestReason::Suspended,
                fail.retry_after,
                now,
            );
            gateway_rests::note_limit_notice(
                source_id,
                &account.id,
                RestReason::Suspended,
                fail.status,
                &fail.message,
                fail.retry_after,
                now,
            );
        }
        FailureClass::RateLimit => {
            gateway_rests::note_failure(
                source_id,
                &account.id,
                RestReason::RateLimit,
                fail.retry_after,
                now,
            );
            gateway_rests::note_limit_notice(
                source_id,
                &account.id,
                RestReason::RateLimit,
                fail.status,
                &fail.message,
                fail.retry_after,
                now,
            );
        }
        FailureClass::Quota => {
            gateway_rests::note_failure(
                source_id,
                &account.id,
                RestReason::Quota,
                fail.retry_after,
                now,
            );
            gateway_rests::note_limit_notice(
                source_id,
                &account.id,
                RestReason::Quota,
                fail.status,
                &fail.message,
                fail.retry_after,
                now,
            );
        }
        FailureClass::Transient | FailureClass::FatalRequest => {}
    }
}

fn fail_to_source_error(fail: &AttemptFailure, _fixed: bool) -> SourceError {
    match fail.class {
        FailureClass::FatalRequest => {
            let status = StatusCode::from_u16(fail.status).unwrap_or(StatusCode::BAD_REQUEST);
            let (norm_status, norm_kind, norm_code, norm_message) =
                super::normalize_source_error(status, "invalid_request_error", "upstream_request_invalid", &fail.message);
            let code = if norm_code == "dynamic" { "upstream_request_invalid".to_string() } else { norm_code.to_string() };
            SourceError::new(norm_status, norm_kind, code, norm_message)
        }
        FailureClass::Unauthorized => SourceError::new(
            StatusCode::BAD_GATEWAY,
            "api_error",
            "upstream_account_unauthorized",
            fail.message.clone(),
        ),
        FailureClass::AccountInactive => SourceError::new(
            StatusCode::BAD_GATEWAY,
            "api_error",
            "upstream_account_suspended",
            fail.message.clone(),
        ),
        _ => {
            // 非 Fatal 但消息明确是上下文超限（部分网关把它包成 5xx/429）：按统一 code 归一。
            let status = StatusCode::from_u16(fail.status).unwrap_or(StatusCode::BAD_GATEWAY);
            if super::is_context_length_error("", &fail.message) {
                SourceError::new(
                    StatusCode::BAD_REQUEST,
                    "invalid_request_error",
                    "context_length_exceeded",
                    fail.message.clone(),
                )
            } else {
                SourceError::new(
                    status,
                    "api_error",
                    "upstream_all_accounts_failed",
                    fail.message.clone(),
                )
            }
        }
    }
}

fn summarize_failures(failures: &[AttemptFailure]) -> String {
    if failures.is_empty() {
        return "全部上游账号尝试失败".to_string();
    }
    let parts: Vec<String> = failures
        .iter()
        .map(|fail| {
            if fail.status == 0 {
                format!("网络错误：{}", fail.message)
            } else {
                format!("HTTP {}：{}", fail.status, fail.message)
            }
        })
        .collect();
    format!("全部上游账号尝试失败：{}", parts.join("；"))
}

fn upstream_message(status: u16, body: &Value) -> String {
    let raw = body
        .get("error")
        .and_then(|error| error.get("message").and_then(Value::as_str))
        .or_else(|| body.get("message").and_then(Value::as_str))
        .or_else(|| body.get("detail").and_then(Value::as_str));
    let message = raw.unwrap_or("上游错误");
    format!("上游 HTTP {status}：{message}")
        .chars()
        .take(300)
        .collect()
}

// ─────────────────────────── 粘性表 ───────────────────────────

fn sticky_key(source_id: &str, session: &str) -> String {
    format!("{source_id}|{session}")
}

fn sticky_lookup(source_id: &str, session: Option<&str>, now: i64) -> Option<String> {
    let session = session?;
    let key = sticky_key(source_id, session);
    let guard = STICKY.get_or_init(|| Mutex::new(HashMap::new())).lock().ok()?;
    let (account, expires_at) = guard.get(&key)?;
    if *expires_at > now {
        Some(account.clone())
    } else {
        None
    }
}

fn sticky_bind(source_id: &str, session: &str, account: &str, ttl_ms: i64, now: i64) {
    if ttl_ms <= 0 {
        return;
    }
    let key = sticky_key(source_id, session);
    if let Ok(mut guard) = STICKY.get_or_init(|| Mutex::new(HashMap::new())).lock() {
        guard.insert(key, (account.to_string(), now + ttl_ms));
    }
}

// ─────────────────────────── 模型清单探测 ───────────────────────────

/// 探测上游 `/models`；成功缓存 10min，失败负缓存 60s；刷新失败保留上一次成功值
/// （但仍按失败 TTL 60s 重试）。缓存 key 含 base / 协议 / 凭据指纹，换号或改 base 自动失效。
pub async fn models(source_id: &str) -> ModelsCatalog {
    let now = config::now_ms();
    let unavailable = |note: &str| ModelsCatalog {
        ids: None,
        source: "unavailable",
        fetched_at: None,
        note: Some(note.to_string()),
    };
    let Some(spec) = gateway_sources::resolve(source_id) else {
        return unavailable("上游来源不存在");
    };
    let SourceRef::Upstream { agent_id } = &spec.source else {
        return unavailable("来源不是上游账本");
    };
    let Some(adapter) = upstream_providers::adapter_for(agent_id) else {
        return unavailable("上游适配器未就绪");
    };

    // adapter 自带静态表优先（真实来源是内置快照，不是实时拉取）。
    if !adapter.models.is_empty() {
        return ModelsCatalog {
            ids: Some(adapter.models.clone()),
            source: "builtin",
            fetched_at: None,
            note: None,
        };
    }

    let Some(base) = adapter.base_url.as_deref() else {
        return unavailable("上游 base URL 未配置");
    };
    let accounts = gateway_sources::upstream_accounts(agent_id);
    let Some(credential) = accounts
        .iter()
        .find(|account| account.enabled && !account.credential.is_empty())
        .map(|account| account.credential.clone())
    else {
        return unavailable("上游未配置可用账号凭据");
    };
    let cache_key = format!(
        "{source_id}|{}|{}|{:x}",
        base.trim_end_matches('/'),
        adapter.protocol,
        fnv1a_text(&credential)
    );
    if let Some(entry) = MODELS_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()
        .and_then(|guard| guard.get(&cache_key).cloned())
    {
        let ttl = if entry.failed {
            MODELS_TTL_FAILURE_MS
        } else {
            MODELS_TTL_SUCCESS_MS
        };
        if now - entry.fetched_at < ttl {
            return match entry.models {
                Some(ids) => ModelsCatalog {
                    ids: Some(ids),
                    source: "cached",
                    fetched_at: entry.last_success_at.or(Some(entry.fetched_at)),
                    note: entry.failed.then(|| "上游模型清单刷新失败，使用上次缓存".to_string()),
                },
                None => unavailable("上游模型清单不可用（上游未提供 /models 或适配器未就绪）"),
            };
        }
    }

    let protocol = RelayProtocol::parse(&adapter.protocol);
    let url = match protocol {
        RelayProtocol::Anthropic => anthropic_models_url(base),
        _ => format!("{}/models", base.trim_end_matches('/')),
    };

    let headers = auth_headers(&adapter, &credential);
    let client_cfg = crate::unified::config::UnifiedGatewayConfig::load();
    let client = match outbound_client_for(&client_cfg, Some(Duration::from_secs(5))) {
        Ok(client) => client,
        Err(_) => {
            cache_put(&cache_key, now, None, None, true);
            return unavailable("上游 HTTP 客户端初始化失败");
        }
    };
    let mut request = client.get(&url);
    for (key, value) in &headers {
        request = request.header(key, value);
    }
    request = request.header("Accept", "application/json");

    let fetched = match request.send().await {
        Ok(response) if response.status().is_success() => {
            let text = response.text().await.unwrap_or_default();
            let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            // 空清单 ⇒ 视为「拿不到」（None，直通），不缓存成「成功的空目录」。
            let models = parse_models(&value);
            if models.is_empty() {
                None
            } else {
                Some(models)
            }
        }
        _ => None,
    };

    if let Some(models) = fetched {
        cache_put(&cache_key, now, Some(now), Some(models.clone()), false);
        return ModelsCatalog {
            ids: Some(models),
            source: "live",
            fetched_at: Some(now),
            note: None,
        };
    }

    // 刷新失败保留上一次成功值；但 TTL 仍按「本次刷新失败」算 60s。
    let previous = MODELS_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()
        .and_then(|guard| guard.get(&cache_key).cloned());
    let last_success = previous
        .as_ref()
        .and_then(|entry| entry.last_success_at.or(entry.models.as_ref().map(|_| entry.fetched_at)));
    let previous_models = previous.and_then(|entry| entry.models);
    cache_put(&cache_key, now, last_success, previous_models.clone(), true);
    match previous_models {
        Some(ids) => ModelsCatalog {
            ids: Some(ids),
            source: "cached",
            fetched_at: last_success,
            note: Some("上游模型清单刷新失败，使用上次缓存".to_string()),
        },
        None => unavailable("上游模型清单不可用（上游未提供 /models 或适配器未就绪）"),
    }
}

fn fnv1a_text(text: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn cache_put(
    cache_key: &str,
    fetched: i64,
    last_success_at: Option<i64>,
    models: Option<Vec<String>>,
    failed: bool,
) {
    if let Ok(mut guard) = MODELS_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        guard.insert(
            cache_key.to_string(),
            ModelsCacheEntry {
                fetched_at: fetched,
                last_success_at,
                models,
                failed,
            },
        );
    }
}

/// 归一化模型 id：兼容 OpenAI/Anthropic `data[].id` 与 Gemini `models[].name`；去 `models/` 前缀。
fn parse_models(value: &Value) -> Vec<String> {
    let array = value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.get("models").and_then(Value::as_array));
    let mut ids: Vec<String> = Vec::new();
    if let Some(array) = array {
        for item in array {
            let id = item
                .get("id")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str);
            if let Some(id) = id {
                let id = id.strip_prefix("models/").unwrap_or(id).to_string();
                if !id.is_empty() {
                    ids.push(id);
                }
            }
        }
    }
    ids.sort();
    ids.dedup();
    ids
}

// ─────────────────────────── HTTP 客户端 / 响应构造 ───────────────────────────

/// 上游出站客户端：走统一工厂（代理链 + 可配超时），与 Provider 行为一致。
///
/// - `upstream_proxy`：空 / `global` → 跟随系统代理；`direct` → 显式直连；其余按代理 URL；
/// - `upstream_connect_timeout_ms` / `upstream_read_timeout_ms`：默认 15s / 300s（不设总超时）；
/// - `timeout`：探测（如模型清单 5s）传入的总超时；长流式不传。
fn outbound_client_for(
    config: &crate::unified::config::UnifiedGatewayConfig,
    timeout: Option<Duration>,
) -> Result<reqwest::Client, String> {
    let proxy = super::http_client::ProxyMode::parse(config.upstream_proxy.as_deref());
    let timeouts = super::http_client::ClientTimeouts::from_ms(
        Some(config.upstream_connect_timeout_ms),
        Some(config.upstream_read_timeout_ms),
        timeout,
    );
    super::http_client::client(proxy, timeouts, super::http_client::RedirectMode::UpstreamSafe)
}

/// 账号池账号专属出站客户端：`proxy` 为 `Some` 时按 `account_proxies` 覆盖代理（`ProxyMode::Url`）；
/// `server_pin` 为 provider `transport.serverPin`（合法指纹才挂载，非法构建期报错）；
/// 无代理且无 pin 时回落到统一上游客户端（全局代理 / 直连 / 系统代理）。
fn pool_client_for(
    config: &crate::unified::config::UnifiedGatewayConfig,
    proxy: Option<&str>,
    timeout: Option<Duration>,
    server_pin: Option<&str>,
) -> Result<reqwest::Client, String> {
    let options = super::http_client::ClientOptions {
        server_pin: server_pin
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string),
        ..super::http_client::ClientOptions::default()
    };
    let has_pin = options.server_pin.is_some();
    match proxy.map(str::trim).filter(|value| !value.is_empty()) {
        Some(proxy) => {
            let timeouts = super::http_client::ClientTimeouts::from_ms(
                Some(config.upstream_connect_timeout_ms),
                Some(config.upstream_read_timeout_ms),
                timeout,
            );
            super::http_client::client_with_options(
                super::http_client::ProxyMode::Url(proxy.to_string()),
                timeouts,
                super::http_client::RedirectMode::UpstreamSafe,
                options,
            )
        }
        None if has_pin => {
            // 无显式代理但配置了 serverPin：沿用全局上游代理 / 超时，仅追加 TLS 指纹选项。
            let proxy = super::http_client::ProxyMode::parse(config.upstream_proxy.as_deref());
            let timeouts = super::http_client::ClientTimeouts::from_ms(
                Some(config.upstream_connect_timeout_ms),
                Some(config.upstream_read_timeout_ms),
                timeout,
            );
            super::http_client::client_with_options(
                proxy,
                timeouts,
                super::http_client::RedirectMode::UpstreamSafe,
                options,
            )
        }
        None => outbound_client_for(config, timeout),
    }
}

fn passthrough_bytes(status: StatusCode, content_type: Option<String>, bytes: Bytes) -> Response {
    let mut builder = Response::builder().status(status);
    if let Some(content_type) = content_type {
        builder = builder.header(header::CONTENT_TYPE, content_type);
    }
    builder
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn stream_response(
    status: StatusCode,
    content_type: Option<String>,
    stream: impl Stream<Item = Result<Bytes, std::io::Error>> + Send + 'static,
) -> Response {
    let mut builder = Response::builder().status(status);
    let content_type = content_type.unwrap_or_else(|| "text/event-stream".into());
    builder = builder.header(header::CONTENT_TYPE, content_type);
    builder
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn json_response(status: StatusCode, value: Value) -> Response {
    (status, axum::Json(value)).into_response()
}

// ─────────────────────────── 单测 ───────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderMap;

    fn account(id: &str, enabled: bool, credential: &str) -> AccountRuntime {
        AccountRuntime {
            id: id.to_string(),
            agent_id: "agent-test".to_string(),
            scope: String::new(),
            name: String::new(),
            credential: credential.to_string(),
            refresh_credential: String::new(),
            enabled,
            last_error: None,
            quota_limit: None,
            quota_used: None,
            quota_reset_at: None,
            expires_at: None,
            weight: None,
            ..AccountRuntime::default()
        }
    }

    #[test]
    fn classify_429_plain_is_rate_limit() {
        let body = json!({ "error": { "message": "rate limited, slow down" } });
        assert_eq!(
            classify_failure(429, &HeaderMap::new(), &body),
            FailureClass::RateLimit
        );
    }

    #[test]
    fn classify_429_quota_markers_are_quota() {
        for marker in ["quota exhausted", "insufficient balance", "额度已用尽", "余额不足"] {
            let body = json!({ "message": marker });
            assert_eq!(
                classify_failure(429, &HeaderMap::new(), &body),
                FailureClass::Quota,
                "marker `{marker}` 应判配额耗尽"
            );
        }
    }

    #[test]
    fn classify_auth_transient_fatal() {
        let body = json!({});
        assert_eq!(
            classify_failure(401, &HeaderMap::new(), &body),
            FailureClass::Unauthorized
        );
        assert_eq!(
            classify_failure(403, &HeaderMap::new(), &body),
            FailureClass::Unauthorized
        );
        assert_eq!(
            classify_failure(502, &HeaderMap::new(), &body),
            FailureClass::Transient
        );
        assert_eq!(
            classify_failure(503, &HeaderMap::new(), &body),
            FailureClass::Transient
        );
        assert_eq!(
            classify_failure(400, &HeaderMap::new(), &body),
            FailureClass::FatalRequest
        );
        assert_eq!(
            classify_failure(404, &HeaderMap::new(), &body),
            FailureClass::FatalRequest
        );
        assert_eq!(
            classify_failure(422, &HeaderMap::new(), &body),
            FailureClass::FatalRequest
        );
    }

    #[test]
    fn retry_after_from_header() {
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", "12".parse().unwrap());
        assert_eq!(parse_retry_after(&headers, &json!({})), Some(12));
    }

    #[test]
    fn retry_after_from_body_fields() {
        let body = json!({ "retryDelay": 30 });
        assert_eq!(parse_retry_after(&HeaderMap::new(), &body), Some(30));
        let body = json!({ "retry_after_secs": 5 });
        assert_eq!(parse_retry_after(&HeaderMap::new(), &body), Some(5));
        assert_eq!(
            parse_retry_after(&HeaderMap::new(), &json!({})),
            None
        );
    }

    #[test]
    fn classify_quota_on_403_and_400_but_auth_stays_unauthorized() {
        let quota = json!({ "error": { "message": "Quota exceeded: insufficient balance" } });
        assert_eq!(classify_failure(403, &HeaderMap::new(), &quota), FailureClass::Quota);
        assert_eq!(classify_failure(400, &HeaderMap::new(), &quota), FailureClass::Quota);
        assert_eq!(classify_failure(402, &HeaderMap::new(), &json!({})), FailureClass::Quota);
        // 403 权限不足不能被当成额度耗尽。
        let perms = json!({ "error": { "message": "insufficient permissions" } });
        assert_eq!(
            classify_failure(403, &HeaderMap::new(), &perms),
            FailureClass::Unauthorized
        );
        assert_eq!(
            classify_failure(400, &HeaderMap::new(), &perms),
            FailureClass::FatalRequest
        );
    }

    #[test]
    fn classify_403_account_inactive_and_suspended() {
        // `error.code == account_inactive`（OpenAI 形状）。
        let inactive = json!({
            "error": {
                "code": "account_inactive",
                "message": "account is not active",
                "param": null,
                "type": "permission_error"
            }
        });
        assert_eq!(
            classify_failure(403, &HeaderMap::new(), &inactive),
            FailureClass::AccountInactive
        );
        // 上游原话只剩一句 `account is not active`（允许 vendor 前缀与句号）。
        let said = json!({ "error": { "message": "Anthropic: account is not active." } });
        assert_eq!(
            classify_failure(403, &HeaderMap::new(), &said),
            FailureClass::AccountInactive
        );
        // 顶层 `code` 也认；大小写不敏感。
        let top = json!({ "code": "ACCOUNT_INACTIVE", "message": "blocked" });
        assert_eq!(
            classify_failure(403, &HeaderMap::new(), &top),
            FailureClass::AccountInactive
        );
        // 已知封禁措辞：Kiro / AutoClaw / xAI。
        let kiro = json!({
            "message": "Your User ID (abc) temporarily is suspended. We detected unusual user activity",
            "reason": "TEMPORARILY_SUSPENDED"
        });
        assert_eq!(
            classify_failure(403, &HeaderMap::new(), &kiro),
            FailureClass::AccountInactive
        );
        let autoclaw = json!({ "code": 410004, "message": "The account has been banned" });
        assert_eq!(
            classify_failure(403, &HeaderMap::new(), &autoclaw),
            FailureClass::AccountInactive
        );
        let xai = json!({ "error": { "message": "team-blocked:suspended" } });
        assert_eq!(
            classify_failure(403, &HeaderMap::new(), &xai),
            FailureClass::AccountInactive
        );
        // 只认 403：其它状态码不能误归为账号停用。
        assert_eq!(
            classify_failure(400, &HeaderMap::new(), &inactive),
            FailureClass::FatalRequest
        );
        assert_eq!(
            classify_failure(401, &HeaderMap::new(), &inactive),
            FailureClass::Unauthorized
        );
        // 带 billing 说明的 not active 属额度口径，不是账号停用。
        let billing =
            json!({ "error": { "message": "Your account is not active, please check your billing details" } });
        assert_eq!(
            classify_failure(403, &HeaderMap::new(), &billing),
            FailureClass::Quota
        );
    }

    #[test]
    fn inactive_failure_maps_to_suspended_code() {
        let fail = AttemptFailure {
            class: FailureClass::AccountInactive,
            status: 403,
            message: "account is not active".into(),
            retry_after: None,
        };
        let error = fail_to_source_error(&fail, false);
        assert_eq!(error.code, "upstream_account_suspended");
        assert_eq!(error.status, StatusCode::BAD_GATEWAY);
    }

    #[test]
    fn anthropic_urls_do_not_duplicate_v1() {
        assert_eq!(
            anthropic_messages_url("https://api.anthropic.com"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            anthropic_messages_url("https://api.anthropic.com/v1/"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            anthropic_models_url("https://api.anthropic.com/v1"),
            "https://api.anthropic.com/v1/models"
        );
    }

    #[test]
    fn pick_candidates_quota_and_renewal_aware() {
        let now = 10_000;
        let mut healthy = account("healthy", true, "tok-h");
        healthy.quota_limit = Some(100.0);
        healthy.quota_used = Some(10.0); // 90% 剩余
        let mut low = account("low", true, "tok-l");
        low.quota_limit = Some(100.0);
        low.quota_used = Some(90.0); // 10% 剩余
        let mut expired = account("expired", true, "tok-e");
        expired.expires_at = Some(now - 1);
        let mut exhausted = account("exhausted", true, "tok-x");
        exhausted.quota_limit = Some(100.0);
        exhausted.quota_used = Some(100.0);
        exhausted.quota_reset_at = Some(now + 5_000);
        let accounts = vec![low.clone(), healthy, expired, exhausted.clone()];
        let picked = pick_candidates_at("src-q", &accounts, &HashMap::new(), None, &HashMap::new(), now);
        let ids: Vec<&str> = picked.iter().map(|p| p.account_id.as_str()).collect();
        assert_eq!(ids, vec!["healthy", "low"], "过期 / 耗尽账号不进入正常候选，按剩余额度比例排序");

        // 续期已到：已用按 0 计算，exhausted 重新可用。
        let mut renewed = exhausted;
        renewed.quota_reset_at = Some(now - 1);
        let picked2 = pick_candidates_at("src-q", &[renewed], &HashMap::new(), None, &HashMap::new(), now);
        assert_eq!(picked2.len(), 1);
        assert_eq!(picked2[0].account_id, "exhausted");
        assert_eq!(picked2[0].reason, "lru");

        // 全部耗尽且未续期：兜底最早续期的账号。
        let mut e1 = account("e1", true, "tok-1");
        e1.quota_limit = Some(10.0);
        e1.quota_used = Some(10.0);
        e1.quota_reset_at = Some(now + 9_000);
        let mut e2 = account("e2", true, "tok-2");
        e2.quota_limit = Some(10.0);
        e2.quota_used = Some(10.0);
        e2.quota_reset_at = Some(now + 3_000);
        let picked3 = pick_candidates_at("src-q", &[e1, e2], &HashMap::new(), None, &HashMap::new(), now);
        assert_eq!(picked3.len(), 1);
        assert_eq!(picked3[0].account_id, "e2");
        assert_eq!(picked3[0].reason, "quota-exhausted");
    }

    #[test]
    fn pick_candidates_configurable_routing_strategies() {
        super::super::routing::clear_runtime_state();
        let now = 10_000_000;
        let mut a = account("a", true, "tok-a");
        a.quota_limit = Some(100.0);
        a.quota_used = Some(90.0);
        a.quota_reset_at = Some(now + 3_600_000); // 10/h
        let mut b = account("b", true, "tok-b");
        b.quota_limit = Some(100.0);
        b.quota_used = Some(10.0);
        b.quota_reset_at = Some(now + 3_600_000); // 90/h
        let mut c = account("c", true, "tok-c");
        c.quota_limit = Some(100.0);
        c.quota_used = Some(50.0);
        c.quota_reset_at = Some(now + 3_600_000); // 50/h
        let accounts = vec![a.clone(), b.clone(), c.clone()];
        let ids = |picked: Vec<Picked>| picked.into_iter().map(|p| p.account_id).collect::<Vec<_>>();

        let order = pick_candidates_with_strategy("src-s", &accounts, &HashMap::new(), None, &HashMap::new(), Some("order"), now);
        assert_eq!(ids(order), vec!["a", "b", "c"]);
        // 1s 时间片 -> offset 1 -> 账号 b 首选。
        assert_eq!(
            pick_candidates_with_strategy("src-s", &accounts, &HashMap::new(), None, &HashMap::new(), Some("rotate"), 1_000)[0].account_id,
            "b"
        );
        let pace = pick_candidates_with_strategy("src-s", &accounts, &HashMap::new(), None, &HashMap::new(), Some("pace"), now);
        assert_eq!(ids(pace), vec!["b", "c", "a"], "pace 按剩余额度/重置小时降序");
        // usage：a 用过一次后 e 排在最后。
        super::super::routing::record_use("up|src-s", "a");
        let usage = pick_candidates_with_strategy("src-s", &accounts, &HashMap::new(), None, &HashMap::new(), Some("usage"), now);
        assert_eq!(ids(usage), vec!["b", "c", "a"]);
        // fast：a 有最快样本后排第一。
        super::super::routing::record_latency("up|src-s", "a", 30);
        super::super::routing::record_latency("up|src-s", "b", 400);
        let fast = pick_candidates_with_strategy("src-s", &accounts, &HashMap::new(), None, &HashMap::new(), Some("fast"), now);
        assert_eq!(fast[0].account_id, "a");
        // weight：a 权重 3、b/c 权重 1，4 秒里 3 秒首选 a。
        let mut wa = a.clone();
        wa.weight = Some(3);
        let weighted = vec![wa, b.clone(), c.clone()];
        let mut a_first = 0;
        for second in 0..4 {
            if pick_candidates_with_strategy(
                "src-s",
                &weighted,
                &HashMap::new(),
                None,
                &HashMap::new(),
                Some("weight"),
                now + second * 1_000,
            )[0]
                .account_id
                == "a"
            {
                a_first += 1;
            }
        }
        assert_eq!(a_first, 3);
        // drain：选中 a 后粘住，即使列表顺序变为 c,a,b 仍先 a；forget 后按新顺序选 c。
        super::super::routing::clear_runtime_state();
        let picked = pick_candidates_with_strategy("src-d", &accounts, &HashMap::new(), None, &HashMap::new(), Some("drain"), now);
        assert_eq!(picked[0].account_id, "a");
        let reordered = vec![c.clone(), a.clone(), b.clone()];
        assert_eq!(
            pick_candidates_with_strategy("src-d", &reordered, &HashMap::new(), None, &HashMap::new(), Some("drain"), now)[0].account_id,
            "a"
        );
        super::super::routing::forget_drain("up|src-d", "a");
        assert_eq!(
            pick_candidates_with_strategy("src-d", &reordered, &HashMap::new(), None, &HashMap::new(), Some("drain"), now)[0].account_id,
            "c"
        );
        super::super::routing::clear_runtime_state();
    }

    #[test]
    fn pick_candidates_sticky_first_and_skip_resting() {
        let accounts = vec![
            account("a", true, "tok-a"),
            account("b", true, "tok-b"),
            account("c", true, "tok-c"),
            account("disabled", false, "tok-d"),
        ];
        let mut resting = HashMap::new();
        resting.insert("b".to_string(), config::now_ms() + 60_000);

        let picked = pick_candidates("src-t", &accounts, &resting, Some("c"), &HashMap::new());
        let ids: Vec<&str> = picked.iter().map(|p| p.account_id.as_str()).collect();
        assert_eq!(ids, vec!["c", "a"], "粘性账号 c 排第一，冷却中的 b 跳过");
        assert_eq!(picked[0].reason, "sticky");
        assert_eq!(picked[1].reason, "lru");
    }

    #[test]
    fn pick_candidates_lru_prefers_least_recently_used() {
        let accounts = vec![
            account("a", true, "tok-a"),
            account("b", true, "tok-b"),
            account("c", true, "tok-c"),
        ];
        // 从未用过 → 账号列表顺序；用过的排到后面，按 last_used 升序（最久未用先）。
        let mut last_used = HashMap::new();
        last_used.insert(last_used_key("src-lru", "a"), 1_000);
        last_used.insert(last_used_key("src-lru", "b"), 3_000);
        let picked = pick_candidates("src-lru", &accounts, &HashMap::new(), None, &last_used);
        let ids: Vec<&str> = picked.iter().map(|p| p.account_id.as_str()).collect();
        assert_eq!(ids, vec!["c", "a", "b"], "未用过的 c 最旧；a 比 b 更久未用");
    }

    #[test]
    fn pick_candidates_all_resting_falls_back_to_earliest_resting_one() {
        let now = config::now_ms();
        let accounts = vec![
            account("a", true, "tok-a"),
            account("b", true, "tok-b"),
            account("disabled", false, ""),
        ];
        let mut resting = HashMap::new();
        resting.insert("a".to_string(), now + 600_000);
        resting.insert("b".to_string(), now + 60_000);
        // 全在冷却 → 取 rest 最早解冻的一个（b），reason = resting-only。
        let picked = pick_candidates("src-r", &accounts, &resting, Some("a"), &HashMap::new());
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].account_id, "b");
        assert_eq!(picked[0].reason, "resting-only");

        // 没有任何可用账号（停用 / 无 credential）→ 空（→ 503 upstream_no_account）。
        let none_usable = vec![account("disabled", false, "tok-x")];
        assert!(pick_candidates("src-r", &none_usable, &resting, None, &HashMap::new()).is_empty());
        // 账号可用但不在冷却 → 正常返回，不触发 resting-only 兜底。
        let normal = pick_candidates("src-r", &[account("c", true, "tok-c")], &resting, None, &HashMap::new());
        assert_eq!(normal.len(), 1);
        assert_eq!(normal[0].reason, "lru");
    }

    #[tokio::test]
    async fn translate_relay_gemini_stream_carries_tool_calls_and_usage_tail() {
        let chunks: Vec<Result<Bytes, reqwest::Error>> = vec![
            Ok(Bytes::from(
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"想\",\"thought\":true},{\"text\":\"答\"}]}}]}\n\n",
            )),
            Ok(Bytes::from(
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"functionCall\":{\"name\":\"f\",\"args\":{\"k\":1}}}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":4,\"candidatesTokenCount\":6}}\n\n",
            )),
            Ok(Bytes::from("data: [DONE]\n\n")),
        ];
        let inner = Box::pin(futures_util::stream::iter(chunks));
        let tail = Arc::new(Mutex::new(String::new()));
        let bill = Arc::new(Mutex::new(None::<Box<dyn FnOnce() + Send>>));
        let frames: Vec<String> =
            translate_relay(inner, tail.clone(), bill, RelayProtocol::Gemini, "chatcmpl-gem")
                .map(|item| String::from_utf8_lossy(&item.expect("帧不应出错")).to_string())
                .collect()
                .await;
        let combined = frames.join("");
        assert!(combined.contains("\"reasoning_content\":\"想\""));
        assert!(combined.contains("\"content\":\"答\""));
        assert!(combined.contains("\"name\":\"f\""));
        assert!(combined.contains("\"arguments\":\"{\\\"k\\\":1}\""));
        assert!(combined.contains("\"finish_reason\":\"stop\""));
        assert!(combined.ends_with("data: [DONE]\n\n"));
        // 尾部缓冲记录的是转换后的帧 ⇒ 解析器能拿到 Gemini 的 usageMetadata 用量。
        let tail_text = tail.lock().unwrap().clone();
        let parsed = crate::unified::usage_breakdown_from_sse_tail(&tail_text)
            .expect("转换后的 tail 应能解析 usage");
        assert_eq!((parsed.prompt, parsed.completion), (4, 6));
    }

    #[test]
    fn parse_models_strips_prefix_and_dedups() {
        let value = json!({
            "data": [
                { "id": "models/gemini-2.0-flash" },
                { "id": "gpt-4o" },
                { "id": "gpt-4o" },
            ]
        });
        assert_eq!(parse_models(&value), vec!["gemini-2.0-flash", "gpt-4o"]);

        let gemini = json!({ "models": [{ "name": "models/embedding-001" }] });
        assert_eq!(parse_models(&gemini), vec!["embedding-001"]);
    }

    #[test]
    fn sticky_bind_and_lookup_expiry() {
        let now = 1_700_000_000_000;
        sticky_bind("src-test", "session-1", "acc-1", 10_000, now);
        assert_eq!(
            sticky_lookup("src-test", Some("session-1"), now + 5_000),
            Some("acc-1".to_string())
        );
        assert_eq!(
            sticky_lookup("src-test", Some("session-1"), now + 15_000),
            None,
            "过期后不得命中"
        );
        assert_eq!(sticky_lookup("src-test", None, now), None);
    }

    // ─────────── OAuth 账号 per-agent 注入（codex / copilot / grokbuild） ───────────

    fn jwt_token_with_claims(claims: Value) -> String {
        use base64::Engine as _;
        let encode = |value: &Value| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(serde_json::to_vec(value).unwrap())
        };
        format!(
            "{}.{}.sig",
            encode(&json!({"alg": "none", "typ": "JWT"})),
            encode(&claims)
        )
    }

    fn oauth_adapter(base: Option<&str>, protocol: &str) -> UpstreamAdapter {
        UpstreamAdapter {
            protocol: protocol.to_string(),
            base_url: base.map(str::to_string),
            auth_header: "Authorization".into(),
            auth_scheme: Some("Bearer".into()),
            models: Vec::new(),
        }
    }

    /// 临时隔离 state（keys / usage / budget 都落临时目录，不碰真实 store）。
    fn oauth_test_state(tag: &str) -> (UnifiedGatewayState, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-upstream-oauth-{tag}-{}",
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

    fn oauth_test_actor(dir: &std::path::Path, name: &str) -> KeyActor {
        let usage = Arc::new(crate::key_usage::KeyUsageStore::new(
            dir.join(format!("actor-{name}.json")),
        ));
        KeyActor::new(
            "key-oauth-test",
            crate::apikey::KeyPolicy::default(),
            usage,
            "unified",
        )
    }

    async fn read_http_request(socket: &mut tokio::net::TcpStream) -> String {
        use tokio::io::AsyncReadExt;
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = socket.read(&mut chunk).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            let Some(head_end) = buf.windows(4).position(|window| window == b"\r\n\r\n") else {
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
        String::from_utf8_lossy(&buf).to_string()
    }

    /// 本地 mock：依次处理 `expected` 个连接；`responder(index, request)` 给出响应体。
    async fn spawn_mock<F>(
        expected: usize,
        responder: F,
    ) -> (
        std::net::SocketAddr,
        tokio::task::JoinHandle<Vec<String>>,
    )
    where
        F: Fn(usize, &str) -> (&'static str, &'static str, String) + Send + Sync + 'static,
    {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let responder = Arc::new(responder);
        let handle = tokio::spawn(async move {
            let mut requests = Vec::new();
            for index in 0..expected {
                let (mut socket, _) = listener.accept().await.unwrap();
                let request = read_http_request(&mut socket).await;
                let (status, content_type, body) = responder(index, &request);
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.flush().await;
                requests.push(request);
            }
            requests
        });
        (addr, handle)
    }

    async fn response_json(response: Response) -> Value {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    fn lower(request: &str) -> String {
        request.to_ascii_lowercase()
    }

    #[test]
    fn codex_account_id_parses_jwt_claim_and_omits_when_missing() {
        let with_nested = jwt_token_with_claims(json!({
            "email": "dev@example.com",
            "https://api.openai.com/auth": {
                "chatgpt_account_id": "acct-1",
                "chatgpt_plan_type": "plus"
            }
        }));
        assert_eq!(codex_chatgpt_account_id(&with_nested).as_deref(), Some("acct-1"));

        let with_top_level = jwt_token_with_claims(json!({"chatgpt_account_id": "acct-top"}));
        assert_eq!(codex_chatgpt_account_id(&with_top_level).as_deref(), Some("acct-top"));

        // 空串 / 缺 claim / 非 JWT 都返回 None，不伪造。
        let empty_claim = jwt_token_with_claims(json!({
            "https://api.openai.com/auth": {"chatgpt_account_id": "  "}
        }));
        assert_eq!(codex_chatgpt_account_id(&empty_claim), None);
        let no_claim = jwt_token_with_claims(json!({"sub": "user-1"}));
        assert_eq!(codex_chatgpt_account_id(&no_claim), None);
        assert_eq!(codex_chatgpt_account_id("opaque-access-token"), None);

        // 头注入：有 claim ⇒ Bearer + chatgpt-account-id；无 claim ⇒ 省略该头。
        let adapter = oauth_adapter(Some("https://chatgpt.com/backend-api/codex"), "openai");
        let mut headers = HashMap::new();
        apply_codex_credential(&adapter, &mut headers, &with_nested);
        assert_eq!(
            headers.get("Authorization").map(String::as_str),
            Some(format!("Bearer {with_nested}").as_str())
        );
        assert_eq!(headers.get("chatgpt-account-id").map(String::as_str), Some("acct-1"));

        let mut headers = HashMap::new();
        apply_codex_credential(&adapter, &mut headers, &no_claim);
        assert_eq!(
            headers.get("Authorization").map(String::as_str),
            Some(format!("Bearer {no_claim}").as_str())
        );
        assert!(!headers.contains_key("chatgpt-account-id"));
    }

    #[test]
    fn codex_plan_targets_responses_path_and_converts_chat_and_messages() {
        let adapter = oauth_adapter(Some("https://chatgpt.com/backend-api/codex"), "openai");
        assert_eq!(
            codex_responses_url("https://chatgpt.com/backend-api/codex/"),
            "https://chatgpt.com/backend-api/codex/responses"
        );
        assert_eq!(
            codex_responses_url("https://chatgpt.com/backend-api/codex/responses"),
            "https://chatgpt.com/backend-api/codex/responses",
            "base 已带 /responses 时不重复拼"
        );

        // Chat 入站：走 responses_bridge::chat_to_responses_request。
        let chat_body = json!({
            "model": "gpt-5-codex",
            "messages": [
                {"role": "system", "content": "be nice"},
                {"role": "user", "content": "hello"}
            ],
            "max_tokens": 64,
            "stream": true
        });
        let planned = plan_codex_responses(&adapter, InboundProtocol::Chat, "gpt-5-codex", &chat_body, true)
            .expect("codex plan");
        assert_eq!(planned.url, "https://chatgpt.com/backend-api/codex/responses");
        assert!(planned.responses);
        assert_eq!(planned.headers.get("Accept").map(String::as_str), Some("text/event-stream"));
        assert_eq!(planned.body["model"], "gpt-5-codex");
        assert_eq!(planned.body["stream"], true);
        assert_eq!(planned.body["max_output_tokens"], 64);
        assert!(planned.body["input"].is_array(), "chat 请求必须转成 Responses input");
        assert!(planned.body.get("messages").is_none());

        // Messages 入站：先转 chat 再转 Responses。
        let messages_body = json!({
            "model": "gpt-5-codex",
            "max_tokens": 32,
            "messages": [{"role": "user", "content": [{"type": "text", "text": "hi"}]}]
        });
        let planned = plan_codex_responses(&adapter, InboundProtocol::Messages, "gpt-5-codex", &messages_body, false)
            .expect("codex plan messages");
        assert_eq!(planned.url, "https://chatgpt.com/backend-api/codex/responses");
        assert_eq!(planned.body["model"], "gpt-5-codex");
        assert!(planned.body["input"].is_array());

        // Responses 入站：原样透传（仅替换 model）。
        let responses_body = json!({
            "model": "alias",
            "input": [{"role": "user", "content": "hi"}],
            "stream": false
        });
        let planned = plan_codex_responses(&adapter, InboundProtocol::Responses, "gpt-5-codex", &responses_body, false)
            .expect("codex plan responses");
        assert_eq!(planned.url, "https://chatgpt.com/backend-api/codex/responses");
        assert_eq!(planned.body["model"], "gpt-5-codex");
        assert_eq!(planned.body["input"][0]["content"], "hi");

        // 回包形状映射。
        assert_eq!(responses_reply_shape(InboundProtocol::Responses), ReplyShape::NativePassthrough);
        assert_eq!(responses_reply_shape(InboundProtocol::Chat), ReplyShape::ChatFromResponses);
        assert_eq!(responses_reply_shape(InboundProtocol::Messages), ReplyShape::AnthropicFromResponses);
    }

    #[test]
    fn responses_json_from_text_reads_json_and_sse_completed_event() {
        let plain = json!({"id": "resp_1", "output": []});
        assert_eq!(
            responses_json_from_text(&plain.to_string(), Some("application/json")),
            plain
        );
        let sse = concat!(
            "event: response.output_text.delta\n",
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hi\"}\n\n",
            "event: response.completed\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_9\",\"status\":\"completed\",\"output\":[{\"type\":\"message\",\"content\":[{\"type\":\"output_text\",\"text\":\"pong\"}]}],\"usage\":{\"input_tokens\":2,\"output_tokens\":1}}}\n\n"
        );
        let parsed = responses_json_from_text(sse, Some("text/event-stream"));
        assert_eq!(parsed["id"], "resp_9");
        assert_eq!(parsed["output"][0]["content"][0]["text"], "pong");
    }

    #[tokio::test]
    async fn codex_try_account_injects_headers_converts_chat_and_messages_replies() {
        let responses_json = r#"{"id":"resp_1","model":"gpt-5-codex","status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"pong"}]}],"usage":{"input_tokens":3,"output_tokens":2,"total_tokens":5}}"#;
        let (addr, handle) = spawn_mock(2, move |_, _| ("200 OK", "application/json", responses_json.to_string())).await;
        let adapter = oauth_adapter(Some(&format!("http://{addr}")), "openai");
        let (state, dir) = oauth_test_state("codex-e2e");
        let actor = oauth_test_actor(&dir, "codex");
        let credential = jwt_token_with_claims(json!({
            "https://api.openai.com/auth": {"chatgpt_account_id": "acct-e2e"}
        }));
        let account = AccountRuntime {
            id: "codex-acct-1".into(),
            agent_id: "codex".into(),
            credential: credential.clone(),
            credential_kind: Some("oauth".into()),
            secret_kind: Some("codex-oauth".into()),
            enabled: true,
            ..AccountRuntime::default()
        };
        let client = reqwest::Client::new();

        // 1) Chat 入站 → Responses 上游 → chat.completion。
        let chat_body = json!({
            "model": "gpt-5-codex",
            "messages": [{"role": "user", "content": "ping"}]
        });
        let response = match try_account(
            &state,
            &adapter,
            &account,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            &chat_body,
            false,
            "gpt-5-codex",
            &actor,
            &client,
            None,
        )
        .await
        {
            Ok(response) => response,
            Err(_) => panic!("codex chat try_account 应成功"),
        };
        let body = response_json(response).await;
        assert_eq!(body["object"], "chat.completion");
        assert_eq!(body["choices"][0]["message"]["content"], "pong");
        assert_eq!(body["usage"]["prompt_tokens"], 3);

        // 2) Messages 入站 → Responses 上游 → Anthropic message。
        let messages_body = json!({
            "model": "gpt-5-codex",
            "max_tokens": 32,
            "messages": [{"role": "user", "content": "ping"}]
        });
        let response = match try_account(
            &state,
            &adapter,
            &account,
            InboundProtocol::Messages,
            &HeaderMap::new(),
            &messages_body,
            false,
            "gpt-5-codex",
            &actor,
            &client,
            None,
        )
        .await
        {
            Ok(response) => response,
            Err(_) => panic!("codex messages try_account 应成功"),
        };
        let body = response_json(response).await;
        assert_eq!(body["type"], "message");
        assert_eq!(body["content"][0]["text"], "pong");

        let requests = handle.await.unwrap();
        for request in &requests {
            assert!(
                request.starts_with("POST /responses HTTP/1.1"),
                "codex 上游路径必须是 /responses：{request}"
            );
            let lower = lower(request);
            assert!(
                lower.contains(&format!("authorization: bearer {}", credential.to_ascii_lowercase())),
                "必须带 Bearer access token：{request}"
            );
            assert!(lower.contains("chatgpt-account-id: acct-e2e"), "必须带 chatgpt-account-id：{request}");
            let body_text = request.split("\r\n\r\n").nth(1).unwrap_or("");
            let body: Value = serde_json::from_str(body_text).unwrap_or(Value::Null);
            assert_eq!(body["model"], "gpt-5-codex");
            assert!(body["input"].is_array(), "上游请求体应为 Responses 形状：{body_text}");
            assert!(body.get("messages").is_none());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn codex_try_account_streams_responses_sse_back_as_chat_chunks() {
        let sse = concat!(
            "event: response.output_text.delta\n",
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hi\"}\n\n",
            "event: response.completed\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\",\"status\":\"completed\",\"output\":[{\"type\":\"message\",\"content\":[{\"type\":\"output_text\",\"text\":\"hi\"}]}],\"usage\":{\"input_tokens\":4,\"output_tokens\":1,\"total_tokens\":5}}}\n\n"
        );
        let (addr, handle) = spawn_mock(1, move |_, _| ("200 OK", "text/event-stream", sse.to_string())).await;
        let adapter = oauth_adapter(Some(&format!("http://{addr}")), "openai");
        let (state, dir) = oauth_test_state("codex-stream");
        let actor = oauth_test_actor(&dir, "codex-stream");
        // 无 chatgpt_account_id claim 的 token：只带 Bearer，不伪造 account 头。
        let credential = "opaque-codex-access-token";
        let account = AccountRuntime {
            id: "codex-acct-2".into(),
            agent_id: "codex".into(),
            credential: credential.into(),
            credential_kind: Some("oauth".into()),
            enabled: true,
            ..AccountRuntime::default()
        };
        let client = reqwest::Client::new();
        let chat_body = json!({
            "model": "gpt-5-codex",
            "stream": true,
            "messages": [{"role": "user", "content": "ping"}]
        });
        let response = match try_account(
            &state,
            &adapter,
            &account,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            &chat_body,
            true,
            "gpt-5-codex",
            &actor,
            &client,
            None,
        )
        .await
        {
            Ok(response) => response,
            Err(_) => panic!("codex stream try_account 应成功"),
        };
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&bytes).to_string();
        assert!(text.contains("\"content\":\"hi\""), "应为 chat chunk SSE：{text}");
        assert!(text.ends_with("data: [DONE]\n\n"), "chat SSE 应以 [DONE] 收尾：{text}");

        let requests = handle.await.unwrap();
        let lower = lower(&requests[0]);
        assert!(requests[0].starts_with("POST /responses HTTP/1.1"));
        assert!(lower.contains("authorization: bearer opaque-codex-access-token"));
        assert!(
            !lower.contains("chatgpt-account-id"),
            "解析不到 account id 时必须省略该头：{}",
            requests[0]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn copilot_token_parse_url_and_chat_path() {
        let now = 1_700_000_000_000;
        let parsed = parse_copilot_token(&json!({"token": "tid=abc", "expires_at": 1_700_003_600}), now)
            .expect("token");
        assert_eq!(parsed.token, "tid=abc");
        assert_eq!(parsed.expires_at_ms, 1_700_003_600_000);
        let fallback = parse_copilot_token(&json!({"token": "t2"}), now).expect("token");
        assert_eq!(fallback.expires_at_ms, now + COPILOT_TOKEN_FALLBACK_TTL_MS);
        assert!(parse_copilot_token(&json!({"token": " "}), now).is_none());
        assert!(parse_copilot_token(&json!({}), now).is_none());

        assert_eq!(copilot_token_url_for_envelope(None), COPILOT_TOKEN_URL);
        assert_eq!(
            copilot_token_url_for_envelope(Some(r#"{"domain":"github.com"}"#)),
            COPILOT_TOKEN_URL
        );
        assert_eq!(
            copilot_token_url_for_envelope(Some(r#"{"domain":"https://GHE.Example.com/"}"#)),
            "https://ghe.example.com/api/v3/copilot_internal/v2/token"
        );
        assert_eq!(
            copilot_chat_url("https://api.githubcopilot.com"),
            "https://api.githubcopilot.com/chat/completions"
        );
        assert_eq!(
            copilot_chat_url("https://api.githubcopilot.com/v1"),
            "https://api.githubcopilot.com/chat/completions"
        );
    }

    struct CopilotUrlGuard {
        _serial: std::sync::MutexGuard<'static, ()>,
    }

    impl Drop for CopilotUrlGuard {
        fn drop(&mut self) {
            *copilot_test_url_slot()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
            lock_copilot_cache(copilot_token_cache()).clear();
        }
    }

    /// 持互斥锁设置 Copilot token 交换端点覆盖槽（RAII：drop 时清槽 + 清缓存）。
    fn override_copilot_token_url(url: &str) -> CopilotUrlGuard {
        static SERIAL: OnceLock<Mutex<()>> = OnceLock::new();
        let serial = SERIAL
            .get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        lock_copilot_cache(copilot_token_cache()).clear();
        *copilot_test_url_slot()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(url.to_string());
        CopilotUrlGuard { _serial: serial }
    }

    #[tokio::test]
    async fn copilot_try_account_exchanges_token_injects_bearer_and_caches() {
        let now_secs = config::now_ms() / 1000;
        let expires_at = now_secs + 3600;
        let chat_reply = r#"{"id":"chatcmpl-1","object":"chat.completion","choices":[{"index":0,"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}],"usage":{"prompt_tokens":1,"completion_tokens":1,"total_tokens":2}}"#;
        let (addr, handle) = spawn_mock(3, move |index, request| {
            if index == 0 {
                assert!(
                    request.starts_with("GET /copilot_internal/v2/token HTTP/1.1"),
                    "首个请求应是 token 交换：{request}"
                );
                assert!(
                    lower(request).contains("authorization: token gho-e2e"),
                    "交换请求必须带 GitHub token：{request}"
                );
                assert!(
                    lower(request).contains("editor-version: vscode/1.110.1")
                        && lower(request).contains("editor-plugin-version: copilot-chat/0.38.2")
                        && lower(request).contains("user-agent: githubcopilotchat/0.38.2"),
                    "token 交换应带 Copilot 官方客户端头：{request}"
                );
                return (
                    "200 OK",
                    "application/json",
                    format!(r#"{{"token":"copilot-tok-1","expires_at":{expires_at}}}"#),
                );
            }
            assert!(
                request.starts_with("POST /chat/completions HTTP/1.1"),
                "copilot 上游路径应为 /chat/completions（无 /v1）：{request}"
            );
            assert!(
                lower(request).contains("authorization: bearer copilot-tok-1"),
                "出站必须使用交换得到的 Copilot token：{request}"
            );
            let request_lower = lower(request);
            for expected in [
                "editor-version: vscode/1.110.1",
                "editor-plugin-version: copilot-chat/0.38.2",
                "copilot-integration-id: vscode-chat",
                "user-agent: githubcopilotchat/0.38.2",
                "x-github-api-version: 2025-10-01",
                "openai-intent: conversation-agent",
                "x-initiator: user",
                "x-interaction-type: conversation-agent",
                "x-vscode-user-agent-library-version: electron-fetch",
                "x-request-id:",
                "x-agent-task-id:",
            ] {
                assert!(
                    request_lower.contains(expected),
                    "Copilot chat 请求缺身份头 `{expected}`：{request}"
                );
            }
            let request_id = request_lower
                .lines()
                .find_map(|line| line.strip_prefix("x-request-id:").map(str::trim))
                .unwrap_or("");
            let agent_task_id = request_lower
                .lines()
                .find_map(|line| line.strip_prefix("x-agent-task-id:").map(str::trim))
                .unwrap_or("");
            assert!(!request_id.is_empty() && request_id == agent_task_id, "请求 id 与任务 id 应一致：{request}");
            assert!(
                !lower(request).contains("gho-e2e"),
                "不得把 GitHub token 发到上游：{request}"
            );
            ("200 OK", "application/json", chat_reply.to_string())
        })
        .await;
        let _guard = override_copilot_token_url(&format!(
            "http://{addr}/copilot_internal/v2/token"
        ));
        let adapter = oauth_adapter(Some(&format!("http://{addr}")), "openai");
        let (state, dir) = oauth_test_state("copilot-e2e");
        let actor = oauth_test_actor(&dir, "copilot");
        let account = AccountRuntime {
            id: "copilot-acct-1".into(),
            agent_id: "copilot".into(),
            credential: "gho-e2e".into(),
            credential_kind: Some("oauth".into()),
            secret_kind: Some("copilot-oauth".into()),
            enabled: true,
            ..AccountRuntime::default()
        };
        let client = reqwest::Client::new();
        let chat_body = json!({
            "model": "gpt-4o",
            "messages": [{"role": "user", "content": "ping"}]
        });

        // 两次请求：第一次触发交换；第二次命中缓存（mock 第 2/3 个连接都必须是上游 chat）。
        for _ in 0..2 {
            let response = match try_account(
                &state,
                &adapter,
                &account,
                InboundProtocol::Chat,
                &HeaderMap::new(),
                &chat_body,
                false,
                "gpt-4o",
                &actor,
                &client,
                None,
            )
            .await
            {
                Ok(response) => response,
                Err(_) => panic!("copilot try_account 应成功"),
            };
            let body = response_json(response).await;
            assert_eq!(body["choices"][0]["message"]["content"], "ok");
        }
        let requests = handle.await.unwrap();
        assert_eq!(requests.len(), 3);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn copilot_exchange_failure_is_classified_and_missing_token_is_unauthorized() {
        let (addr, handle) = spawn_mock(2, |index, _| {
            if index == 0 {
                ("401 Unauthorized", "application/json", r#"{"message":"Bad credentials"}"#.to_string())
            } else {
                ("200 OK", "application/json", r#"{"expires_at":1}"#.to_string())
            }
        })
        .await;
        let _guard = override_copilot_token_url(&format!(
            "http://{addr}/copilot_internal/v2/token"
        ));
        let client = reqwest::Client::new();

        let err = match exchange_copilot_token(
            &client,
            "gho-bad",
            &format!("http://{addr}/copilot_internal/v2/token"),
        )
        .await
        {
            Ok(_) => panic!("401 应失败"),
            Err(error) => error,
        };
        assert_eq!(err.class, FailureClass::Unauthorized);

        let err = match exchange_copilot_token(
            &client,
            "gho-ok",
            &format!("http://{addr}/copilot_internal/v2/token"),
        )
        .await
        {
            Ok(_) => panic!("响应缺 token 应失败"),
            Err(error) => error,
        };
        assert_eq!(err.class, FailureClass::Unauthorized);
        assert!(err.message.contains("缺少 token"));
        let _ = handle.await.unwrap();
    }

    #[test]
    fn grokbuild_without_base_stays_config_only_and_with_override_uses_generic_bearer() {
        let meta = upstream_providers::provider("grokbuild").expect("grokbuild meta");
        assert!(meta.upstream_base.is_none(), "grokbuild 无固定 base（用户自有配置）");

        let no_base = oauth_adapter(None, "openai");
        let body = json!({"model": "grok-4", "messages": [{"role": "user", "content": "hi"}]});
        let error = match plan_upstream(&no_base, InboundProtocol::Chat, "grok-4", &body, false) {
            Ok(_) => panic!("无 base 应报 upstream_base_missing"),
            Err(error) => error,
        };
        assert_eq!(error.code, "upstream_base_missing");

        // 配置提供 base + key 时走既有通用 adapter（Bearer + openai chat 路径）。
        let with_base = oauth_adapter(Some("https://grok.example.com/v1"), "openai");
        let mut planned = plan_upstream(&with_base, InboundProtocol::Chat, "grok-4", &body, false)
            .expect("有 base 应可规划");
        assert_eq!(planned.url, "https://grok.example.com/v1/chat/completions");
        apply_credential(&with_base, &mut planned.headers, "xai-access-token");
        assert_eq!(
            planned.headers.get("Authorization").map(String::as_str),
            Some("Bearer xai-access-token")
        );
    }

    // ─────────────────────────── P4 账号池测试 ───────────────────────────

    struct EnvRestore {
        key: &'static str,
        prev: Option<String>,
    }

    impl Drop for EnvRestore {
        fn drop(&mut self) {
            match &self.prev {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }

    /// 临时隔离 home 数据目录（core 的 `HomeOverrideGuard` 为 `cfg(test) pub(crate)`，测试内直连 env）。
    fn isolate_home(dir: &std::path::Path) -> EnvRestore {
        let key = "BUDDY_SWITCH_HOME";
        let prev = std::env::var(key).ok();
        std::env::set_var(key, dir);
        EnvRestore { key, prev }
    }

    #[test]
    fn pool_client_builds_proxy_client_and_rejects_bad_proxy_url() {
        let cfg = crate::unified::config::UnifiedGatewayConfig::default();
        // 合法代理 URL 可构造账号专属客户端。
        assert!(pool_client_for(&cfg, Some("socks5h://127.0.0.1:1080"), None, None).is_ok());
        // 非法代理 URL 报错（不发网络请求）。
        assert!(pool_client_for(&cfg, Some("://not-a-proxy"), None, None).is_err());
        // 缺省回落统一上游客户端（全局代理 / 直连 / 系统代理）。
        assert!(pool_client_for(&cfg, None, None, None).is_ok());
    }

    #[test]
    fn codex_refresh_request_carries_grant_type_and_parses_token_response() {
        let request = adapters::codex::refresh_request("rt-123");
        let form = request.form.expect("刷新请求应为表单");
        assert!(form.iter().any(|(key, value)| key == "grant_type" && value == "refresh_token"));
        assert!(form.iter().any(|(key, value)| key == "refresh_token" && value == "rt-123"));

        let body = json!({
            "access_token": "new-access-1",
            "refresh_token": "new-rt-1",
            "expires_in": 3600
        });
        let tokens = adapters::codex::parse_token_response(&body).expect("刷新响应应可解析");
        assert_eq!(tokens.access_token, "new-access-1");
        assert_eq!(tokens.refresh_token.as_deref(), Some("new-rt-1"));
        assert!(tokens.expires_at.is_some());
    }

    #[tokio::test]
    async fn refresh_unsupported_agent_does_not_touch_network() {
        let account = AccountRuntime {
            id: "acc-kimi".into(),
            agent_id: "kimi".into(),
            refresh_credential: "rt-1".into(),
            ..AccountRuntime::default()
        };
        match refresh_account_credential(&account).await {
            Ok(RefreshOutcome::Unsupported) => {}
            other => panic!("非 OAuth adapter 应返回 Unsupported，实际: {other:?}"),
        }
    }

    #[test]
    fn pool_budget_cap_blocks_accounts_after_recording() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-pool-budget-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let budget = Arc::new(crate::key_budget::BudgetStore::new(dir.join("budgets.json")));

        // 记一笔 0.05 USD。
        budget.record_account_pool_usage("prov-x", "acc-1", 0.05, 10, 0);

        // window（日）封顶 0.03 → 已超出；累计封顶 0.10 → 未超。
        assert!(!budget.account_pool_within_caps("prov-x", "acc-1", Some(0.03), None));
        assert!(budget.account_pool_within_caps("prov-x", "acc-1", None, Some(0.10)));
        // 累计封顶 0.04 → 已超出。
        assert!(!budget.account_pool_within_caps("prov-x", "acc-1", None, Some(0.04)));
        // 未记账账号在封顶内。
        assert!(budget.account_pool_within_caps(
            "prov-x",
            "acc-2",
            Some(0.03),
            Some(0.10)
        ));
    }

    #[tokio::test]
    async fn relay_provider_pool_forwards_to_mock_and_records_pool_usage() {
        // 临时 home 目录隔离上游账本（离线）。
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-pool-e2e-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let _home_guard = isolate_home(&dir);

        let chat_json = r#"{"id":"chatcmpl-pool","model":"grok-4","choices":[{"index":0,"message":{"role":"assistant","content":"pong"}}],"usage":{"prompt_tokens":4,"completion_tokens":2,"total_tokens":6}}"#;
        let (addr, handle) = spawn_mock(1, move |_, _| {
            ("200 OK", "application/json", chat_json.to_string())
        })
        .await;

        // adapter_for 读 env：把 grokbuild 上游 base 覆盖到本地 mock。
        let env_key = "BUDDY_SWITCH_UPSTREAM_GROKBUILD_BASE_URL";
        let prev = std::env::var(env_key).ok();
        std::env::set_var(env_key, format!("http://{addr}"));
        let _env_guard = EnvRestore { key: env_key, prev };

        upstream_accounts::add(upstream_accounts::NewAccount {
            agent_id: "grokbuild",
            scope: "grokbuild-cn",
            name: "pool-acc-1",
            credential: "tok-pool-1",
            refresh_credential: None,
            note: None,
            weight: None,
        })
        .expect("种子账号");
        gateway_sources::invalidate_upstream_accounts();

        let (state, workdir) = oauth_test_state("pool-e2e");
        let actor = oauth_test_actor(&workdir, "pool");

        let mut pool = ProviderAccountPool::default();
        pool.agent_id = Some("grokbuild".into());
        pool.scopes = vec!["grokbuild-cn".into()];

        let rt = ProviderRuntime {
            id: "prov-x".into(),
            ..ProviderRuntime::default()
        };
        let body = Bytes::from(
            serde_json::to_vec(&json!({
                "model": "grok-4",
                "messages": [{"role": "user", "content": "ping"}]
            }))
            .unwrap(),
        );

        let response = relay_provider_pool(
            &state,
            &rt,
            &pool,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            body,
            "grok-4",
            &actor,
        )
        .await
        .expect("账号池转发应成功");

        let account_header = response
            .headers()
            .get(ACCOUNT_HEADER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        assert!(account_header.is_some(), "响应应带账号选择头");

        // 记账后：该账号在 pool 作用域下有累计用量（未超累计封顶时仍在池内）。
        assert!(state.budget.account_pool_within_caps("prov-x", account_header.as_deref().unwrap(), None, Some(1.0)));

        handle.await.expect("mock 连接完成");
    }

    #[tokio::test]
    async fn relay_provider_pool_with_no_eligible_account_returns_no_account() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-pool-empty-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let _home_guard = isolate_home(&dir);

        let (state, workdir) = oauth_test_state("pool-empty");
        let actor = oauth_test_actor(&workdir, "pool-empty");

        let mut pool = ProviderAccountPool::default();
        pool.agent_id = Some("grokbuild".into());
        // 作用域过滤后无任何账号。
        pool.scopes = vec!["no-such-scope".into()];

        let rt = ProviderRuntime {
            id: "prov-x".into(),
            ..ProviderRuntime::default()
        };
        let body = Bytes::from(
            serde_json::to_vec(&json!({
                "model": "grok-4",
                "messages": [{"role": "user", "content": "ping"}]
            }))
            .unwrap(),
        );

        let error = relay_provider_pool(
            &state,
            &rt,
            &pool,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            body,
            "grok-4",
            &actor,
        )
        .await
        .expect_err("无可用账号应返回错误");
        assert_eq!(error.code, "upstream_no_account");
    }

    #[tokio::test]
    async fn relay_pool_auto_switch_off_tries_only_first_account() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-pool-autoswitch-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let _home_guard = isolate_home(&dir);

        upstream_accounts::add(upstream_accounts::NewAccount {
            agent_id: "grokbuild",
            scope: "grokbuild-cn",
            name: "acc-a",
            credential: "tok-A",
            refresh_credential: None,
            note: None,
            weight: None,
        })
        .expect("种子账号 A");
        upstream_accounts::add(upstream_accounts::NewAccount {
            agent_id: "grokbuild",
            scope: "grokbuild-cn",
            name: "acc-b",
            credential: "tok-B",
            refresh_credential: None,
            note: None,
            weight: None,
        })
        .expect("种子账号 B");
        gateway_sources::invalidate_upstream_accounts();

        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_clone = seen.clone();
        let (addr, handle) = spawn_mock(1, move |_, request| {
            if let Some(line) = request.lines().find(|line| {
                line.to_ascii_lowercase().starts_with("authorization:")
            }) {
                seen_clone.lock().unwrap().push(line.to_string());
            }
            (
                "500 Internal Server Error",
                "application/json",
                json!({"error": {"message": "boom"}}).to_string(),
            )
        })
        .await;

        let env_key = "BUDDY_SWITCH_UPSTREAM_GROKBUILD_BASE_URL";
        let prev = std::env::var(env_key).ok();
        std::env::set_var(env_key, format!("http://{addr}"));
        let _env_guard = EnvRestore { key: env_key, prev };

        let (state, workdir) = oauth_test_state("pool-autoswitch");
        let actor = oauth_test_actor(&workdir, "pool-autoswitch");

        let mut pool = ProviderAccountPool::default();
        pool.agent_id = Some("grokbuild".into());
        pool.auto_switch = Some(false);

        let rt = ProviderRuntime {
            id: "prov-x".into(),
            ..ProviderRuntime::default()
        };
        let body = Bytes::from(
            serde_json::to_vec(&json!({
                "model": "grok-4",
                "messages": [{"role": "user", "content": "ping"}]
            }))
            .unwrap(),
        );

        let error = relay_provider_pool(
            &state,
            &rt,
            &pool,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            body,
            "grok-4",
            &actor,
        )
        .await
        .expect_err("首个账号失败后应返回错误");
        assert_eq!(error.code, "upstream_all_accounts_failed");

        let attempts = seen.lock().unwrap().clone();
        assert_eq!(attempts.len(), 1, "autoSwitch=off 只尝试首个选中账号，不切号");
        assert!(attempts[0].contains("tok-A"), "首个账号应为 acc-a");
        assert!(!attempts.iter().any(|line| line.contains("tok-B")), "不得尝试账号 B");
        handle.await.expect("mock 连接完成");
    }

    // ─────────────────────────── 波次九：普通路由自动续期 / serverPin / 固定账号信封 ───────────────────────────

    use crate::test_env::IsolatedEnvGuard;
    use buddy_switch_core::modules::providers::ProviderTransport;

    fn seed_codex_account(
        name: &str,
        credential: &str,
        refresh_credential: Option<&str>,
        expires_at: Option<i64>,
    ) -> String {
        let input = AuthorizedAccountInput {
            agent_id: "codex",
            scope: "codex-cn",
            name,
            credential_kind: "oauth",
            secret_kind: "codex-oauth",
            credential,
            refresh_credential,
            secret_envelope: None,
            identity: None,
            quota: None,
            expires_at,
            native_slot: None,
            relogin_account_id: None,
        };
        upstream_accounts::add_authorized(input).expect("落账 codex 账号");
        gateway_sources::invalidate_upstream_accounts();
        gateway_sources::upstream_accounts("codex")
            .into_iter()
            .find(|account| account.name == name)
            .expect("运行时应能读到该账号")
            .id
    }

    fn codex_plain_spec() -> SourceSpec {
        gateway_sources::resolve("codex").unwrap_or_else(|| SourceSpec {
            id: "codex".into(),
            kind: SourceKind::Provider,
            source: SourceRef::Upstream { agent_id: "codex".into() },
            label_key: Cow::Borrowed("codex"),
            protocols: Vec::new(),
            default_on: false,
            order: 0,
            conflict: false,
        })
    }

    #[tokio::test]
    async fn codex_plain_route_refreshes_expiring_credential_persists_and_forwards_with_new_token() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-codex-refresh-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let new_jwt = jwt_token_with_claims(json!({
            "https://api.openai.com/auth": {"chatgpt_account_id": "acct-refresh"}
        }));
        let new_jwt_clone = new_jwt.clone();
        let old_jwt = jwt_token_with_claims(json!({
            "https://api.openai.com/auth": {"chatgpt_account_id": "acct-refresh"}
        }));

        let (addr, handle) = spawn_mock(2, move |index, request| {
            if index == 0 {
                // 刷新端点：断言 form 含 grant_type / refresh_token / client_id。
                let body = request.split("\r\n\r\n").nth(1).unwrap_or("");
                assert!(body.contains("grant_type=refresh_token"), "刷新 form 缺 grant_type：{body}");
                assert!(body.contains("refresh_token=rt-old"), "刷新 form 缺 refresh_token：{body}");
                assert!(
                    body.contains("client_id=app_EMoamEEZ73f0CkXaXp7hrann"),
                    "刷新 form 缺 client_id：{body}"
                );
                let token = json!({
                    "access_token": new_jwt_clone,
                    "refresh_token": "rt-new",
                    "expires_in": 3600
                })
                .to_string();
                ("200 OK", "application/json", token)
            } else {
                let responses = r#"{"id":"resp_1","model":"gpt-5-codex","status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"pong"}]}],"usage":{"input_tokens":3,"output_tokens":2,"total_tokens":5}}"#;
                ("200 OK", "application/json", responses.to_string())
            }
        })
        .await;

        let _guard = IsolatedEnvGuard::set(
            home,
            &[
                ("BUDDY_SWITCH_CODEX_REFRESH_URL", format!("http://{addr}/oauth/token")),
                ("BUDDY_SWITCH_UPSTREAM_CODEX_BASE_URL", format!("http://{addr}/backend-api/codex")),
            ],
        );

        let account_id = seed_codex_account(
            "codex-refresh",
            &old_jwt,
            Some("rt-old"),
            Some(config::now_ms() + 30_000),
        );

        let (state, workdir) = oauth_test_state("codex-refresh");
        let actor = oauth_test_actor(&workdir, "codex-refresh");
        let spec = codex_plain_spec();
        let body = Bytes::from(
            serde_json::to_vec(&json!({
                "model": "gpt-5-codex",
                "messages": [{"role": "user", "content": "ping"}]
            }))
            .unwrap(),
        );

        let response = relay(
            &state,
            &spec,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            body,
            "gpt-5-codex",
            &actor,
            RelayOptions {
                fixed_account: None,
                account_whitelist: None,
                max_rotate: usize::MAX,
                sticky_ttl_ms: 0,
            },
        )
        .await
        .expect("普通路由转发应成功");
        assert_eq!(response.status(), 200);

        let requests = handle.await.expect("mock 连接完成");
        assert_eq!(requests.len(), 2);
        let upstream = requests[1].as_str();
        let upstream_path = upstream.split_whitespace().nth(1).unwrap_or("");
        assert!(upstream_path.ends_with("/responses"), "上游路径应为 /responses：{upstream}");
        let lower = lower(upstream);
        assert!(lower.contains(&format!("authorization: bearer {}", new_jwt.to_ascii_lowercase())), "应带新 access token：{upstream}");
        assert!(lower.contains("chatgpt-account-id: acct-refresh"), "应带账号头：{upstream}");
        assert!(lower.contains("originator: codex_cli_rs"), "应带 Codex 官方 originator：{upstream}");
        assert!(lower.contains("version: 0.177.3"), "应带 Codex 官方 version：{upstream}");
        let body_text = upstream.split("\r\n\r\n").nth(1).unwrap_or("");
        let upstream_body: Value = serde_json::from_str(body_text).unwrap_or(Value::Null);
        assert!(upstream_body["input"].is_array(), "上游请求体应为 Responses 形状：{body_text}");
        assert_eq!(upstream_body["model"], "gpt-5-codex");

        // 续期已写回台账并反映到运行时缓存。
        let record = upstream_accounts::get_record(&account_id).expect("台账记录存在");
        assert_eq!(record.credential, new_jwt, "台账应保存新 access token");
        assert_eq!(record.refresh_credential, "rt-new");
        assert!(record.expires_at.is_some());
        let runtime = gateway_sources::upstream_accounts("codex")
            .into_iter()
            .find(|account| account.id == account_id)
            .expect("运行时账号存在");
        assert_eq!(runtime.credential, new_jwt, "运行时缓存应拿到新 token");
    }

    #[tokio::test]
    async fn codex_plain_route_refresh_failure_falls_back_to_next_account() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-codex-fallback-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let new_jwt2 = jwt_token_with_claims(json!({
            "https://api.openai.com/auth": {"chatgpt_account_id": "acct-two"}
        }));
        let new_jwt2_clone = new_jwt2.clone();
        let jwt1 = jwt_token_with_claims(json!({"chatgpt_account_id": "acct-one"}));
        let jwt2 = jwt_token_with_claims(json!({"chatgpt_account_id": "acct-two"}));

        let (addr, handle) = spawn_mock(3, move |index, request| {
            let body = request.split("\r\n\r\n").nth(1).unwrap_or("");
            if index < 2 {
                // 前两次为刷新：第一个账号 rt-old-1 回 500，第二个 rt-old-2 回成功。
                if body.contains("refresh_token=rt-old-1") {
                    ("500 Internal Server Error", "application/json", json!({"error":"boom"}).to_string())
                } else {
                    let token = json!({
                        "access_token": new_jwt2_clone,
                        "refresh_token": "rt-new-2",
                        "expires_in": 3600
                    })
                    .to_string();
                    ("200 OK", "application/json", token)
                }
            } else {
                let responses = r#"{"id":"resp_2","model":"gpt-5-codex","status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"pong"}]}],"usage":{"input_tokens":3,"output_tokens":2,"total_tokens":5}}"#;
                ("200 OK", "application/json", responses.to_string())
            }
        })
        .await;

        let _guard = IsolatedEnvGuard::set(
            home,
            &[
                ("BUDDY_SWITCH_CODEX_REFRESH_URL", format!("http://{addr}/oauth/token")),
                ("BUDDY_SWITCH_UPSTREAM_CODEX_BASE_URL", format!("http://{addr}/backend-api/codex")),
            ],
        );

        seed_codex_account("acc-one", &jwt1, Some("rt-old-1"), Some(config::now_ms() + 30_000));
        seed_codex_account("acc-two", &jwt2, Some("rt-old-2"), Some(config::now_ms() + 30_000));

        let (state, workdir) = oauth_test_state("codex-fallback");
        let actor = oauth_test_actor(&workdir, "codex-fallback");
        let spec = codex_plain_spec();
        let body = Bytes::from(
            serde_json::to_vec(&json!({
                "model": "gpt-5-codex",
                "messages": [{"role": "user", "content": "ping"}]
            }))
            .unwrap(),
        );

        let response = relay(
            &state,
            &spec,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            body,
            "gpt-5-codex",
            &actor,
            RelayOptions {
                fixed_account: None,
                account_whitelist: None,
                max_rotate: usize::MAX,
                sticky_ttl_ms: 0,
            },
        )
        .await
        .expect("第二个账号续期成功后转发应成功");
        assert_eq!(response.status(), 200);

        let requests = handle.await.expect("mock 连接完成");
        assert_eq!(requests.len(), 3);
        let upstream = requests[2].as_str();
        let upstream_path = upstream.split_whitespace().nth(1).unwrap_or("");
        assert!(upstream_path.ends_with("/responses"), "最终应走第二个账号的 /responses：{upstream}");
        assert!(lower(upstream).contains(&format!("authorization: bearer {}", new_jwt2.to_ascii_lowercase())), "应使用第二个账号的新 token：{upstream}");
    }

    #[tokio::test]
    async fn codex_plain_route_all_refresh_failures_return_unauthorized() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-codex-allfail-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let jwt1 = jwt_token_with_claims(json!({"chatgpt_account_id": "acct-one"}));
        let jwt2 = jwt_token_with_claims(json!({"chatgpt_account_id": "acct-two"}));

        let (addr, handle) = spawn_mock(2, move |_, _| {
            ("500 Internal Server Error", "application/json", json!({"error":"boom"}).to_string())
        })
        .await;

        let _guard = IsolatedEnvGuard::set(
            home,
            &[
                ("BUDDY_SWITCH_CODEX_REFRESH_URL", format!("http://{addr}/oauth/token")),
                ("BUDDY_SWITCH_UPSTREAM_CODEX_BASE_URL", format!("http://{addr}/backend-api/codex")),
            ],
        );

        seed_codex_account("acc-one", &jwt1, Some("rt-old-1"), Some(config::now_ms() + 30_000));
        seed_codex_account("acc-two", &jwt2, Some("rt-old-2"), Some(config::now_ms() + 30_000));

        let (state, workdir) = oauth_test_state("codex-allfail");
        let actor = oauth_test_actor(&workdir, "codex-allfail");
        let spec = codex_plain_spec();
        let body = Bytes::from(
            serde_json::to_vec(&json!({
                "model": "gpt-5-codex",
                "messages": [{"role": "user", "content": "ping"}]
            }))
            .unwrap(),
        );

        let error = relay(
            &state,
            &spec,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            body,
            "gpt-5-codex",
            &actor,
            RelayOptions {
                fixed_account: None,
                account_whitelist: None,
                max_rotate: usize::MAX,
                sticky_ttl_ms: 0,
            },
        )
        .await
        .expect_err("两个账号续期都失败应返回错误");
        assert_eq!(error.code, "upstream_account_unauthorized");
        assert!(error.message.contains("凭据续期失败"), "错误信息应标注续期失败：{}", error.message);
        handle.await.expect("mock 连接完成");
    }

    #[test]
    fn should_refresh_before_forward_matrix() {
        let now = config::now_ms();
        let expired = Some(now - 1);
        let fresh = Some(now + 600_000);

        let mut pool_on = ProviderAccountPool::default();
        pool_on.keep_login = Some(true);
        let mut pool_off = ProviderAccountPool::default();
        pool_off.keep_login = Some(false);
        let pool_none = ProviderAccountPool::default();

        let constraint_on = PoolRelayConstraint { provider_id: "p".into(), pool: pool_on };
        let constraint_off = PoolRelayConstraint { provider_id: "p".into(), pool: pool_off };
        let constraint_none = PoolRelayConstraint { provider_id: "p".into(), pool: pool_none };

        let acc = |agent: &str, rt: &str, expires_at: Option<i64>| AccountRuntime {
            id: "acc".into(),
            agent_id: agent.into(),
            refresh_credential: rt.into(),
            expires_at,
            enabled: true,
            ..AccountRuntime::default()
        };

        // 普通路由（无池）：codex 临期且有刷新令牌 → 续期。
        assert!(should_refresh_before_forward(&acc("codex", "rt", expired), None, now));
        // 池 keep_login=true / None：续期；显式 false：opt-out 不续期。
        assert!(should_refresh_before_forward(&acc("codex", "rt", expired), Some(&constraint_on), now));
        assert!(should_refresh_before_forward(&acc("codex", "rt", expired), Some(&constraint_none), now));
        assert!(!should_refresh_before_forward(&acc("codex", "rt", expired), Some(&constraint_off), now));
        // xai（含真实账本里的 grokbuild + xai-oauth）同样续期；非 codex/xai 不续期。
        assert!(should_refresh_before_forward(&acc("xai", "rt", expired), None, now));
        let mut xai_grok = acc("grokbuild", "rt", expired);
        xai_grok.secret_kind = Some("xai-oauth".into());
        assert!(should_refresh_before_forward(&xai_grok, None, now));
        let mut grok_non_xai = acc("grokbuild", "rt", expired);
        grok_non_xai.secret_kind = Some("api-key".into());
        assert!(!should_refresh_before_forward(&grok_non_xai, None, now));
        assert!(!should_refresh_before_forward(&acc("kimi", "rt", expired), None, now));
        // 无刷新令牌 / 未临期：不续期。
        assert!(!should_refresh_before_forward(&acc("codex", "", expired), None, now));
        assert!(!should_refresh_before_forward(&acc("codex", "rt", fresh), None, now));
    }

    #[test]
    fn pool_client_for_propagates_server_pin() {
        let cfg = crate::unified::config::UnifiedGatewayConfig::default();
        // 非法指纹：代理 Some / None 两条分支都应在构建期报错。
        let bad_pin = "sha256:bad";
        assert!(pool_client_for(&cfg, Some("socks5h://127.0.0.1:1080"), None, Some(bad_pin)).is_err());
        assert!(pool_client_for(&cfg, None, None, Some(bad_pin)).is_err());
        // 合法裸 hex（64 位）：可离线构建；无 pin 回落旧路径。
        let good_pin = "0".repeat(64);
        assert!(pool_client_for(&cfg, None, None, Some(&good_pin)).is_ok());
        assert!(pool_client_for(&cfg, None, None, None).is_ok());
    }

    #[tokio::test]
    async fn relay_provider_pool_rejects_invalid_server_pin_before_request() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-pin-{}",
            uuid::Uuid::new_v4().simple()
        ));

        let _guard = IsolatedEnvGuard::set(home, &[]);
        let jwt = jwt_token_with_claims(json!({"chatgpt_account_id": "acct-pin"}));
        // 未临期且无刷新令牌：跳过续期，直接走到出站客户端构建（触发 serverPin 校验）。
        upstream_accounts::add_authorized(AuthorizedAccountInput {
            agent_id: "codex",
            scope: "codex-cn",
            name: "acc-pin",
            credential_kind: "oauth",
            secret_kind: "codex-oauth",
            credential: &jwt,
            refresh_credential: None,
            secret_envelope: None,
            identity: None,
            quota: None,
            expires_at: Some(config::now_ms() + 600_000),
            native_slot: None,
            relogin_account_id: None,
        })
        .expect("落账 codex 账号");
        gateway_sources::invalidate_upstream_accounts();

        let (state, workdir) = oauth_test_state("pool-pin");
        let actor = oauth_test_actor(&workdir, "pool-pin");

        let mut pool = ProviderAccountPool::default();
        pool.agent_id = Some("codex".into());
        let rt = ProviderRuntime {
            id: "prov-pin".into(),
            transport: Some(ProviderTransport {
                server_pin: Some("sha256:bad".into()),
                ..ProviderTransport::default()
            }),
            ..ProviderRuntime::default()
        };
        let body = Bytes::from(
            serde_json::to_vec(&json!({
                "model": "gpt-5-codex",
                "messages": [{"role": "user", "content": "ping"}]
            }))
            .unwrap(),
        );

        let error = relay_provider_pool(
            &state,
            &rt,
            &pool,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            body,
            "gpt-5-codex",
            &actor,
        )
        .await
        .expect_err("非法 serverPin 应在发请求前报错");
        assert_eq!(error.code, "upstream_client_failed");
    }

    #[test]
    fn relay_fixed_account_carries_secret_envelope_for_copilot_ghes() {
        let envelope = r#"{"domain":"https://ghe.example.com"}"#;
        let account = fixed_account_runtime("acc-1", "copilot", "tok", Some(envelope));
        assert_eq!(account.secret_envelope.as_deref(), Some(envelope));
        assert_eq!(
            copilot_token_url_for_envelope(account.secret_envelope.as_deref()),
            "https://ghe.example.com/api/v3/copilot_internal/v2/token"
        );
        // 空白信封等价未配置 → None。
        let blank = fixed_account_runtime("acc-2", "copilot", "tok", Some("   "));
        assert_eq!(blank.secret_envelope, None);
    }

    // ─────────────────────────── 波次九补丁：P4 边界闭环测试 ───────────────────────────

    #[tokio::test]
    async fn codex_refresh_without_rotated_refresh_token_keeps_existing_refresh_credential() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-codex-norotate-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let old_jwt = jwt_token_with_claims(json!({
            "https://api.openai.com/auth": {"chatgpt_account_id": "acct-norotate"}
        }));
        let new_jwt = jwt_token_with_claims(json!({
            "https://api.openai.com/auth": {"chatgpt_account_id": "acct-norotate"}
        }));
        let new_jwt_clone = new_jwt.clone();
        let (addr, handle) = spawn_mock(1, move |_, request| {
            let body = request.split("\r\n\r\n").nth(1).unwrap_or("");
            assert!(body.contains("refresh_token=rt-old"), "刷新 form 缺旧 refresh_token：{body}");
            // 不返回 refresh_token：OAuth 不轮换场景。
            let token = json!({ "access_token": new_jwt_clone, "expires_in": 3600 }).to_string();
            ("200 OK", "application/json", token)
        })
        .await;
        let _guard = IsolatedEnvGuard::set(
            home,
            &[("BUDDY_SWITCH_CODEX_REFRESH_URL", format!("http://{addr}/oauth/token"))],
        );
        let account_id = seed_codex_account(
            "codex-norotate",
            &old_jwt,
            Some("rt-old"),
            Some(config::now_ms() + 30_000),
        );
        let runtime = gateway_sources::upstream_accounts("codex")
            .into_iter()
            .find(|account| account.id == account_id)
            .expect("运行时账号存在");
        let outcome = refresh_account_credential(&runtime)
            .await
            .expect("刷新应成功");
        let RefreshOutcome::Refreshed(updated) = outcome else {
            panic!("应返回 Refreshed");
        };
        assert_eq!(updated.credential, new_jwt);
        assert_eq!(updated.refresh_credential, "rt-old", "不轮换响应必须沿用旧 refresh_token");
        let record = upstream_accounts::get_record(&account_id).expect("台账记录存在");
        assert_eq!(record.credential, new_jwt);
        assert_eq!(record.refresh_credential, "rt-old", "写回台账不得清空旧 refresh_token");
        assert!(record.expires_at.is_some());
        handle.await.expect("mock 连接完成");
    }

    #[tokio::test]
    async fn xai_refresh_uses_discovery_then_token_endpoint_and_persists() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-xai-refresh-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let (addr, handle) = spawn_mock(2, move |index, request| {
            let path = request.split_whitespace().nth(1).unwrap_or("");
            if index == 0 {
                assert_eq!(path, "/.well-known/openid-configuration", "先走 discovery：{request}");
                let discovery = json!({
                    "device_authorization_endpoint": "https://auth.x.ai/oauth2/device",
                    "token_endpoint": "https://auth.x.ai/oauth2/token"
                })
                .to_string();
                ("200 OK", "application/json", discovery)
            } else {
                assert_eq!(path, "/oauth2/token", "刷新请求应走 token 端点：{request}");
                let body = request.split("\r\n\r\n").nth(1).unwrap_or("");
                assert!(body.contains("grant_type=refresh_token"), "刷新 form 缺 grant_type：{body}");
                assert!(body.contains("refresh_token=rt-xai-old"), "刷新 form 缺 refresh_token：{body}");
                assert!(
                    body.contains("client_id=b1a00492-073a-47ea-816f-4c329264a828"),
                    "刷新 form 缺 xAI client_id：{body}"
                );
                let token = json!({
                    "access_token": "xai-new-access",
                    "refresh_token": "rt-xai-new",
                    "expires_in": 3600
                })
                .to_string();
                ("200 OK", "application/json", token)
            }
        })
        .await;
        let _guard = IsolatedEnvGuard::set(
            home,
            &[
                (
                    "BUDDY_SWITCH_XAI_DISCOVERY_URL",
                    format!("http://{addr}/.well-known/openid-configuration"),
                ),
                ("BUDDY_SWITCH_XAI_REFRESH_URL", format!("http://{addr}/oauth2/token")),
            ],
        );
        let saved = upstream_accounts::add_authorized(AuthorizedAccountInput {
            agent_id: "grokbuild",
            scope: "grokbuild-cn",
            name: "xai-refresh",
            credential_kind: "oauth",
            secret_kind: "xai-oauth",
            credential: "xai-old-access",
            refresh_credential: Some("rt-xai-old"),
            secret_envelope: Some(r#"{"kind":"xai-oauth"}"#),
            identity: None,
            quota: None,
            expires_at: Some(config::now_ms() + 30_000),
            native_slot: None,
            relogin_account_id: None,
        })
        .expect("落账 xAI 账号");
        let account_id = saved["id"].as_str().expect("账号 id").to_string();
        gateway_sources::invalidate_upstream_accounts();
        let runtime = gateway_sources::upstream_accounts("grokbuild")
            .into_iter()
            .find(|account| account.id == account_id)
            .expect("运行时账号存在");
        assert!(
            should_refresh_before_forward(&runtime, None, config::now_ms()),
            "grokbuild + xai-oauth 账号临期应触发续期"
        );
        let outcome = refresh_account_credential(&runtime)
            .await
            .expect("xAI 刷新应成功");
        let RefreshOutcome::Refreshed(updated) = outcome else {
            panic!("应返回 Refreshed");
        };
        assert_eq!(updated.credential, "xai-new-access");
        assert_eq!(updated.refresh_credential, "rt-xai-new");
        let record = upstream_accounts::get_record(&account_id).expect("台账记录存在");
        assert_eq!(record.credential, "xai-new-access");
        assert_eq!(record.refresh_credential, "rt-xai-new");
        assert!(record.expires_at.is_some());
        handle.await.expect("mock 连接完成");
    }

    #[tokio::test]
    async fn relay_fixed_refreshes_expiring_ledger_account_before_forward() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-fixed-refresh-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let old_jwt = jwt_token_with_claims(json!({
            "https://api.openai.com/auth": {"chatgpt_account_id": "acct-fixed"}
        }));
        let new_jwt = jwt_token_with_claims(json!({
            "https://api.openai.com/auth": {"chatgpt_account_id": "acct-fixed"}
        }));
        let new_jwt_clone = new_jwt.clone();
        let (addr, handle) = spawn_mock(2, move |index, request| {
            if index == 0 {
                let body = request.split("\r\n\r\n").nth(1).unwrap_or("");
                assert!(body.contains("refresh_token=rt-fixed-old"), "固定账号应先刷新：{body}");
                let token = json!({
                    "access_token": new_jwt_clone,
                    "refresh_token": "rt-fixed-new",
                    "expires_in": 3600
                })
                .to_string();
                ("200 OK", "application/json", token)
            } else {
                let responses = r#"{"id":"resp_fixed","model":"gpt-5-codex","status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"fixed-ok"}]}],"usage":{"input_tokens":2,"output_tokens":1,"total_tokens":3}}"#;
                ("200 OK", "application/json", responses.to_string())
            }
        })
        .await;
        let _guard = IsolatedEnvGuard::set(
            home,
            &[
                ("BUDDY_SWITCH_CODEX_REFRESH_URL", format!("http://{addr}/oauth/token")),
                ("BUDDY_SWITCH_UPSTREAM_CODEX_BASE_URL", format!("http://{addr}/backend-api/codex")),
            ],
        );
        let account_id = seed_codex_account(
            "codex-fixed",
            &old_jwt,
            Some("rt-fixed-old"),
            Some(config::now_ms() + 30_000),
        );
        let adapter = upstream_providers::adapter_for("codex").expect("codex adapter");
        let (state, workdir) = oauth_test_state("fixed-refresh");
        let actor = oauth_test_actor(&workdir, "fixed-refresh");
        let body = Bytes::from(
            serde_json::to_vec(&json!({
                "model": "gpt-5-codex",
                "messages": [{"role": "user", "content": "ping"}]
            }))
            .unwrap(),
        );
        let response = relay_fixed(
            &state,
            "codex",
            "codex",
            &account_id,
            &old_jwt,
            None,
            &adapter,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            body,
            "gpt-5-codex",
            &actor,
        )
        .await
        .expect("固定账号续期后转发应成功");
        assert_eq!(response.status(), 200);
        let requests = handle.await.expect("mock 连接完成");
        assert_eq!(requests.len(), 2);
        let upstream = lower(&requests[1]);
        assert!(
            upstream.contains(&format!("authorization: bearer {}", new_jwt.to_ascii_lowercase())),
            "固定账号应使用刷新后的 access token：{}",
            requests[1]
        );
        assert!(upstream.contains("originator: codex_cli_rs"), "应带 Codex originator：{}", requests[1]);
        assert!(upstream.contains("version: 0.177.3"), "应带 Codex version：{}", requests[1]);
        let record = upstream_accounts::get_record(&account_id).expect("台账记录存在");
        assert_eq!(record.credential, new_jwt);
        assert_eq!(record.refresh_credential, "rt-fixed-new");
    }

    #[tokio::test]
    async fn relay_fixed_refresh_failure_returns_unauthorized_without_rewriting_ledger() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-fixed-fail-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let old_jwt = jwt_token_with_claims(json!({"chatgpt_account_id": "acct-fixed-fail"}));
        let (addr, handle) = spawn_mock(1, |_, _| {
            ("500 Internal Server Error", "application/json", json!({"error":"boom"}).to_string())
        })
        .await;
        let _guard = IsolatedEnvGuard::set(
            home,
            &[
                ("BUDDY_SWITCH_CODEX_REFRESH_URL", format!("http://{addr}/oauth/token")),
                ("BUDDY_SWITCH_UPSTREAM_CODEX_BASE_URL", format!("http://{addr}/backend-api/codex")),
            ],
        );
        let account_id = seed_codex_account(
            "codex-fixed-fail",
            &old_jwt,
            Some("rt-fixed-old"),
            Some(config::now_ms() + 30_000),
        );
        let adapter = upstream_providers::adapter_for("codex").expect("codex adapter");
        let (state, workdir) = oauth_test_state("fixed-fail");
        let actor = oauth_test_actor(&workdir, "fixed-fail");
        let body = Bytes::from(
            serde_json::to_vec(&json!({
                "model": "gpt-5-codex",
                "messages": [{"role": "user", "content": "ping"}]
            }))
            .unwrap(),
        );
        let error = relay_fixed(
            &state,
            "codex",
            "codex",
            &account_id,
            &old_jwt,
            None,
            &adapter,
            InboundProtocol::Chat,
            &HeaderMap::new(),
            body,
            "gpt-5-codex",
            &actor,
        )
        .await
        .expect_err("续期失败应返回错误");
        assert_eq!(error.code, "upstream_account_unauthorized");
        assert!(error.message.contains("凭据续期失败"), "错误应标注续期失败：{}", error.message);
        let record = upstream_accounts::get_record(&account_id).expect("台账记录存在");
        assert_eq!(record.credential, old_jwt, "续期失败不得改写账本");
        assert_eq!(record.refresh_credential, "rt-fixed-old");
        handle.await.expect("mock 连接完成");
    }

    #[tokio::test]
    async fn copilot_token_for_re_exchanges_when_cached_token_is_expiring() {
        let expires_at = config::now_ms() / 1000 + 3600;
        let (addr, handle) = spawn_mock(1, move |_, request| {
            assert!(
                request.starts_with("GET /copilot_internal/v2/token HTTP/1.1"),
                "过期缓存应触发 token 重新交换：{request}"
            );
            assert!(
                lower(request).contains("authorization: token gho-cache"),
                "交换应带 GitHub token：{request}"
            );
            (
                "200 OK",
                "application/json",
                format!(r#"{{"token":"copilot-tok-fresh","expires_at":{expires_at}}}"#),
            )
        })
        .await;
        let url = format!("http://{addr}/copilot_internal/v2/token");
        let _guard = override_copilot_token_url(&url);
        let account = AccountRuntime {
            id: "copilot-cache".into(),
            agent_id: "copilot".into(),
            credential: "gho-cache".into(),
            enabled: true,
            ..AccountRuntime::default()
        };
        let cache_key = format!("{}|{:x}", url, fnv1a_text(&account.credential));
        lock_copilot_cache(copilot_token_cache()).insert(
            cache_key,
            CopilotToken {
                token: "copilot-tok-stale".into(),
                expires_at_ms: config::now_ms() - 1,
            },
        );
        let client = reqwest::Client::new();
        let token = copilot_token_for(&client, &account)
            .await
            .expect("过期缓存应重新交换并成功");
        assert_eq!(token, "copilot-tok-fresh");
        let cached = copilot_token_for(&client, &account)
            .await
            .expect("新 token 应命中缓存");
        assert_eq!(cached, "copilot-tok-fresh");
        let requests = handle.await.expect("mock 连接完成");
        assert_eq!(requests.len(), 1, "只应交换一次，后续命中缓存");
    }
}
