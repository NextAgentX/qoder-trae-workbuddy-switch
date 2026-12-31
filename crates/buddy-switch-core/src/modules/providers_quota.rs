//! P5 · B7 供应商**额度 / 余额 / 预算 / 告警 / 签到 / 预热**执行层（`quota.*`）。
//!
//! 规格：`docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md` §5.6 / §6.2 / §6.3（B7）。
//! `provider_capabilities` 的 P5 manifest 11 个字段此前只有数据与保存校验 —— 本模块给它们
//! 真正的执行点（宿主入口签名固定 `Result<Value, String>`，与 `providers` 模块同款，
//! 被 Tauri command 与 server handler 同步调用）：
//!
//! | 命令 | core 入口 | 消费字段 | 执行点 |
//! |:--|:--|:--|:--|
//! | `providers_balance_probe` | [`balance_probe`] | `quota.balanceProbe.{url,path,method,token,auth,keyOwnBalances}` + `quota.budget` + `quota.alerts[]` | 按配置发一次（或逐 Key `keyOwnBalances=true` 各一次）余额探测；逐 Key 结果脱敏；写回状态文件 `balance`；`budget` 与最近余额换算已用百分比 → 评估告警 |
//! | `providers_usage_probe` | [`usage_probe`] | `quota.balanceProbe` + `quota.budget` + `quota.alerts[]` | 口径：本月/今日美元 = 网关共享账本 `key_budgets.json` 的 `provider:{id}` 作用域水位；配置了 `balanceProbe` 时先实时探一次余额；写回状态文件 `usage` |
//! | `providers_budget_status` | [`budget_status`] | `quota.budget` + `quota.keySpendCaps` + `quota.alerts[]` | 已用 / 上限 / 余量 / 已用% / 是否超限（provider 级 + 逐 Key 封顶）；告警阈值逐条给出 `triggered` |
//! | `providers_models_refresh` | [`models_refresh`] | 记录 `baseUrl` / `modelsUrl` / `apiFormat` / `apiKey` + `catalog` 或 `modelFilters` | 复用 `providers_http` 的候选 URL 生成 / 鉴权头口径 / 解析器与 `provider_capabilities::apply_catalog_to_models`；成功后经 `providers::set_models` 写回台账 |
//! | `providers_checkin` | [`checkin`] | `quota.checkin` + `upstream_providers::checkin_plan(id)` | 先过 `quota.checkin` 开关，再查签到计划；无计划 / 无账号 / 缺令牌一律结构化失败，**不伪造成功**；`mcode` 走两步（GET status → 可领取则 POST claim）并复用 `upstream_providers::{parse_minimax_status,parse_minimax_claim}`；`trae` 委托 `trae::checkin::run_checkin`（`Scope::All`，`variant` 取 payload 或默认），`qoder` 委托 `qoder::checkin::run_cycle_for`（`region` 取 payload 或由 `baseUrl` 推断，默认 `cn`）；两者无账号时返回 `ok:false / reason:"no_accounts"` |
//! | `providers_warmup_now` | [`warmup_now`] | `quota.warmupDaily` + 首个可用模型 | 发最小可用探测请求（有模型：1-token 流式 chat（`build_stream_endpoint/body`）；无模型：GET 模型清单端点），记录状态 |
//!
//! ## 各口径的诚实声明
//!
//! - **已用（budget_status / usage_probe）**：读网关共享账本 `key_budgets.json`（`region::gateway_config_file().with_file_name("key_budgets.json")`）
//!   里 `provider:{providerId}`（provider 级）与 `provider:{providerId}:{keyId}`（Key 级）的 `spentMonthlyUsd / spentDailyUsd`
//!   （周期滚动与 `key_budget.rs` 同口径：`dayKey / monthKey` 不匹配即按 0）。**网关中继每次成功回包后**
//!   在 `key_budget.rs::record_provider_key_usage` 同时写 Key 级 `provider:{id}:{keyId}` 与供应商级汇总
//!   `provider:{id}`（`buddy-switch-gateway/src/sources/mod.rs::bill_after_provider_response`），
//!   故发生过供应商中继流量后 `ledgerFound=true`；账本无该作用域条目时 `used=0` 且 `ledgerFound=false`
//!   （说明尚未经网关产生该供应商的计费用量），响应带 `note` 说明，**不估算、不拿别的作用域凑数**。
//! - **余额**：`quota.balanceProbe` 是唯一配置项（magpie 的厂商适配器表在规格 DP-9 里裁决为「按需后续」），
//!   这里实现通用探测：URL = `url` 或回退 `baseUrl`；`path` 拼接（`path` 以 `http(s)://` 开头则当作绝对 URL）；
//!   `method` 仅 `GET` / `POST`（POST 带 `{}` 体）；`auth` 支持 `bearer`（缺省） / `x-api-key` / `none` /
//!   `header:<Name>`；`token` 缺省回退记录 `apiKey`（`keyOwnBalances` 时用各 Key）。
//!   余额字段解析容错：`balance / total_balance / totalBalance / remaining / available_balance / credits / amount /
//!   total_available / balance_infos[] / hard_limit_usd - total_usage`。
//!   探测结果写回 `store_dir()/providers_quota_state.json` 的 `providers.{id}.balance`（`providers.json` 记录本身
//!   不新增字段 —— 台账结构是 P3 冻结契约）。
//! - **告警（`quota.alerts[]`）**：阈值 `atPct` 对「已用百分比」评估：`budget_status` 优先 provider 级
//!   `usedPct`，否则各 Key 封顶里的最高 `usedPct`；`balance_probe` 用 `(budget - 余额) / budget × 100`；
//!   `usage_probe` 用账本 `usedPct`。每条告警都带 `triggered / usedPct / message / enabled`，
//!   可评估性缺失时 `triggered=false` 但**不会被吞掉**（条目照样返回）；响应顶层有 `alerts` + `triggered`。
//!   阈值触发时经 [`plan_alert_notifications`]（纯函数）挑出「今日尚未通知过的触发告警」，再经
//!   注入的派发器调用 `notify::spawn_async_event_targeted(notify::EVENT_QUOTA_ALERT, …)` 异步派发到通知中心：
//!   标题/正文含 provider（名称 + id）、阈值百分比、已用 / 预算；`alert.channel` 非 `inapp` 时作为
//!   定向目标（命中通知中心启用渠道的 name / kind / id 则只发那些，未指定 / 未匹配走全部启用渠道）；
//!   通知总开关 / `quota_alert` 事件开关关闭时 `notify` 返回 `skipped` 原因，**0 出站且不记「已通知」**。
//!   去重键 = `providerId:阈值:本地日`，只在真正交给通知中心派发后写入状态文件
//!   `providers_quota_state.json` 的 `providers.{id}.alertNotified = { day, at, keys[] }`
//!   （同日后续评估 / 周期循环 / `usage_probe` 内嵌的 `balance_probe` 重复评估均不再刷屏；跨日自动重新可通知）。
//!   响应带 `alertNotifications` 摘要（`triggered / pending / dispatched / skipped / day / results[]`）。
//! - **订阅额度四态 + pace（P4 B4）**：`providers_budget_status` / `providers_usage_probe` 响应追加
//!   `quotaState`（`valid / expired / refresh_pending / not_found`，由「凭据存在性 + 最近一次真实探测结果
//!   与 24h 新鲜度」推导；本仓供应商是 API Key 模型，没有 OAuth 刷新令牌，故 `expired` = 上游 401/403
//!   拒绝凭据、`refresh_pending` = 未探测 / 观测过期 / 可重试失败）与 `pace`（本地自然月线性外推，
//!   只基于网关账本 + `quota.budget`；`available=false` 时数值为 `null`，UI 显示 `—`，不估算）。
//! - **每日执行**：模块提供 [`run_daily_due`]（按本地日幂等：同日已成功则跳过）。两宿主的
//!   `GatewayUsageRecord`（WorkBuddy）周期循环每 2 分钟在 `spawn_blocking` 中调用一次（桌面端
//!   `src-tauri/src/lib.rs` + 常驻服务 `crates/buddy-switch-server/src/main.rs`），因此开启
//!   `quota.warmupDaily` / `quota.checkin` 后每日自动执行一次；用户也可手动触发
//!   `providers_warmup_now` / `providers_checkin`。
//! - **离线可测**：所有业务逻辑都接受可注入的 [`QuotaTransport`]（`*_with` 变体 + [`default_transport`]）；
//!   单测用假传输或 127.0.0.1 本地 mock，**不发任何外网请求**。
//! - **签到协议范围**：`upstream_providers::checkin_plan` 对 `mcode / trae / qoder` 有返回：
//!   `mcode` 走本模块的 MiniMax 两步协议（`parse_minimax_status / parse_minimax_claim`）；
//!   `trae / qoder` 委托各自平台已有的签到入口（`trae::checkin::run_checkin` / `qoder::checkin::run_cycle_for`，
//!   复用其账号库、冷却、摘要与结果记录），本模块只做关卡、摘要归并与状态落盘，**不重写其协议**；
//!   其余非 `mcode` 的未知计划 id 仍返回 `checkin_protocol_unsupported`（当前注册表无此类 id，属防御分支）。
//! - **屏蔽**：所有响应里的 Key / token 只出 `mask_secret` 结果；错误 body 先做 `redact_known_secrets`。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::Datelike;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::config;
use super::notify;
use super::provider_capabilities;
use super::providers::{self, ProviderBalanceProbe, ProviderQuotaAlert, ProviderRecord};
use super::providers::http;
use super::region;
use super::upstream_providers::{self, CheckinOutcome, CheckinPlan};

/// 状态文件名（`store_dir()/providers_quota_state.json`）。
pub const STATE_FILE_NAME: &str = "providers_quota_state.json";
/// 网关共享预算账本里**供应商维度**的作用域前缀（`provider:{providerId}` / `provider:{providerId}:{keyId}`）。
pub const LEDGER_SCOPE_PROVIDER: &str = "provider";
/// 通用余额探测默认超时（秒）。
const PROBE_TIMEOUT_SECS: u64 = 12;
/// 错误摘要截断长度（字符）。
const BODY_SNIPPET_CHARS: usize = 160;
/// MiniMax 签到页面签名密钥（与 `upstream_providers.rs` 的 `MM_SIGN_SECRET` 同值；
/// 后者是模块私有常量，这里按同口径复刻，仅用于 `mcode` 两步协议的签名头）。
const MINIMAX_SIGN_SECRET: &str = "I*7Cf%WZ#S&%1RlZJ&C2";

// ---------------------------------------------------------------------------
// 可注入 HTTP 传输
// ---------------------------------------------------------------------------

/// 一次配额类探测请求。
#[derive(Debug, Clone)]
pub struct QuotaHttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

/// 一次配额类探测响应。
#[derive(Debug, Clone)]
pub struct QuotaHttpResponse {
    pub status: u16,
    pub body: String,
    pub latency_ms: u64,
}

/// 可注入 HTTP 传输：生产走 [`DefaultQuotaTransport`]（reqwest），离线测试走假传输 / 本地 mock。
pub trait QuotaTransport: Send + Sync {
    fn send(&self, request: &QuotaHttpRequest) -> Result<QuotaHttpResponse, String>;
}

/// 默认传输：独立工作线程 + current-thread tokio runtime + reqwest（不跟随重定向、总超时 12s）。
pub struct DefaultQuotaTransport;

impl QuotaTransport for DefaultQuotaTransport {
    fn send(&self, request: &QuotaHttpRequest) -> Result<QuotaHttpResponse, String> {
        let request = request.clone();
        run_blocking(send_async(request))
    }
}

/// 进程级默认传输单例。
pub fn default_transport() -> &'static dyn QuotaTransport {
    static TRANSPORT: DefaultQuotaTransport = DefaultQuotaTransport;
    &TRANSPORT
}

async fn send_async(request: QuotaHttpRequest) -> Result<QuotaHttpResponse, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(PROBE_TIMEOUT_SECS))
        .connect_timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("构造 HTTP 客户端失败：{error}"))?;
    let method = reqwest::Method::from_bytes(request.method.as_bytes())
        .unwrap_or(reqwest::Method::GET);
    let mut builder = client.request(method, &request.url);
    let mut has_content_type = false;
    for (name, value) in &request.headers {
        if name.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
        builder = builder.header(name, value);
    }
    if let Some(body) = &request.body {
        if !has_content_type {
            builder = builder.header("Content-Type", "application/json");
        }
        builder = builder.body(body.clone());
    }
    let started = Instant::now();
    let response = builder
        .send()
        .await
        .map_err(|error| format!("无法连接：{error}"))?;
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    Ok(QuotaHttpResponse {
        status,
        body,
        latency_ms: started.elapsed().as_millis() as u64,
    })
}

/// 把 async future 阻塞成同步结果（与 `providers_http` 同款桥接：独立线程 + current-thread runtime）。
fn run_blocking<F, T>(future: F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>> + Send + 'static,
    T: Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("providers-quota-http".to_string())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = tx.send(Err(format!("初始化异步运行时失败：{error}")));
                    return;
                }
            };
            let _ = tx.send(runtime.block_on(future));
        })
        .map_err(|error| format!("启动工作线程失败：{error}"))?;
    rx.recv()
        .map_err(|_| "工作线程异常退出（未返回结果）".to_string())?
}

/// 把「在工作线程里才构造的 async future」放到独立线程的 current-thread runtime 上跑完。
///
/// 与 [`run_blocking`] 的区别：future 由 `make` 在**新线程内**构造，因此 future 本身不必 `Send`
/// （只要求 `make` 闭包捕获的入参 `Send`）—— 用于把 Trae / Qoder 已有的 `async fn` 签到入口
/// 从同步的 [`checkin_with`] 里跑起来。
fn block_on_detached<C, Fut, T>(name: &'static str, make: C) -> Result<T, String>
where
    C: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = T>,
    T: Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = tx.send(Err(format!("初始化异步运行时失败：{error}")));
                    return;
                }
            };
            let _ = tx.send(Ok(runtime.block_on(make())));
        })
        .map_err(|error| format!("启动工作线程失败：{error}"))?;
    rx.recv()
        .map_err(|_| "工作线程异常退出（未返回结果）".to_string())?
}

// ---------------------------------------------------------------------------
// 小工具
// ---------------------------------------------------------------------------

fn truncate_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn local_day_key(now_ms: i64) -> String {
    let naive = chrono::DateTime::from_timestamp_millis(now_ms).unwrap_or_else(chrono::Utc::now);
    naive.with_timezone(&chrono::Local).format("%Y%m%d").to_string()
}

fn local_month_key(now_ms: i64) -> String {
    let naive = chrono::DateTime::from_timestamp_millis(now_ms).unwrap_or_else(chrono::Utc::now);
    naive.with_timezone(&chrono::Local).format("%Y%m").to_string()
}

/// 从宿主 payload 里取供应商 id（`id` / `providerId` / `provider.id`）。
fn payload_provider_id(payload: &Value) -> Result<String, String> {
    payload
        .get("id")
        .and_then(Value::as_str)
        .or_else(|| payload.get("providerId").and_then(Value::as_str))
        .or_else(|| {
            payload
                .get("provider")
                .and_then(|p| p.get("id"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "缺少供应商 id".to_string())
}

fn load_record(id: &str) -> Result<ProviderRecord, String> {
    providers::get_record(id).ok_or_else(|| format!("供应商不存在：{id}"))
}

/// 按 `apiFormat` 构造模型拉取 / 预热请求的鉴权头（与 `providers_http::apply_auth` 同口径）。
fn model_auth_headers(api_format: &str, api_key: &str) -> Vec<(String, String)> {
    if api_key.is_empty() {
        return Vec::new();
    }
    if api_format.trim() == "anthropic" {
        vec![
            ("x-api-key".to_string(), api_key.to_string()),
            ("anthropic-version".to_string(), "2023-06-01".to_string()),
        ]
    } else if api_format.trim() == "gemini" {
        vec![("x-goog-api-key".to_string(), api_key.to_string())]
    } else {
        vec![("Authorization".to_string(), format!("Bearer {api_key}"))]
    }
}

/// 记录级自定义 UA / 请求头（与 `providers_http::apply_fetch_options` 同口径：后加覆盖先加）。
fn append_record_request_options(
    headers: &mut Vec<(String, String)>,
    record: &ProviderRecord,
) {
    if let Some(user_agent) = record
        .user_agent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        headers.push(("User-Agent".to_string(), user_agent.to_string()));
    }
    if let Some(custom) = &record.request_headers {
        for (name, value) in custom {
            headers.push((name.clone(), value.clone()));
        }
    }
}

fn record_secrets(record: &ProviderRecord) -> Vec<String> {
    let mut secrets = Vec::new();
    if !record.api_key.trim().is_empty() {
        secrets.push(record.api_key.trim().to_string());
    }
    for key in &record.keys {
        if !key.api_key.trim().is_empty() {
            secrets.push(key.api_key.trim().to_string());
        }
    }
    if let Some(probe) = record.quota.as_ref().and_then(|q| q.balance_probe.as_ref()) {
        if let Some(token) = probe.token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            secrets.push(token.to_string());
        }
    }
    if let Some(custom) = &record.request_headers {
        secrets.extend(custom.values().cloned());
    }
    secrets
}

// ---------------------------------------------------------------------------
// 状态文件（`store_dir()/providers_quota_state.json`）
// ---------------------------------------------------------------------------

static STATE_LOCK: Mutex<()> = Mutex::new(());

/// 状态文件路径：`store_dir()/providers_quota_state.json`。
pub fn state_file() -> PathBuf {
    config::store_dir().join(STATE_FILE_NAME)
}

fn load_state_at(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !value.is_object() {
        value = json!({ "version": 1, "providers": {} });
    }
    if !value.get("providers").map(Value::is_object).unwrap_or(false) {
        value["providers"] = json!({});
    }
    value
}

/// 读某个供应商的配额状态（`{ balance, usage, checkin, warmup, models }`；无记录返回 `Null`）。
pub fn load_state_provider(id: &str) -> Value {
    load_state_at(&state_file())
        .get("providers")
        .and_then(|providers| providers.get(id))
        .cloned()
        .unwrap_or(Value::Null)
}

/// 写回某个供应商的状态子项（读-改-写；失败静默 —— 状态只是观测，不阻断主流程）。
fn record_state(id: &str, key: &str, value: Value) {
    let Ok(_lock) = STATE_LOCK.lock() else {
        return;
    };
    let path = state_file();
    let mut state = load_state_at(&path);
    state["version"] = json!(1);
    let Some(providers_map) = state.get_mut("providers").and_then(Value::as_object_mut) else {
        return;
    };
    let entry = providers_map
        .entry(id.to_string())
        .or_insert_with(|| json!({}));
    if !entry.is_object() {
        *entry = json!({});
    }
    if let Some(object) = entry.as_object_mut() {
        object.insert(key.to_string(), value);
    }
    if let Ok(text) = serde_json::to_string_pretty(&state) {
        let _ = config::atomic_write(&path, &text);
    }
}

// ---------------------------------------------------------------------------
// 订阅额度四态（valid / expired / refresh_pending / not_found）+ pace（提前撞线）
// ---------------------------------------------------------------------------

/// 观测新鲜度阈值：最近一次真实探测超过 24 小时即视为「待刷新」（数据过期）。
pub const QUOTA_STATE_STALE_AFTER_SECS: u64 = 86_400;

/// 供应商是否持有可用凭据（主 `apiKey` / 启用 Key 池 / 余额探测 token 任一非空）。
pub fn provider_credential_found(record: &ProviderRecord) -> bool {
    let main = !record.api_key.trim().is_empty();
    let pool = record
        .keys
        .iter()
        .any(|key| key.enabled && !key.api_key.trim().is_empty());
    let probe_token = record
        .quota
        .as_ref()
        .and_then(|quota| quota.balance_probe.as_ref())
        .and_then(|probe| probe.token.as_deref())
        .map(|token| !token.trim().is_empty())
        .unwrap_or(false);
    main || pool || probe_token
}

/// 由「凭据是否存在 + 最近一次真实探测结果与新鲜度」推导订阅额度四态。
///
/// 本仓供应商是 API Key 模型（没有 OAuth 刷新令牌），四态口径：
/// - `not_found`：没有任何可用凭据，无法查询额度；
/// - `expired`：最近一次余额探测被上游以 401/403 拒绝（需要更新 Key）；
/// - `refresh_pending`：凭据存在但尚未探测 / 观测已超 [`QUOTA_STATE_STALE_AFTER_SECS`] / 最近一次探测失败（可重试）；
/// - `valid`：最近一次真实探测成功且未过期。
pub fn derive_quota_state(credential_found: bool, state: &Value, now_ms: i64) -> Value {
    let balance = state.get("balance").filter(|value| value.is_object());
    let usage = state.get("usage").filter(|value| value.is_object());
    let balance_at = balance
        .and_then(|value| value.get("at"))
        .and_then(Value::as_i64);
    let usage_at = usage
        .and_then(|value| value.get("at"))
        .and_then(Value::as_i64);
    let (last_at, last_kind) = match (balance_at, usage_at) {
        (Some(balance_at), Some(usage_at)) if usage_at > balance_at => {
            (Some(usage_at), Some("usage"))
        }
        (Some(balance_at), _) => (Some(balance_at), Some("balance")),
        (None, Some(usage_at)) => (Some(usage_at), Some("usage")),
        (None, None) => (None, None),
    };
    let items = balance
        .and_then(|value| value.get("items"))
        .and_then(Value::as_array);
    // 只有「最近一次观测就是余额探测，且整体失败」时，401/403 才代表凭据被拒：
    // - 多 Key 供应商部分 Key 401、整体 ok=true ⇒ 仍有可用凭据，不应判 expired；
    // - 更晚的一次成功 usage 探测之后的旧余额 401 也不应继续判 expired。
    let rejected_status = if matches!(last_kind, Some("balance"))
        && balance.and_then(|value| value.get("ok")).and_then(Value::as_bool) == Some(false)
    {
        items.and_then(|items| {
            items.iter().find_map(|item| {
                item.get("status")
                    .and_then(Value::as_u64)
                    .filter(|status| *status == 401 || *status == 403)
            })
        })
    } else {
        None
    };
    let last_status = rejected_status.or_else(|| {
        items.and_then(|items| {
            items
                .iter()
                .find_map(|item| item.get("status").and_then(Value::as_u64))
        })
    });
    let last_error = items
        .and_then(|items| {
            items.iter().find_map(|item| {
                item.get("error")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
        })
        .or_else(|| {
            balance
                .and_then(|value| value.get("error"))
                .and_then(Value::as_str)
                .map(str::to_string)
        });
    let stale_ms = (QUOTA_STATE_STALE_AFTER_SECS as i64).saturating_mul(1000);
    let fresh = last_at
        .map(|at| now_ms.saturating_sub(at) <= stale_ms)
        .unwrap_or(false);
    let last_ok = match last_kind {
        Some("balance") => balance
            .and_then(|value| value.get("ok"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        Some("usage") => usage
            .and_then(|value| value.get("ok"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        _ => false,
    };
    let (state, reason, message) = if !credential_found {
        (
            "not_found",
            "no_credential",
            "未找到可用凭据（主 apiKey、启用 Key、余额探测 token 均为空），无法查询额度。",
        )
    } else if rejected_status.is_some() {
        (
            "expired",
            "credential_rejected",
            "上游以 HTTP 401/403 拒绝凭据，请在供应商设置里更新 Key。",
        )
    } else if last_at.is_none() {
        (
            "refresh_pending",
            "never_probed",
            "尚未执行过真实探测；点「探测余额 / 探测用量」获取额度快照。",
        )
    } else if !last_ok {
        (
            "refresh_pending",
            "probe_failed",
            "最近一次探测失败（可重试）；可再次探测或检查 quota.balanceProbe 配置。",
        )
    } else if !fresh {
        (
            "refresh_pending",
            "stale_observation",
            "最近一次探测已超过 24 小时，建议重新探测。",
        )
    } else {
        (
            "valid",
            "fresh_observation",
            "最近一次真实探测成功且未超过 24 小时。",
        )
    };
    let label = match state {
        "valid" => "有效",
        "expired" => "已过期",
        "refresh_pending" => "待刷新",
        _ => "未找到",
    };
    json!({
        "state": state,
        "label": label,
        "reason": reason,
        "message": message,
        "credentialFound": credential_found,
        "lastProbeAt": last_at,
        "lastProbeKind": last_kind,
        "lastStatus": last_status,
        "lastError": last_error,
        "staleAfterSec": QUOTA_STATE_STALE_AFTER_SECS,
        "basis": "本仓无 OAuth 刷新令牌：四态由「凭据是否存在 + 最近一次真实探测结果与新鲜度」推导；expired = 上游 401/403 拒绝凭据，refresh_pending = 未探测 / 观测超 24h / 可重试失败，not_found = 无可用凭据。",
    })
}

/// 本地自然月窗口：`(start, end, total_days, elapsed_days, remaining_days, today)`。
fn local_month_window(
    now_ms: i64,
) -> (
    chrono::NaiveDate,
    chrono::NaiveDate,
    i64,
    i64,
    i64,
    chrono::NaiveDate,
) {
    let now = chrono::DateTime::from_timestamp_millis(now_ms)
        .unwrap_or_else(chrono::Utc::now)
        .with_timezone(&chrono::Local);
    let today = now.date_naive();
    let start =
        chrono::NaiveDate::from_ymd_opt(now.year(), now.month(), 1).unwrap_or(today);
    let (next_year, next_month) = if now.month() == 12 {
        (now.year() + 1, 1)
    } else {
        (now.year(), now.month() + 1)
    };
    let next_start =
        chrono::NaiveDate::from_ymd_opt(next_year, next_month, 1).unwrap_or(start);
    let end = next_start.pred_opt().unwrap_or(start);
    let total_days = (end - start).num_days() + 1;
    let elapsed_days = (today - start).num_days() + 1;
    let remaining_days = total_days - elapsed_days;
    (start, end, total_days, elapsed_days, remaining_days, today)
}

/// pace：按本地自然月的线性外推判断「按当前速度会不会在月底前撞线」。
///
/// - 只基于网关共享账本的**本月已用**与供应商预算（`quota.budget`），无数据时不估算；
/// - `available=false` 时数值字段为 `null`（UI 显示 `—`），`reason` 说明原因；
/// - 与 `usage_stats::forecast` 同口径：已用 ÷ 已过天数，再按剩余天数外推。
pub fn compute_pace(used: f64, budget: Option<f64>, ledger_found: bool, now_ms: i64) -> Value {
    let (start, end, total_days, elapsed_days, remaining_days, today) =
        local_month_window(now_ms);
    let mut value = json!({
        "available": false,
        "reason": Value::Null,
        "used": used,
        "budget": budget,
        "cycleStart": start.format("%Y-%m-%d").to_string(),
        "cycleEnd": end.format("%Y-%m-%d").to_string(),
        "totalDays": total_days,
        "elapsedDays": elapsed_days,
        "remainingDays": remaining_days,
        "dailyAvgUsd": Value::Null,
        "projectedUsd": Value::Null,
        "remainingUsd": budget.map(|b| (b - used).max(0.0)),
        "daysToLimit": Value::Null,
        "projectedExceedDate": Value::Null,
        "willExceed": false,
        "message": Value::Null,
        "basis": "pace = 本月已用 ÷ 已过天数 × 剩余天数（本地自然月，与 get_quota_forecast 同口径；只基于网关共享账本，无数据不估算）。",
    });
    let Some(budget) = budget.filter(|value| value.is_finite() && *value > 0.0) else {
        value["reason"] = json!("no_budget");
        value["message"] = json!("未配置预算（quota.budget），无法预测是否提前撞线。");
        return value;
    };
    if !ledger_found {
        value["reason"] = json!("no_data");
        value["message"] =
            json!("无数据：网关账本没有该供应商本月用量（ledgerFound=false），不估算。");
        return value;
    }
    let daily_avg = used.max(0.0) / elapsed_days.max(1) as f64;
    let projected = used + daily_avg * remaining_days.max(0) as f64;
    let will_exceed = used >= budget || projected > budget + 1e-9;
    let mut days_to_limit: Option<i64> = None;
    let mut exceed_date: Option<String> = None;
    if used >= budget {
        days_to_limit = Some(0);
        exceed_date = Some(today.format("%Y-%m-%d").to_string());
    } else if daily_avg > 0.0 {
        let days = ((budget - used) / daily_avg).ceil();
        if days.is_finite() && days >= 0.0 {
            let days = days as i64;
            days_to_limit = Some(days);
            // `days == remaining_days` 也可能 `will_exceed`（投影略超预算，ceil 后仍
            // 等于剩余天数）：此时撞线日就是周期末日，不能留空导致文案出现空日期。
            if days <= remaining_days && will_exceed {
                exceed_date = Some(
                    (today + chrono::Duration::days(days))
                        .format("%Y-%m-%d")
                        .to_string(),
                );
            }
        }
    }
    let message = if used >= budget {
        format!("预算已用尽：已用 ${used:.2} / 预算 ${budget:.2}。")
    } else if will_exceed {
        format!(
            "按当前速度（${daily_avg:.2}/天）将在 {} 提前撞线：预计月底 ${projected:.2}，超预算 ${budget:.2}。",
            exceed_date.clone().unwrap_or_default()
        )
    } else if daily_avg <= 0.0 {
        format!("本月暂无支出（已用 ${used:.2} / 预算 ${budget:.2}），按当前速度不会撞线。")
    } else {
        format!("按当前速度（${daily_avg:.2}/天）月底约 ${projected:.2}，未超预算 ${budget:.2}。")
    };
    value["available"] = json!(true);
    value["dailyAvgUsd"] = json!(daily_avg);
    value["projectedUsd"] = json!(projected);
    value["daysToLimit"] = match days_to_limit {
        Some(days) => json!(days),
        None => Value::Null,
    };
    value["projectedExceedDate"] = match exceed_date {
        Some(date) => json!(date),
        None => Value::Null,
    };
    value["willExceed"] = json!(will_exceed);
    value["message"] = json!(message);
    value
}

// ---------------------------------------------------------------------------
// 告警阈值评估（`quota.alerts[]`）
// ---------------------------------------------------------------------------

/// 按已用百分比评估 `quota.alerts[]`：每条都带 `triggered / usedPct / message / enabled / channel`。
///
/// `used_pct == None` 时仍逐条返回（`triggered=false`）—— 告警配置**不会被静默吞掉**；
/// 是否可评估由调用方在顶层 `alertsEvaluable` / `note` 说明。
pub fn evaluate_alerts(alerts: &[ProviderQuotaAlert], used_pct: Option<f64>) -> Vec<Value> {
    alerts
        .iter()
        .map(|alert| {
            let enabled = alert.enabled.unwrap_or(true);
            let at_pct = alert.at_pct;
            let triggered = enabled && used_pct.map(|pct| pct >= at_pct).unwrap_or(false);
            let message = if triggered {
                Value::String(format!(
                    "额度用量已用 {:.1}%（阈值 {:.1}%）",
                    used_pct.unwrap_or(0.0),
                    at_pct
                ))
            } else {
                Value::Null
            };
            json!({
                "atPct": at_pct,
                "channel": alert.channel.clone().unwrap_or_else(|| "inapp".to_string()),
                "enabled": enabled,
                "usedPct": used_pct,
                "triggered": triggered,
                "message": message,
            })
        })
        .collect()
}

fn any_triggered(alerts: &[Value]) -> bool {
    alerts
        .iter()
        .any(|alert| alert.get("triggered").and_then(Value::as_bool).unwrap_or(false))
}

// ---------------------------------------------------------------------------
// 告警 → 通知中心（`notify::EVENT_QUOTA_ALERT`）：待通知纯函数 + 本地日去重 + 异步派发
// ---------------------------------------------------------------------------

/// 一条**待派发**的额度告警通知（[`plan_alert_notifications`] 的纯数据产物）。
#[derive(Debug, Clone, PartialEq)]
pub struct QuotaAlertNotification {
    /// 供应商 id。
    pub provider_id: String,
    /// 告警阈值（百分比）。
    pub at_pct: f64,
    /// 触发时的已用百分比。
    pub used_pct: f64,
    /// `alert.channel` 原值（评估缺省为 `"inapp"`）。
    pub channel: String,
    /// 通知中心定向目标：`Some(非 inapp 的 alert.channel)`；`None` ⇒ 走全部启用渠道。
    pub target: Option<String>,
    /// 去重键：`{providerId}:{阈值}:{本地日}`（写入 `providers_quota_state.json` 的 `alertNotified.keys`）。
    pub dedup_key: String,
    /// 通知标题（含 provider、阈值百分比、已用百分比）。
    pub title: String,
    /// 通知正文（含 provider 名称 / id、已用 / 预算、阈值）。
    pub body: String,
}

/// 阈值格式化成稳定的键片段：`80` / `72.5`（整数值不带 `.0`，避免 `80` 与 `80.0` 生成两个键）。
fn alert_threshold_key(at_pct: f64) -> String {
    if (at_pct - at_pct.round()).abs() < 1e-9 {
        format!("{}", at_pct.round() as i64)
    } else {
        format!("{at_pct}")
    }
}

/// 已用 / 预算的正文片段（金额统一两位小数；缺预算或缺已用如实写明，不编数）。
fn alert_usage_text(used: Option<f64>, budget: Option<f64>, used_pct: f64) -> String {
    match (used, budget) {
        (Some(used), Some(budget)) => {
            format!("已用 {used:.2} / 预算 {budget:.2}（{used_pct:.1}%）")
        }
        (Some(used), None) => format!("已用 {used:.2}（未配置预算，按已用水位评估；{used_pct:.1}%）"),
        (None, Some(budget)) => format!("预算 {budget:.2}（已用 {used_pct:.1}%）"),
        (None, None) => format!("已用 {used_pct:.1}%"),
    }
}

/// **纯函数**：从 `evaluate_alerts` 的评估结果里挑出「今天还没通知过」的触发告警 → 待派发通知列表。
///
/// - 只挑 `triggered == true` 的条目（未触发 / 已停用的告警不会进入通知）；
/// - 去重键 `{providerId}:{阈值}:{day}` 已在 `already_notified` 里的跳过（同日重复评估 / 周期循环不再刷屏）；
/// - 同一批里重复阈值也只出一条；
/// - `channel`（评估缺省 `"inapp"`）非 `inapp` 才作为定向 `target`。
///
/// 本函数**不读写磁盘、不发通知**，供单测直接验证。
pub fn plan_alert_notifications(
    provider_id: &str,
    provider_name: &str,
    alerts: &[Value],
    budget: Option<f64>,
    used: Option<f64>,
    day: &str,
    already_notified: &[String],
) -> Vec<QuotaAlertNotification> {
    let mut out: Vec<QuotaAlertNotification> = Vec::new();
    let mut seen: Vec<String> = already_notified.to_vec();
    for alert in alerts {
        if !alert.get("triggered").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let Some(at_pct) = alert.get("atPct").and_then(Value::as_f64) else {
            continue;
        };
        // 触发必然意味着可评估 ⇒ `usedPct` 应为数字；缺失时不猜值，直接不通知。
        let Some(used_pct) = alert.get("usedPct").and_then(Value::as_f64) else {
            continue;
        };
        let channel = alert
            .get("channel")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("inapp")
            .to_string();
        let dedup_key = format!("{provider_id}:{}:{day}", alert_threshold_key(at_pct));
        if seen.iter().any(|key| key == &dedup_key) {
            continue;
        }
        seen.push(dedup_key.clone());
        let target = if channel.eq_ignore_ascii_case("inapp") {
            None
        } else {
            Some(channel.clone())
        };
        let name = if provider_name.trim().is_empty() {
            provider_id
        } else {
            provider_name
        };
        let usage = alert_usage_text(used, budget, used_pct);
        let title = format!(
            "额度告警：{name} 已用 {used_pct:.1}%（阈值 {at_pct:.1}%）"
        );
        let body = format!(
            "供应商「{name}」({provider_id}) 额度{usage}，触发阈值 {at_pct:.1}% 告警。"
        );
        out.push(QuotaAlertNotification {
            provider_id: provider_id.to_string(),
            at_pct,
            used_pct,
            channel,
            target,
            dedup_key,
            title,
            body,
        });
    }
    out
}

/// 读状态文件里**当日**已通知过的去重键（`providers.{id}.alertNotified = { day, keys[] }`；跨日视为空）。
fn notified_alert_keys_today(provider_id: &str, day: &str) -> Vec<String> {
    let state = load_state_provider(provider_id);
    let Some(section) = state.get("alertNotified") else {
        return Vec::new();
    };
    if section.get("day").and_then(Value::as_str) != Some(day) {
        return Vec::new();
    }
    section
        .get("keys")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// 写回当日已通知去重键（只保留当日键，最多 64 条）。
fn record_notified_alert_keys(provider_id: &str, day: &str, now_ms: i64, keys: &[String]) {
    let mut kept: Vec<String> = keys.to_vec();
    if kept.len() > 64 {
        kept = kept.split_off(kept.len() - 64);
    }
    record_state(
        provider_id,
        "alertNotified",
        json!({ "day": day, "at": now_ms, "keys": kept }),
    );
}

/// 通知派发器回调：`(title, body, target, fields) -> Option<原因>`。
///
/// 返回 `None` = 已交给通知中心异步派发（调用方记为已通知）；返回 `Some(reason)` =
/// **0 出站跳过**（`disabled` / `event_disabled` / `no_channels` / `no_runtime`），**不得**记为已通知。
type AlertNotifySink<'a> =
    dyn Fn(&str, &str, Option<&str>, Value) -> Option<&'static str> + 'a;

/// 生产派发器：`notify::spawn_async_event_targeted(EVENT_QUOTA_ALERT, …)`（异步，不阻塞当前调用）。
fn default_alert_notify_sink(
    title: &str,
    body: &str,
    target: Option<&str>,
    fields: Value,
) -> Option<&'static str> {
    notify::spawn_async_event_targeted(
        notify::EVENT_QUOTA_ALERT,
        target,
        title.to_string(),
        body.to_string(),
        fields,
    )
}

/// 评估后续：挑出待通知告警、经 `sink` 派发、真正派发成功的键写回状态文件去重。
///
/// 返回摘要（响应里的 `alertNotifications`）：
/// `{ triggered, pending, dispatched, skipped, deduped, day, results: [{ dedupKey, atPct, usedPct, channel, target, status, reason }] }`。
fn dispatch_quota_alert_notifications(
    provider_id: &str,
    provider_name: &str,
    alerts: &[Value],
    budget: Option<f64>,
    used: Option<f64>,
    now_ms: i64,
    sink: &AlertNotifySink<'_>,
) -> Value {
    let day = local_day_key(now_ms);
    let triggered = alerts
        .iter()
        .filter(|alert| alert.get("triggered").and_then(Value::as_bool).unwrap_or(false))
        .count();
    let already = notified_alert_keys_today(provider_id, &day);
    let plans = plan_alert_notifications(
        provider_id,
        provider_name,
        alerts,
        budget,
        used,
        &day,
        &already,
    );
    let mut results: Vec<Value> = Vec::new();
    let mut dispatched_keys: Vec<String> = Vec::new();
    let mut skipped = 0usize;
    for plan in &plans {
        let fields = json!({
            "providerId": provider_id,
            "provider": provider_name,
            "atPct": plan.at_pct,
            "usedPct": plan.used_pct,
            "budget": budget,
            "used": used,
            "channel": plan.channel,
            "day": day,
        });
        match sink(
            &plan.title,
            &plan.body,
            plan.target.as_deref(),
            fields,
        ) {
            None => {
                dispatched_keys.push(plan.dedup_key.clone());
                results.push(json!({
                    "dedupKey": plan.dedup_key,
                    "atPct": plan.at_pct,
                    "usedPct": plan.used_pct,
                    "channel": plan.channel,
                    "target": plan.target,
                    "status": "dispatched",
                    "reason": Value::Null,
                }));
            }
            Some(reason) => {
                skipped += 1;
                results.push(json!({
                    "dedupKey": plan.dedup_key,
                    "atPct": plan.at_pct,
                    "usedPct": plan.used_pct,
                    "channel": plan.channel,
                    "target": plan.target,
                    "status": "skipped",
                    "reason": reason,
                }));
            }
        }
    }
    if !dispatched_keys.is_empty() {
        let mut keys = already;
        for key in &dispatched_keys {
            if !keys.iter().any(|seen| seen == key) {
                keys.push(key.clone());
            }
        }
        record_notified_alert_keys(provider_id, &day, now_ms, &keys);
    }
    let dispatched = dispatched_keys.len();
    json!({
        "triggered": triggered,
        "pending": plans.len(),
        "dispatched": dispatched,
        "skipped": skipped,
        "deduped": triggered.saturating_sub(plans.len()),
        "day": day,
        "results": results,
    })
}

// ---------------------------------------------------------------------------
// 重置前浪费提醒（移植 magpie `provider/quota_alert.go` #720 的 renews 语义）
// ---------------------------------------------------------------------------

/// 窗口重置前多久开始提醒（毫秒）：24 小时。
const RESET_REMINDER_LEAD_MS: i64 = 24 * 3600 * 1000;
/// 已用百分比低于此值才提醒（再高说明没浪费多少）。
const RESET_REMINDER_UNDER_PCT: f64 = 85.0;
/// 同一窗口「同一次重置」的判定容差（毫秒）：两次读数的重置时间差在 10 分钟内视为同一次。
const RESET_REMINDER_SAME_RUN_MS: i64 = 10 * 60 * 1000;
/// 提醒标记保留时长（毫秒）：40 天没再更新的标记清理。
const RESET_REMINDER_KEEP_MS: i64 = 40 * 24 * 3600 * 1000;
/// 提醒标记文件名（`store_dir()/quota_reset_reminders.json`）。
pub const RESET_REMINDER_FILE_NAME: &str = "quota_reset_reminders.json";

/// 一条待派发的重置前提醒。
#[derive(Debug, Clone, PartialEq)]
pub struct ResetReminder {
    pub account_id: String,
    pub window_id: String,
    pub used_pct: f64,
    pub resets_at: i64,
    pub title: String,
    pub body: String,
}

/// 每个窗口上次成功提醒的记录（`{ at, until }`；`until` = 当时看到的 `reset_at`）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResetReminderMark {
    pub at: i64,
    pub until: i64,
}

fn reset_reminder_file() -> PathBuf {
    config::store_dir().join(RESET_REMINDER_FILE_NAME)
}

fn reset_reminder_mark_key(account_id: &str, window_id: &str) -> String {
    format!("{account_id}|{window_id}")
}

/// 小时级短窗口（如 `5h` / `1h` / `hourly`）不提醒：重置太频繁，提醒只会变成噪音
/// （对齐 magpie「短于 24 小时的窗口不提醒」的口径；本仓窗口不带 span，按 id 判）。
fn is_short_window(window_id: &str) -> bool {
    let id = window_id.trim().to_ascii_lowercase();
    if id == "hourly" {
        return true;
    }
    if let Some(num) = id.strip_suffix('h') {
        if let Ok(hours) = num.parse::<i64>() {
            return hours < 24;
        }
    }
    false
}

/// **纯函数**：从账号的额度窗口里挑出「即将重置且大部分额度还没用」的提醒。
///
/// 命中条件（对齐 magpie `dueReminders` 的 renews 分支）：
/// - 窗口不是小时级短窗口，且 `used` / `limit` 都有值、`limit > 0`；
/// - 已用比例 `< 85%`（用得多就不算浪费）；
/// - `reset_at` 在未来 24 小时内（`now_ms < reset_at <= now_ms + 24h`）；
/// - 上次成功提醒记录的重置时间与本次相差 > 10 分钟（同一次重置只提醒一次）。
///
/// 本函数**不读写磁盘、不发通知**，供单测直接验证。
pub fn plan_reset_reminders(
    account_id: &str,
    account_label: &str,
    windows: &[super::upstream_accounts::AccountQuotaWindow],
    marks: &HashMap<String, ResetReminderMark>,
    now_ms: i64,
) -> Vec<ResetReminder> {
    let label = account_label.trim();
    let label = if label.is_empty() { account_id } else { label };
    let mut out = Vec::new();
    for window in windows {
        if is_short_window(&window.id) {
            continue;
        }
        let (Some(used), Some(limit)) = (window.used, window.limit) else {
            continue;
        };
        if !limit.is_finite() || limit <= 0.0 {
            continue;
        }
        let used_pct = (used / limit * 100.0).clamp(0.0, 100.0);
        if used_pct >= RESET_REMINDER_UNDER_PCT {
            continue;
        }
        let Some(reset_at) = window.reset_at else {
            continue;
        };
        if reset_at <= now_ms || reset_at - now_ms > RESET_REMINDER_LEAD_MS {
            continue;
        }
        let key = reset_reminder_mark_key(account_id, &window.id);
        if let Some(prev) = marks.get(&key) {
            if (prev.until - reset_at).abs() <= RESET_REMINDER_SAME_RUN_MS {
                continue;
            }
        }
        let hours = ((reset_at - now_ms) as f64 / 3_600_000.0).max(0.1);
        let window_name = window
            .label
            .clone()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| window.id.clone());
        out.push(ResetReminder {
            account_id: account_id.to_string(),
            window_id: window.id.clone(),
            used_pct,
            resets_at: reset_at,
            title: format!("额度重置提醒：{label} 的「{window_name}」窗口将在 {hours:.1} 小时后重置"),
            body: format!(
                "账号「{label}」({account_id}) 的「{window_name}」窗口只用了 {used_pct:.1}%（低于 {RESET_REMINDER_UNDER_PCT:.0}%），{hours:.1} 小时后重置，剩余额度将作废；请尽快使用或安排任务。"
            ),
        });
    }
    out
}

/// 检查并派发一个账号的重置前提醒；返回本轮**真正送达**（交给通知中心）的条数。
///
/// - 复用 [`notify::EVENT_QUOTA_ALERT`] 事件开关与通知渠道（无新增配置项）；
/// - 只有真正交给通知中心的才记入标记（0 出站跳过不算已提醒，下次刷新可重试）；
/// - 标记落盘到 `store_dir()/quota_reset_reminders.json`（原子写；损坏按空表处理）。
pub fn check_reset_reminders(
    account_id: &str,
    account_label: &str,
    windows: &[super::upstream_accounts::AccountQuotaWindow],
    now_ms: i64,
) -> usize {
    static RESET_REMINDER_LOCK: Mutex<()> = Mutex::new(());
    let path = reset_reminder_file();
    let _guard = RESET_REMINDER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut marks: HashMap<String, ResetReminderMark> = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let before = marks.clone();
    let plans = plan_reset_reminders(account_id, account_label, windows, &marks, now_ms);
    marks.retain(|_, mark| now_ms.saturating_sub(mark.at) <= RESET_REMINDER_KEEP_MS);
    let mut dispatched = 0usize;
    for plan in &plans {
        let fields = json!({
            "kind": "resetReminder",
            "accountId": plan.account_id,
            "window": plan.window_id,
            "usedPct": plan.used_pct,
            "resetsAt": plan.resets_at,
            "leadHours": RESET_REMINDER_LEAD_MS / 3_600_000,
        });
        if default_alert_notify_sink(&plan.title, &plan.body, None, fields).is_none() {
            dispatched += 1;
            marks.insert(
                reset_reminder_mark_key(&plan.account_id, &plan.window_id),
                ResetReminderMark {
                    at: now_ms,
                    until: plan.resets_at,
                },
            );
        }
    }
    if marks != before {
        if let Some(parent) = path.parent() {
            let _ = config::ensure_private_dir(parent);
        }
        if let Err(error) = super::state_store::write_json_atomic(&path, &marks) {
            eprintln!("[providers_quota] 写入重置提醒标记失败：{error}");
        }
    }
    dispatched
}

// ---------------------------------------------------------------------------
// 网关共享预算账本（`key_budgets.json`）只读视图
// ---------------------------------------------------------------------------

/// 账本里某个作用域键的水位（只读）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LedgerSpend {
    /// 账本里是否存在该键（`false` ⇒ 以下均为 0，且不代表「真的花了 0」）。
    pub found: bool,
    pub spent_today: f64,
    pub spent_this_month: f64,
}

fn ledger_file() -> PathBuf {
    region::gateway_config_file().with_file_name("key_budgets.json")
}

fn read_ledger_spend(scope: &str, key_id: &str, now_ms: i64) -> LedgerSpend {
    read_ledger_spend_from(&ledger_file(), scope, key_id, now_ms)
}

/// 读 `key_budgets.json` 里 `{scope}:{key_id}` 条目，并按 `key_budget.rs` 同口径做周期滚动：
/// `dayKey != 当日` ⇒ 今日 0；`monthKey != 当月` ⇒ 本月 0。
pub fn read_ledger_spend_from(
    path: &Path,
    scope: &str,
    key_id: &str,
    now_ms: i64,
) -> LedgerSpend {
    let Ok(text) = std::fs::read_to_string(path) else {
        return LedgerSpend::default();
    };
    let Ok(file) = serde_json::from_str::<Value>(&text) else {
        return LedgerSpend::default();
    };
    let scope = scope.trim();
    let ledger_key = if scope.is_empty() {
        key_id.to_string()
    } else {
        format!("{scope}:{key_id}")
    };
    let Some(entry) = file.get("keys").and_then(|keys| keys.get(&ledger_key)) else {
        return LedgerSpend::default();
    };
    let day_key = local_day_key(now_ms);
    let month_key = local_month_key(now_ms);
    let same_day = entry.get("dayKey").and_then(Value::as_str) == Some(day_key.as_str());
    let same_month = entry.get("monthKey").and_then(Value::as_str) == Some(month_key.as_str());
    LedgerSpend {
        found: true,
        spent_today: if same_day {
            entry
                .get("spentDailyUsd")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
        } else {
            0.0
        },
        spent_this_month: if same_month {
            entry
                .get("spentMonthlyUsd")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
        } else {
            0.0
        },
    }
}

const LEDGER_NOTE: &str = "已用 = 网关共享账本 key_budgets.json 的 provider:{id} 作用域本月/今日美元水位（周期滚动同 key_budget.rs；网关中继成功回包后汇总写入该作用域）。账本无该作用域条目时 used=0 且 ledgerFound=false（该供应商尚未经网关产生计费用量，不估算）。";

/// `usage_probe` 的口径说明（随响应一起返回，便于 UI 原样展示）。
const USAGE_METHOD_TEXT: &str = "口径：已用（本月/今日）= 网关共享账本 key_budgets.json 的 provider:{id} 作用域美元水位（无条目 ⇒ 0 且 ledgerFound=false，不估算）；余额 = 配置了 quota.balanceProbe 时实时探测的结果（未配置则为 null）；预算与告警按账本 usedPct 评估。";

// ---------------------------------------------------------------------------
// ① providers_balance_probe —— 通用余额探测
// ---------------------------------------------------------------------------

fn build_probe_url(probe: &ProviderBalanceProbe, record: &ProviderRecord) -> Result<String, String> {
    let path = probe.path.as_deref().map(str::trim).unwrap_or("");
    if path.starts_with("http://") || path.starts_with("https://") {
        return Ok(path.to_string());
    }
    let base = probe
        .url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| record.base_url.trim().to_string());
    if base.is_empty() {
        return Err(
            "未配置余额探测 URL（quota.balanceProbe.url）且供应商没有 baseUrl".to_string(),
        );
    }
    if !(base.starts_with("http://") || base.starts_with("https://")) {
        return Err(format!("余额探测 URL 必须是 http(s) URL：{base}"));
    }
    if path.is_empty() {
        Ok(base)
    } else {
        Ok(format!(
            "{}/{}",
            base.trim_end_matches('/'),
            path.trim_start_matches('/')
        ))
    }
}

/// 按 `quota.balanceProbe.auth` 追加鉴权头：缺省 / `bearer` ⇒ `Authorization: Bearer`；
/// `x-api-key`（含 `api-key` / `apikey`）⇒ `x-api-key`；`none` ⇒ 不加；`header:<Name>` ⇒ 自定义头。
fn apply_probe_auth(headers: &mut Vec<(String, String)>, auth: Option<&str>, token: &str) {
    let auth = auth.map(str::trim).unwrap_or("");
    if auth.eq_ignore_ascii_case("none") || token.is_empty() {
        return;
    }
    if auth.eq_ignore_ascii_case("x-api-key")
        || auth.eq_ignore_ascii_case("api-key")
        || auth.eq_ignore_ascii_case("apikey")
    {
        headers.push(("x-api-key".to_string(), token.to_string()));
    } else if let Some(name) = auth.strip_prefix("header:") {
        let name = name.trim();
        if name.is_empty() {
            headers.push(("Authorization".to_string(), format!("Bearer {token}")));
        } else {
            headers.push((name.to_string(), token.to_string()));
        }
    } else {
        headers.push(("Authorization".to_string(), format!("Bearer {token}")));
    }
}

const BALANCE_KEYS: &[&str] = &[
    "balance",
    "total_balance",
    "totalBalance",
    "remaining",
    "remaining_balance",
    "remainingBalance",
    "available_balance",
    "availableBalance",
    "total_available",
    "total_available_usd",
    "totalBalanceUsd",
    "credits",
    "amount",
    "balance_usd",
];

/// 宽容解析余额（纯函数）：常见字段 → `hard_limit_usd - total_usage` → `balance_infos[]` → 嵌套 `data / result / response`。
pub fn parse_balance_amount(value: &Value) -> Option<f64> {
    if let Some(number) = value.as_f64() {
        return Some(number).filter(|n| n.is_finite());
    }
    if let Some(text) = value.as_str() {
        if let Ok(number) = text.trim().replace(',', "").parse::<f64>() {
            return Some(number).filter(|n| n.is_finite());
        }
    }
    let object = value.as_object()?;
    for key in BALANCE_KEYS {
        if let Some(found) = object.get(*key).and_then(parse_balance_amount) {
            return Some(found);
        }
    }
    // OpenAI billing：`{ hard_limit_usd, total_usage }` ⇒ 余额 = 额度 - 已用（不小于 0）。
    if let (Some(limit), Some(usage)) = (
        object.get("hard_limit_usd").and_then(parse_balance_amount),
        object.get("total_usage").and_then(parse_balance_amount),
    ) {
        return Some((limit - usage).max(0.0));
    }
    // DeepSeek 等：`balance_infos: [{ total_balance: "12.3" }]`，取首条可解析项。
    if let Some(items) = object.get("balance_infos").and_then(Value::as_array) {
        for item in items {
            if let Some(found) = parse_balance_amount(item) {
                return Some(found);
            }
        }
    }
    for nested in ["data", "result", "response"] {
        if let Some(found) = object.get(nested).and_then(parse_balance_amount) {
            return Some(found);
        }
    }
    None
}

fn extract_currency(value: &Value) -> Option<String> {
    let candidates = [
        value.get("currency"),
        value.get("unit"),
        value.get("data").and_then(|d| d.get("currency")),
        value.get("data").and_then(|d| d.get("unit")),
    ];
    candidates
        .into_iter()
        .flatten()
        .find_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string))
}

struct BalanceTarget {
    key_id: String,
    masked_key: String,
    token: String,
}

/// 构造探测目标：`keyOwnBalances=true` ⇒ 池内每个启用 Key 各一个目标（空池回退 `apiKey`，
/// 再回退 `balanceProbe.token`）；否则只有一个目标（`token` 优先，回退 `apiKey`）。
fn balance_targets(record: &ProviderRecord, probe: &ProviderBalanceProbe) -> (Vec<BalanceTarget>, bool) {
    let token_override = probe
        .token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let per_key = probe.key_own_balances.unwrap_or(false);
    if per_key {
        let mut targets = Vec::new();
        for (index, key) in record.keys.iter().enumerate() {
            let raw = key.api_key.trim();
            if !key.enabled || raw.is_empty() {
                continue;
            }
            let key_id = key
                .id
                .clone()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| key.name.clone().filter(|s| !s.trim().is_empty()))
                .unwrap_or_else(|| format!("key-{}", index + 1));
            targets.push(BalanceTarget {
                key_id,
                masked_key: providers::mask_secret(raw),
                token: raw.to_string(),
            });
        }
        if targets.is_empty() {
            let raw = record.api_key.trim();
            if !raw.is_empty() {
                targets.push(BalanceTarget {
                    key_id: "main".to_string(),
                    masked_key: providers::mask_secret(raw),
                    token: raw.to_string(),
                });
            } else if let Some(token) = token_override {
                targets.push(BalanceTarget {
                    masked_key: providers::mask_secret(&token),
                    token,
                    key_id: "token".to_string(),
                });
            }
        }
        (targets, true)
    } else {
        let raw = token_override
            .as_deref()
            .unwrap_or_else(|| record.api_key.trim())
            .to_string();
        if raw.is_empty() {
            return (Vec::new(), false);
        }
        let key_id = if token_override.is_some() {
            "token".to_string()
        } else {
            "main".to_string()
        };
        let masked_key = providers::mask_secret(&raw);
        (
            vec![BalanceTarget {
                key_id,
                masked_key,
                token: raw,
            }],
            false,
        )
    }
}

fn probe_balance_one(
    transport: &dyn QuotaTransport,
    probe: &ProviderBalanceProbe,
    record: &ProviderRecord,
    target: &BalanceTarget,
) -> Value {
    let url = match build_probe_url(probe, record) {
        Ok(url) => url,
        Err(message) => {
            return json!({
                "keyId": target.key_id,
                "key": target.masked_key,
                "ok": false,
                "error": message,
            });
        }
    };
    let method = probe
        .method
        .as_deref()
        .map(|m| m.trim().to_ascii_uppercase())
        .filter(|m| m == "GET" || m == "POST")
        .unwrap_or_else(|| "GET".to_string());
    let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
    apply_probe_auth(&mut headers, probe.auth.as_deref(), &target.token);
    let body = if method == "POST" {
        Some("{}".to_string())
    } else {
        None
    };
    let request = QuotaHttpRequest {
        method: method.clone(),
        url: url.clone(),
        headers,
        body,
    };
    let response = match transport.send(&request) {
        Ok(response) => response,
        Err(error) => {
            return json!({
                "keyId": target.key_id,
                "key": target.masked_key,
                "ok": false,
                "url": url,
                "error": format!("余额探测请求失败：{error}"),
            });
        }
    };
    let secrets = vec![target.token.clone()];
    if !(200..=299).contains(&response.status) {
        let snippet = http::redact_known_secrets(
            &truncate_chars(&response.body, BODY_SNIPPET_CHARS),
            &secrets,
        );
        return json!({
            "keyId": target.key_id,
            "key": target.masked_key,
            "ok": false,
            "status": response.status,
            "url": url,
            "latencyMs": response.latency_ms,
            "error": format!("余额探测失败: HTTP {} {}", response.status, snippet.trim()),
        });
    }
    let parsed: Value = serde_json::from_str(&response.body).unwrap_or(Value::Null);
    match parse_balance_amount(&parsed) {
        Some(amount) => json!({
            "keyId": target.key_id,
            "key": target.masked_key,
            "ok": true,
            "status": response.status,
            "url": url,
            "amount": amount,
            "currency": extract_currency(&parsed),
            "latencyMs": response.latency_ms,
        }),
        None => json!({
            "keyId": target.key_id,
            "key": target.masked_key,
            "ok": false,
            "status": response.status,
            "url": url,
            "latencyMs": response.latency_ms,
            "error": "余额探测响应未能解析出余额（支持 balance / total_balance / totalBalance / remaining / available_balance / credits / amount / total_available / balance_infos[] / hard_limit_usd-total_usage）",
        }),
    }
}

/// 宿主入口：`providers_balance_probe`。payload：`{ id }`（或 `{ providerId }` / `{ provider: { id } }`）。
pub fn balance_probe(payload: Value) -> Result<Value, String> {
    balance_probe_with(&payload, default_transport(), config::now_ms())
}

/// 可注入传输版本（离线测试直接传假传输 / 本地 mock）。
pub fn balance_probe_with(
    payload: &Value,
    transport: &dyn QuotaTransport,
    now_ms: i64,
) -> Result<Value, String> {
    balance_probe_with_notifier(payload, transport, now_ms, &default_alert_notify_sink)
}

/// 可注入传输 + 可注入告警通知派发器（离线测试用假派发器记录派发、不发任何外网）。
pub fn balance_probe_with_notifier<F>(
    payload: &Value,
    transport: &dyn QuotaTransport,
    now_ms: i64,
    notify_sink: &F,
) -> Result<Value, String>
where
    F: Fn(&str, &str, Option<&str>, Value) -> Option<&'static str>,
{
    let id = payload_provider_id(payload)?;
    let record = load_record(&id)?;
    let quota = record.quota.clone().unwrap_or_default();
    let Some(probe) = quota.balance_probe.clone() else {
        return Ok(json!({
            "ok": false,
            "providerId": id,
            "reason": "balance_not_configured",
            "message": "该供应商未配置「余额探测」(quota.balanceProbe)",
            "at": now_ms,
        }));
    };
    // 配置了 url/path 且是非法 URL：直接报错（配置错误应显式，不当作探测失败）。
    if let Some(url) = probe
        .url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(format!("quota.balanceProbe.url 必须是 http(s) URL：{url}"));
        }
    }
    let (targets, per_key) = balance_targets(&record, &probe);
    if targets.is_empty() {
        let state = json!({
            "at": now_ms,
            "ok": false,
            "reason": "no_key",
            "message": "没有可用于余额探测的 Key（keys[] 为空且 apiKey 为空，quota.balanceProbe.token 也未配置）",
        });
        record_state(&id, "balance", state.clone());
        return Ok(json!({
            "ok": false,
            "providerId": id,
            "reason": "no_key",
            "message": "没有可用于余额探测的 Key（keys[] 为空且 apiKey 为空，quota.balanceProbe.token 也未配置）",
            "at": now_ms,
            "state": state,
        }));
    }
    let items: Vec<Value> = targets
        .iter()
        .map(|target| probe_balance_one(transport, &probe, &record, target))
        .collect();
    let ok = items
        .iter()
        .any(|item| item.get("ok").and_then(Value::as_bool).unwrap_or(false));
    // 总余额：全部条目成功才求和（部分成功时不把部分值冒充总额）。
    let all_ok = items
        .iter()
        .all(|item| item.get("ok").and_then(Value::as_bool).unwrap_or(false));
    let total_amount: Option<f64> = if ok && all_ok {
        Some(
            items
                .iter()
                .filter_map(|item| item.get("amount").and_then(Value::as_f64))
                .sum(),
        )
    } else {
        items
            .iter()
            .find(|item| item.get("ok").and_then(Value::as_bool).unwrap_or(false))
            .and_then(|item| item.get("amount").and_then(Value::as_f64))
    };
    // 告警：`budget` 视作额度基数，`usedPct = (budget - 余额) / budget × 100`（预算未配置则不可评估）。
    let budget = quota.budget.filter(|b| b.is_finite() && *b > 0.0);
    let used_pct = match (budget, total_amount) {
        (Some(budget), Some(amount)) => Some(((budget - amount) / budget * 100.0).clamp(0.0, 100.0)),
        _ => None,
    };
    let alerts = evaluate_alerts(&quota.alerts, used_pct);
    let triggered = any_triggered(&alerts);
    // 已用（按预算口径）= budget - 余额；未配置预算则不可评估（也不通知）。
    let used_amount = budget.zip(total_amount).map(|(b, a)| (b - a).max(0.0));
    let alert_notifications = dispatch_quota_alert_notifications(
        &id,
        &record.name,
        &alerts,
        budget,
        used_amount,
        now_ms,
        notify_sink,
    );
    let masked_items: Vec<Value> = items
        .iter()
        .map(|item| {
            let mut clone = item.clone();
            if let Some(object) = clone.as_object_mut() {
                object.remove("raw");
            }
            clone
        })
        .collect();
    let state = json!({
        "at": now_ms,
        "ok": ok,
        "perKey": per_key,
        "amount": total_amount,
        "usedPct": used_pct,
        "items": masked_items,
        "alerts": alerts,
        "triggered": triggered,
        "alertNotifications": alert_notifications,
    });
    record_state(&id, "balance", state.clone());
    Ok(json!({
        "ok": ok,
        "providerId": id,
        "available": ok,
        "perKey": per_key,
        "items": masked_items,
        "amount": total_amount,
        "usedPct": used_pct,
        "alerts": alerts,
        "triggered": triggered,
        "alertNotifications": alert_notifications,
        "alertsEvaluable": used_pct.is_some(),
        "at": now_ms,
        "state": state,
    }))
}

// ---------------------------------------------------------------------------
// ② providers_usage_probe —— 用量探测（口径见模块头）
// ---------------------------------------------------------------------------

/// 宿主入口：`providers_usage_probe`。
pub fn usage_probe(payload: Value) -> Result<Value, String> {
    usage_probe_with(&payload, default_transport(), config::now_ms())
}

/// 可注入传输版本。
///
/// 口径：本月 / 今日美元 = 网关共享账本 `key_budgets.json` 的 `provider:{id}` 作用域；
/// 配置了 `quota.balanceProbe` 时先实时探一次余额（复用 [`balance_probe_with`]，其状态写回 `balance`），
/// 结果挂在 `balance` 字段；告警按账本 `usedPct`（`budget` 为基数）评估。
pub fn usage_probe_with(
    payload: &Value,
    transport: &dyn QuotaTransport,
    now_ms: i64,
) -> Result<Value, String> {
    usage_probe_with_notifier(payload, transport, now_ms, &default_alert_notify_sink)
}

/// 可注入传输 + 可注入告警通知派发器版本。
pub fn usage_probe_with_notifier<F>(
    payload: &Value,
    transport: &dyn QuotaTransport,
    now_ms: i64,
    notify_sink: &F,
) -> Result<Value, String>
where
    F: Fn(&str, &str, Option<&str>, Value) -> Option<&'static str>,
{
    let id = payload_provider_id(payload)?;
    let record = load_record(&id)?;
    let quota = record.quota.clone().unwrap_or_default();
    let balance = if quota.balance_probe.is_some() {
        Some(
            match balance_probe_with_notifier(payload, transport, now_ms, notify_sink) {
                Ok(value) => value,
                Err(error) => json!({ "ok": false, "error": error }),
            },
        )
    } else {
        None
    };
    let spend = read_ledger_spend(LEDGER_SCOPE_PROVIDER, &id, now_ms);
    let budget = quota.budget.filter(|b| b.is_finite() && *b > 0.0);
    let used = spend.spent_this_month;
    let used_pct = budget.map(|b| used / b * 100.0);
    let alerts = evaluate_alerts(&quota.alerts, used_pct);
    let triggered = any_triggered(&alerts);
    // 去重键与内嵌 balance_probe 共用同一 provider 同日状态：balance 先通知过的阈值这里不会再发。
    let alert_notifications = dispatch_quota_alert_notifications(
        &id,
        &record.name,
        &alerts,
        budget,
        Some(used),
        now_ms,
        notify_sink,
    );
    let state = json!({
        "at": now_ms,
        "usedToday": spend.spent_today,
        "usedThisMonth": used,
        "ledgerFound": spend.found,
        "budget": budget,
        "usedPct": used_pct,
        "triggered": triggered,
        "alertNotifications": alert_notifications,
    });
    record_state(&id, "usage", state.clone());
    let provider_state = load_state_provider(&id);
    let quota_state = derive_quota_state(
        provider_credential_found(&record),
        &provider_state,
        now_ms,
    );
    let pace = compute_pace(used, budget, spend.found, now_ms);
    let note = LEDGER_NOTE.replace("{id}", &id);
    Ok(json!({
        "ok": true,
        "providerId": id,
        "method": USAGE_METHOD_TEXT.replace("{id}", &id),
        "usedToday": spend.spent_today,
        "usedThisMonth": used,
        "ledgerFound": spend.found,
        "ledgerScope": format!("{LEDGER_SCOPE_PROVIDER}:{id}"),
        "budget": budget,
        "remaining": budget.map(|b| (b - used).max(0.0)),
        "usedPct": used_pct,
        "exceeded": budget.map(|b| used >= b).unwrap_or(false),
        "balanceProbed": balance.is_some(),
        "balance": balance,
        "alerts": alerts,
        "triggered": triggered,
        "alertNotifications": alert_notifications,
        "quotaState": quota_state,
        "pace": pace,
        "note": note,
        "at": now_ms,
        "state": state,
    }))
}

// ---------------------------------------------------------------------------
// ③ providers_budget_status —— 预算状态（已用 / 上限 / 余量 / 是否超限）
// ---------------------------------------------------------------------------

fn cap_for_key(caps: &std::collections::BTreeMap<String, f64>, key_id: &str) -> Option<f64> {
    caps.get(key_id).copied().or_else(|| {
        caps.iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key_id))
            .map(|(_, cap)| *cap)
    })
}

/// 宿主入口：`providers_budget_status`。payload：`{ id }`。
/// 只读（不改 `balance` / `usage` 等观测状态；阈值触发且真正派发通知时只写当日的
/// `alertNotified` 去重键）。
pub fn budget_status(payload: Value) -> Result<Value, String> {
    budget_status_with(&payload, config::now_ms())
}

/// 纯计算版本（`now_ms` 注入，便于单测）。
pub fn budget_status_with(payload: &Value, now_ms: i64) -> Result<Value, String> {
    budget_status_with_notifier(payload, now_ms, &default_alert_notify_sink)
}

/// 纯计算 + 可注入告警通知派发器版本（离线测试用）。
pub fn budget_status_with_notifier<F>(
    payload: &Value,
    now_ms: i64,
    notify_sink: &F,
) -> Result<Value, String>
where
    F: Fn(&str, &str, Option<&str>, Value) -> Option<&'static str>,
{
    let id = payload_provider_id(payload)?;
    let record = load_record(&id)?;
    let quota = record.quota.clone().unwrap_or_default();
    let budget = quota.budget.filter(|b| b.is_finite() && *b > 0.0);

    let provider_spend = read_ledger_spend(LEDGER_SCOPE_PROVIDER, &id, now_ms);
    let used = provider_spend.spent_this_month;
    let budget_exceeded = budget.map(|b| used >= b).unwrap_or(false);
    let used_pct = budget.map(|b| used / b * 100.0);

    let mut keys_out: Vec<Value> = Vec::new();
    let mut matched_caps: Vec<String> = Vec::new();
    let mut max_key_pct: Option<f64> = None;
    let mut any_key_exceeded = false;

    for (index, key) in record.keys.iter().enumerate() {
        let key_id = key
            .id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| key.name.clone().filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| format!("key-{}", index + 1));
        let cap = cap_for_key(&quota.key_spend_caps, &key_id).or(key.spend_cap);
        let spend = read_ledger_spend(
            LEDGER_SCOPE_PROVIDER,
            &format!("{id}:{key_id}"),
            now_ms,
        );
        if cap.is_some() {
            matched_caps.push(key_id.to_ascii_lowercase());
        }
        let spent = spend.spent_this_month;
        let key_pct = cap.filter(|c| *c > 0.0).map(|c| spent / c * 100.0);
        let exceeded = cap.map(|c| c > 0.0 && spent >= c).unwrap_or(false);
        if let Some(pct) = key_pct {
            max_key_pct = Some(max_key_pct.map_or(pct, |current| current.max(pct)));
        }
        any_key_exceeded |= exceeded;
        keys_out.push(json!({
            "keyId": key_id,
            "keyFound": true,
            "key": providers::mask_secret(&key.api_key),
            "cap": cap,
            "spent": spent,
            "spentToday": spend.spent_today,
            "ledgerFound": spend.found,
            "remaining": cap.map(|c| (c - spent).max(0.0)),
            "usedPct": key_pct,
            "exceeded": exceeded,
        }));
    }
    // 配置了封顶但池内找不到对应 Key（或池为空）：照样列出，`keyFound=false`，spent 取账本。
    for (cap_key, cap) in &quota.key_spend_caps {
        if matched_caps.iter().any(|seen| seen == &cap_key.to_ascii_lowercase()) {
            continue;
        }
        let spend = read_ledger_spend(
            LEDGER_SCOPE_PROVIDER,
            &format!("{id}:{cap_key}"),
            now_ms,
        );
        let spent = spend.spent_this_month;
        let key_pct = (*cap > 0.0).then(|| spent / *cap * 100.0);
        let exceeded = *cap > 0.0 && spent >= *cap;
        if let Some(pct) = key_pct {
            max_key_pct = Some(max_key_pct.map_or(pct, |current| current.max(pct)));
        }
        any_key_exceeded |= exceeded;
        keys_out.push(json!({
            "keyId": cap_key,
            "keyFound": false,
            "key": Value::Null,
            "cap": cap,
            "spent": spent,
            "spentToday": spend.spent_today,
            "ledgerFound": spend.found,
            "remaining": (*cap - spent).max(0.0),
            "usedPct": key_pct,
            "exceeded": exceeded,
        }));
    }

    let alert_basis = used_pct.or(max_key_pct);
    let alerts = evaluate_alerts(&quota.alerts, alert_basis);
    let triggered = any_triggered(&alerts);
    // 通知正文的「已用 / 预算」用 provider 级水位；告警评估基准（可能来自 Key 封顶）见 alertsBasis。
    let alert_notifications = dispatch_quota_alert_notifications(
        &id,
        &record.name,
        &alerts,
        budget,
        Some(used),
        now_ms,
        notify_sink,
    );
    let note = LEDGER_NOTE.replace("{id}", &id);
    let state = load_state_provider(&id);
    let quota_state = derive_quota_state(provider_credential_found(&record), &state, now_ms);
    let pace = compute_pace(used, budget, provider_spend.found, now_ms);
    Ok(json!({
        "ok": true,
        "providerId": id,
        "budget": budget,
        "used": used,
        "usedToday": provider_spend.spent_today,
        "remaining": budget.map(|b| (b - used).max(0.0)),
        "usedPct": used_pct,
        "exceeded": budget_exceeded || any_key_exceeded,
        "budgetExceeded": budget_exceeded,
        "keyExceeded": any_key_exceeded,
        "keys": keys_out,
        "ledgerFound": provider_spend.found,
        "ledgerScope": format!("{LEDGER_SCOPE_PROVIDER}:{id}"),
        "alerts": alerts,
        "alertsBasis": alert_basis,
        "triggered": triggered,
        "alertNotifications": alert_notifications,
        "quotaState": quota_state,
        "pace": pace,
        "note": note,
        "state": state,
        "at": now_ms,
    }))
}

// ---------------------------------------------------------------------------
// ④ providers_models_refresh —— 拉取并写回模型目录
// ---------------------------------------------------------------------------

/// 宿主入口：`providers_models_refresh`。payload：`{ id }`。
pub fn models_refresh(payload: Value) -> Result<Value, String> {
    models_refresh_with(&payload, default_transport(), config::now_ms())
}

/// 可注入传输版本。
///
/// 流程与 `providers::models` 同口径：候选 URL（`modelsUrl` 优先，否则按 `apiFormat` + `baseUrl` 推导）
/// 逐个尝试，404/405 换下一个，其它非 2xx 直接归因；200 用 `parse_models_response` 解析，
/// 再按 `catalog`（`apply_catalog_to_models`）或 `modelFilters`（`apply_model_filters`）过滤，
/// 最后 `providers::set_models` 写回台账并记录状态。
pub fn models_refresh_with(
    payload: &Value,
    transport: &dyn QuotaTransport,
    now_ms: i64,
) -> Result<Value, String> {
    let id = payload_provider_id(payload)?;
    let record = load_record(&id)?;
    let candidates = providers::models_url_candidates_for_format(
        &record.base_url,
        record.models_url.as_deref(),
        &record.api_format,
    );
    if candidates.is_empty() {
        return Ok(json!({
            "ok": false,
            "providerId": id,
            "models": [],
            "count": 0,
            "message": "缺少 Base URL，无法抓取模型",
            "at": now_ms,
        }));
    }
    let api_key = record.api_key.trim();
    let include_non_chat = record.include_non_chat_models.unwrap_or(false);
    let secrets = record_secrets(&record);
    let mut last_error: Option<String> = None;
    let mut fetched: Option<(String, Vec<String>)> = None;

    for url in &candidates {
        let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
        headers.extend(model_auth_headers(&record.api_format, api_key));
        append_record_request_options(&mut headers, &record);
        let request = QuotaHttpRequest {
            method: "GET".to_string(),
            url: url.clone(),
            headers,
            body: None,
        };
        let response = match transport.send(&request) {
            Ok(response) => response,
            Err(error) => {
                return Ok(json!({
                    "ok": false,
                    "providerId": id,
                    "models": [],
                    "count": 0,
                    "url": url,
                    "message": format!("无法连接：{error}"),
                    "at": now_ms,
                }));
            }
        };
        if (200..=299).contains(&response.status) {
            let parsed: Value = serde_json::from_str(&response.body).unwrap_or(Value::Null);
            let models = providers::parse_models_response(&parsed, include_non_chat);
            fetched = Some((url.clone(), models));
            break;
        }
        let snippet = http::redact_known_secrets(
            &truncate_chars(&response.body, 200),
            &secrets,
        );
        let snippet = snippet.trim();
        if response.status == 404 || response.status == 405 {
            last_error = Some(format!("上游返回 HTTP {}：{snippet}", response.status));
            continue;
        }
        let message = if snippet.is_empty() {
            format!("上游返回 HTTP {}", response.status)
        } else {
            format!("上游返回 HTTP {}：{snippet}", response.status)
        };
        return Ok(json!({
            "ok": false,
            "providerId": id,
            "models": [],
            "count": 0,
            "status": response.status,
            "url": url,
            "message": message,
            "at": now_ms,
        }));
    }

    let Some((source_url, raw_models)) = fetched else {
        return Ok(json!({
            "ok": false,
            "providerId": id,
            "models": [],
            "count": 0,
            "message": last_error.unwrap_or_else(|| "所有模型端点候选均不可用".to_string()),
            "at": now_ms,
        }));
    };
    let models = if record.catalog.is_some() {
        provider_capabilities::apply_catalog_to_models(&record, &raw_models)
    } else {
        providers::apply_model_filters(&raw_models, record.model_filters.as_ref())
    };
    let updated = providers::set_models(&id, &models)?;
    let count = models.len();
    let message = if count == 0 {
        "连接成功，但未从响应中解析到模型列表（响应格式可能不被支持）".to_string()
    } else {
        format!("获取到 {count} 个模型，已写回模型目录")
    };
    let state = json!({
        "at": now_ms,
        "ok": true,
        "count": count,
        "rawCount": raw_models.len(),
        "sourceUrl": source_url,
    });
    record_state(&id, "models", state);
    Ok(json!({
        "ok": true,
        "providerId": id,
        "models": models,
        "count": count,
        "rawCount": raw_models.len(),
        "sourceUrl": source_url,
        "updated": updated.is_some(),
        "message": message,
        "at": now_ms,
    }))
}

// ---------------------------------------------------------------------------
// ⑤ providers_checkin —— 签到（按 quota.checkin + upstream_providers::checkin_plan）
// ---------------------------------------------------------------------------

fn with_timezone_param(url: &str) -> String {
    let separator = if url.contains('?') { '&' } else { '?' };
    format!("{url}{separator}timezone_id=Asia%2FShanghai")
}

/// `mcode` 两步签到协议（与 `upstream_providers::run_minimax_checkin` 同口径，但走可注入传输 +
/// `checkin_plan` 的 URL）：`GET /status?timezone_id=…` → `claimable` 时 `POST /claim?timezone_id=…`。
fn minimax_headers(token: &str, body: &str) -> Vec<(String, String)> {
    use md5::{Digest as _, Md5};
    let ts = chrono::Utc::now().timestamp().to_string();
    let mut hasher = Md5::new();
    hasher.update(format!("{ts}{MINIMAX_SIGN_SECRET}{body}").as_bytes());
    let signature = format!("{:x}", hasher.finalize());
    vec![
        ("Accept".to_string(), "application/json".to_string()),
        ("Authorization".to_string(), format!("Bearer {token}")),
        ("x-timestamp".to_string(), ts),
        ("x-signature".to_string(), signature),
    ]
}

/// 按 `CheckinPlan` 执行 `mcode` 两步签到，返回 `CheckinOutcome`（`status`: claimed / done /
/// claimable / ineligible / inactive / auth / failed）。复用 `upstream_providers` 的解析器。
pub fn run_checkin_with_plan(
    plan: &CheckinPlan,
    token: &str,
    transport: &dyn QuotaTransport,
) -> CheckinOutcome {
    let status_url = with_timezone_param(&plan.status_url);
    let status_request = QuotaHttpRequest {
        method: "GET".to_string(),
        url: status_url,
        headers: minimax_headers(token, ""),
        body: None,
    };
    let status_response = match transport.send(&status_request) {
        Ok(response) => response,
        Err(error) => {
            return CheckinOutcome::new(
                "failed",
                &format!("签到状态请求失败：{error}"),
                None,
                None,
            )
        }
    };
    if !(200..=299).contains(&status_response.status) {
        return CheckinOutcome::new(
            "failed",
            &format!("签到状态查询失败: HTTP {}", status_response.status),
            None,
            None,
        );
    }
    let status_json: Value = match serde_json::from_str(&status_response.body) {
        Ok(value) => value,
        Err(_) => {
            return CheckinOutcome::new("failed", "签到状态响应不是 JSON", None, None)
        }
    };
    let parsed = upstream_providers::parse_minimax_status(&status_json);
    if parsed.status != "claimable" {
        return parsed;
    }
    let Some(claim_url) = plan.claim_url.as_deref() else {
        // 没有领取端点：保留 claimable（可领取但无从领取），不伪造成功。
        return parsed;
    };
    let claim_request = QuotaHttpRequest {
        method: "POST".to_string(),
        url: with_timezone_param(claim_url),
        headers: minimax_headers(token, "{}"),
        body: Some("{}".to_string()),
    };
    let claim_response = match transport.send(&claim_request) {
        Ok(response) => response,
        Err(error) => {
            return CheckinOutcome::new(
                "failed",
                &format!("签到领取请求失败：{error}"),
                None,
                None,
            )
        }
    };
    if !(200..=299).contains(&claim_response.status) {
        return CheckinOutcome::new(
            "failed",
            &format!("签到领取失败: HTTP {}", claim_response.status),
            None,
            None,
        );
    }
    match serde_json::from_str::<Value>(&claim_response.body) {
        Ok(value) => upstream_providers::parse_minimax_claim(&value),
        Err(_) => CheckinOutcome::new("failed", "签到领取响应不是 JSON", None, None),
    }
}

/// Trae 签到报告（`trae::checkin::report_json` 的输出）→ 统一签到摘要（**纯函数**）：
/// `(ok, already, status, message)`。
///
/// - 有任何失败（`failed > 0`）⇒ `ok=false / status="failed"`，`message` 里如实写出成功 / 已签 / 失败 / 跳过计数；
/// - 否则 `totalOk > 0` ⇒ `ok=true / status="claimed"`；
/// - 否则 `already > 0` 或 `skipped` 里有 `checked_today`（今日已签被计划跳过）⇒ `ok=true / already=true / status="done"`；
/// - 其余（全部被跳过：JWT 过期 / 冷却 / 范围过滤等，没签也没失败）⇒ `ok=false / status="ineligible"`。
///
/// 宁可按失败 / 未执行报，也不把「一个都没签成」说成成功。
pub fn summarize_trae_report(report: &Value) -> (bool, bool, &'static str, String) {
    let total = report.get("total").and_then(Value::as_u64).unwrap_or(0);
    let total_ok = report.get("totalOk").and_then(Value::as_i64).unwrap_or(0);
    let already = report.get("already").and_then(Value::as_i64).unwrap_or(0);
    let failed = report.get("failed").and_then(Value::as_i64).unwrap_or(0);
    let skipped = report
        .get("skipped")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let skipped_count = skipped.len();
    let skipped_checked_today = skipped
        .iter()
        .any(|item| item.get("reason").and_then(Value::as_str) == Some("checked_today"));

    if failed > 0 {
        let message = if total_ok > 0 || already > 0 {
            format!(
                "Trae 签到部分失败：成功 {total_ok} · 已签 {already} · 失败 {failed} · 跳过 {skipped_count}"
            )
        } else {
            format!("Trae 签到失败：失败 {failed} · 跳过 {skipped_count}")
        };
        return (false, false, "failed", message);
    }
    if total_ok > 0 {
        return (
            true,
            false,
            "claimed",
            format!("Trae 签到完成：成功 {total_ok} · 已签 {already} · 跳过 {skipped_count}"),
        );
    }
    if already > 0 || skipped_checked_today {
        return (
            true,
            true,
            "done",
            format!("Trae 今日已签到：已签 {already} · 跳过 {skipped_count}"),
        );
    }
    let message = if skipped_count > 0 {
        format!("Trae 签到未执行：{skipped_count} 个账号全部被跳过（今日已签 / 令牌过期 / 冷却 / 范围过滤）")
    } else if total == 0 {
        "Trae 签到未执行：本轮没有可处理的账号".to_string()
    } else {
        format!("Trae 签到未执行：{total} 个账号均未产生签到结果")
    };
    (false, false, "ineligible", message)
}

/// Qoder 周期报告（`qoder::checkin::run_cycle_for` 的输出）→ 统一签到摘要（**纯函数**）：
/// `(ok, already, status, message)`。
///
/// - `failures > 0` ⇒ `ok=false / status="failed"`（部分成功也在 `message` 里如实写出）；
/// - 否则 `okCount > 0`：`progress=true`（真领到）⇒ `ok=true / status="claimed"`；
///   `progress=false`（上游说今日已领 / 未产生新到账）⇒ `ok=true / already=true / status="done"`；
/// - 否则（`okCount == 0`，账号全被标记未开放 / 无可领）⇒ `ok=false / status="ineligible"`。
pub fn summarize_qoder_cycle(cycle: &Value) -> (bool, bool, &'static str, String) {
    let total = cycle.get("total").and_then(Value::as_u64).unwrap_or(0);
    let ok_count = cycle.get("okCount").and_then(Value::as_u64).unwrap_or(0);
    let failures = cycle.get("failures").and_then(Value::as_u64).unwrap_or(0);
    let progress = cycle.get("progress").and_then(Value::as_bool).unwrap_or(false);
    let earned = cycle.get("earned").and_then(Value::as_f64).unwrap_or(0.0);

    if failures > 0 {
        let message = if ok_count > 0 {
            format!("Qoder 签到部分失败：成功 {ok_count} · 失败 {failures} · 到账 {earned:.0}")
        } else {
            format!("Qoder 签到失败：失败 {failures} · 成功 {ok_count}")
        };
        return (false, false, "failed", message);
    }
    if ok_count > 0 {
        if progress {
            return (
                true,
                false,
                "claimed",
                format!("Qoder 签到成功：{ok_count} 个账号，到账 {earned:.0}"),
            );
        }
        return (
            true,
            true,
            "done",
            format!("Qoder 今日已签到：{ok_count} 个账号已领 / 已签，到账 {earned:.0}"),
        );
    }
    (
        false,
        false,
        "ineligible",
        format!("Qoder 本轮没有可签到的账号（共 {total} 个：活动未开放或今日无可领）"),
    )
}

/// 签到关卡 / 无账号的结构化失败（`ok:false` + `reason` + 中文 `message`，写入状态文件；**不伪造成功**）。
fn checkin_refuse(id: &str, reason: &str, message: String, now_ms: i64) -> Result<Value, String> {
    checkin_refuse_with_extra(id, reason, message, now_ms, json!({}))
}

/// 同 [`checkin_refuse`]，额外把 `extra` 字段（如 `platform` / `variant` / `region`）并进状态与响应顶层，
/// 便于事后从 `providers_quota_state.json` 看出是哪条产品线 / 哪个区域失败。
fn checkin_refuse_with_extra(
    id: &str,
    reason: &str,
    message: String,
    now_ms: i64,
    extra: Value,
) -> Result<Value, String> {
    let mut state = json!({
        "at": now_ms,
        "day": local_day_key(now_ms),
        "ok": false,
        "reason": reason,
        "status": "failed",
        "message": message,
    });
    let mut response = json!({
        "ok": false,
        "providerId": id,
        "status": "failed",
        "reason": reason,
        "message": message,
        "at": now_ms,
    });
    if let Some(extra_object) = extra.as_object() {
        if let Some(state_object) = state.as_object_mut() {
            for (key, value) in extra_object {
                state_object.insert(key.clone(), value.clone());
            }
        }
        if let Some(response_object) = response.as_object_mut() {
            for (key, value) in extra_object {
                response_object.insert(key.clone(), value.clone());
            }
        }
    }
    record_state(id, "checkin", state.clone());
    response["state"] = state;
    Ok(response)
}

/// `trae` 签到：委托平台已有入口 `trae::checkin::run_checkin`（`Scope::All`，`variant` 取
/// `payload.variant` / 缺省回落 `TraeVariant::default()`），返回 `report_json` 摘要。
///
/// 账号库为空时直接返回 `ok:false / reason:"no_accounts"`（**不发起任何上游请求**）。
fn checkin_trae(
    id: &str,
    payload: &Value,
    now_ms: i64,
) -> Result<Value, String> {
    let variant = super::trae::handlers::parse_variant_id(
        payload.get("variant").and_then(Value::as_str),
    );
    let variant_name = variant.as_str();
    if super::trae::account::entries_for(variant).is_empty() {
        return checkin_refuse_with_extra(
            id,
            "no_accounts",
            format!(
                "Trae（{variant_name}）账号库为空：请先在 Trae 签到页导入或登录账号后再签到"
            ),
            now_ms,
            json!({ "platform": "trae", "variant": variant_name }),
        );
    }
    let options = super::trae::checkin::CheckinOptions {
        variant,
        scope: super::trae::account::Scope::All,
        user_ids: None,
        skip_checked_in: true,
        skip_expired: true,
        retry: 1,
    };
    let report = block_on_detached("trae-quota-checkin", move || async move {
        let report = super::trae::checkin::run_checkin(options, |_| {}).await;
        super::trae::checkin::report_json(&report)
    })?;
    let (ok, already, status, message) = summarize_trae_report(&report);
    let state = json!({
        "at": now_ms,
        "day": local_day_key(now_ms),
        "ok": ok,
        "status": status,
        "already": already,
        "reason": if ok { Value::Null } else { json!(status) },
        "message": message,
        "platform": "trae",
        "variant": variant_name,
        "report": report,
    });
    record_state(id, "checkin", state.clone());
    Ok(json!({
        "ok": ok,
        "providerId": id,
        "status": status,
        "already": already,
        "message": message,
        "platform": "trae",
        "variant": variant_name,
        "report": report,
        "at": now_ms,
        "state": state,
    }))
}

/// `qoder` 签到：委托平台已有入口 `qoder::checkin::run_cycle_for`（逐账号顺序签到）。
///
/// 区域：`payload.region`（`cn` / `global` 等，宽容解析）优先；未给则按记录 `baseUrl` 的域名
/// 推断（`region_of_domain`，fail-closed）；仍推断不出 ⇒ 默认 `cn`。
/// 账号库为空时直接返回 `ok:false / reason:"no_accounts"`（**不发起任何上游请求**）。
fn checkin_qoder(
    id: &str,
    record: &ProviderRecord,
    payload: &Value,
    now_ms: i64,
) -> Result<Value, String> {
    let region = payload
        .get("region")
        .and_then(Value::as_str)
        .and_then(super::qoder::region::QoderRegion::parse)
        .or_else(|| super::qoder::region::region_of_domain(&record.base_url))
        .unwrap_or(super::qoder::region::QoderRegion::Cn);
    let region_name = region.as_str();
    if super::qoder::account::load_accounts_for(region)
        .accounts
        .is_empty()
    {
        return checkin_refuse_with_extra(
            id,
            "no_accounts",
            format!("Qoder（{region_name}）账号库为空：请先导入或登录 Qoder 账号后再签到"),
            now_ms,
            json!({ "platform": "qoder", "region": region_name }),
        );
    }
    let cycle = block_on_detached("qoder-quota-checkin", move || async move {
        super::qoder::checkin::run_cycle_for(region).await
    })?;
    let (ok, already, status, message) = summarize_qoder_cycle(&cycle);
    let earned = cycle.get("earned").and_then(Value::as_f64);
    let summary = json!({
        "total": cycle.get("total"),
        "okCount": cycle.get("okCount"),
        "failures": cycle.get("failures"),
        "progress": cycle.get("progress"),
        "earned": cycle.get("earned"),
        "retryAtMs": cycle.get("retryAtMs"),
    });
    let state = json!({
        "at": now_ms,
        "day": local_day_key(now_ms),
        "ok": ok,
        "status": status,
        "already": already,
        "reason": if ok { Value::Null } else { json!(status) },
        "message": message,
        "platform": "qoder",
        "region": region_name,
        "earned": earned,
        "summary": summary,
        "report": cycle,
    });
    record_state(id, "checkin", state.clone());
    Ok(json!({
        "ok": ok,
        "providerId": id,
        "status": status,
        "already": already,
        "message": message,
        "platform": "qoder",
        "region": region_name,
        "earned": earned,
        "report": cycle,
        "at": now_ms,
        "state": state,
    }))
}

/// 宿主入口：`providers_checkin`。payload：`{ id, accessToken?, variant?, region? }`
/// （`accessToken` 缺省用记录 `apiKey`，仅 `mcode` 两步协议使用）。
pub fn checkin(payload: Value) -> Result<Value, String> {
    checkin_with(&payload, default_transport(), config::now_ms())
}

/// 可注入传输版本。
///
/// 关卡顺序：① `quota.checkin == true`；② `upstream_providers::checkin_plan(id)` 有返回；
/// ③ 按 id 分派执行器：
/// - `mcode` → 本模块 MiniMax 两步协议（GET status → 可领取则 POST claim），令牌取 payload 或 `apiKey`；
/// - `trae` → `trae::checkin::run_checkin`（`Scope::All`，`variant` 取 `payload.variant` 或默认）；
/// - `qoder` → `qoder::checkin::run_cycle_for`（`region` 取 `payload.region` 或由 `baseUrl` 推断，默认 `cn`）；
/// - 其它计划 id → `checkin_protocol_unsupported`。
///
/// 任一关卡不过 / 无账号 / 缺令牌 ⇒ `ok:false` + `reason` + 中文 `message`，
/// 并把当日结果写进状态文件 —— **不伪造成功**。
pub fn checkin_with(
    payload: &Value,
    transport: &dyn QuotaTransport,
    now_ms: i64,
) -> Result<Value, String> {
    let id = payload_provider_id(payload)?;
    let record = load_record(&id)?;
    let quota = record.quota.clone().unwrap_or_default();

    let refuse = |reason: &str, message: String| -> Result<Value, String> {
        checkin_refuse(&id, reason, message, now_ms)
    };

    if quota.checkin != Some(true) {
        return refuse(
            "checkin_not_enabled",
            "该供应商未开启「自动签到」(quota.checkin)".to_string(),
        );
    }
    let Some(plan) = upstream_providers::checkin_plan(&id) else {
        return refuse(
            "no_checkin_plan",
            format!("供应商「{id}」没有签到计划（upstream_providers::checkin_plan 未命中）"),
        );
    };
    if id == "trae" {
        return checkin_trae(&id, payload, now_ms);
    }
    if id == "qoder" {
        return checkin_qoder(&id, &record, payload, now_ms);
    }
    if id != "mcode" {
        return refuse(
            "checkin_protocol_unsupported",
            format!(
                "供应商「{id}」的签到协议尚未接入本执行器（已接入 mcode / trae / qoder）；该平台请走其专属签到入口"
            ),
        );
    }
    let token = payload
        .get("accessToken")
        .or_else(|| payload.get("token"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            let key = record.api_key.trim();
            if key.is_empty() {
                None
            } else {
                Some(key.to_string())
            }
        });
    let Some(token) = token else {
        return refuse(
            "missing_token",
            "缺少签到令牌（记录 apiKey 为空，payload 也未带 accessToken）".to_string(),
        );
    };

    let outcome = run_checkin_with_plan(&plan, &token, transport);
    let ok = matches!(outcome.status.as_str(), "claimed" | "done");
    let already = outcome.status == "done";
    let state = json!({
        "at": now_ms,
        "day": local_day_key(now_ms),
        "ok": ok,
        "status": outcome.status,
        "already": already,
        "message": outcome.message,
        "reward": outcome.reward,
        "streak": outcome.streak,
    });
    record_state(&id, "checkin", state.clone());
    Ok(json!({
        "ok": ok,
        "providerId": id,
        "status": outcome.status,
        "already": already,
        "message": outcome.message,
        "reward": outcome.reward,
        "streak": outcome.streak,
        "plan": {
            "statusUrl": plan.status_url,
            "claimUrl": plan.claim_url,
        },
        "at": now_ms,
        "state": state,
    }))
}

// ---------------------------------------------------------------------------
// ⑥ providers_warmup_now —— 每日预热（最小可用探测）
// ---------------------------------------------------------------------------

/// 宿主入口：`providers_warmup_now`。payload：`{ id, model? }`（`model` 缺省取记录 `models[0]` / `catalog.picked[0]`）。
pub fn warmup_now(payload: Value) -> Result<Value, String> {
    warmup_now_with(&payload, default_transport(), config::now_ms())
}

/// 可注入传输版本。
///
/// 最小探测：有模型 ⇒ `POST build_stream_endpoint(...)` + `build_stream_body(...)`（1 token 流式 chat）；
/// 无模型 ⇒ `GET` 第一个模型清单候选；2xx 即成功。结果写回状态文件 `warmup`。
pub fn warmup_now_with(
    payload: &Value,
    transport: &dyn QuotaTransport,
    now_ms: i64,
) -> Result<Value, String> {
    let id = payload_provider_id(payload)?;
    let record = load_record(&id)?;
    let quota = record.quota.clone().unwrap_or_default();
    let refuse = |reason: &str, message: String| -> Value {
        let state = json!({
            "at": now_ms,
            "day": local_day_key(now_ms),
            "ok": false,
            "reason": reason,
            "message": message,
        });
        record_state(&id, "warmup", state.clone());
        json!({
            "ok": false,
            "providerId": id,
            "reason": reason,
            "message": message,
            "at": now_ms,
            "state": state,
        })
    };
    if quota.warmup_daily != Some(true) {
        return Ok(refuse(
            "warmup_not_enabled",
            "该供应商未开启「每日预热」(quota.warmupDaily)".to_string(),
        ));
    }

    let model = payload
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| record.models.first().cloned())
        .or_else(|| record.catalog.as_ref().and_then(|catalog| catalog.picked.first().cloned()));
    let api_key = record.api_key.trim();
    let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
    headers.extend(model_auth_headers(&record.api_format, api_key));
    append_record_request_options(&mut headers, &record);

    let (method, url, body, kind, model_used): (&str, String, Option<String>, &str, Option<String>) =
        match model.clone().map(|m| {
            (
                http::build_stream_endpoint(&record.base_url, &record.api_format, Some(&m)),
                m,
            )
        }) {
            Some((Ok(url), m)) => (
                "POST",
                url,
                Some(http::build_stream_body(&record.api_format, &m).to_string()),
                "chat",
                Some(m),
            ),
            _ => {
                let candidates = providers::models_url_candidates_for_format(
                    &record.base_url,
                    record.models_url.as_deref(),
                    &record.api_format,
                );
                let Some(first) = candidates.into_iter().next() else {
                    return Ok(refuse(
                        "warmup_no_endpoint",
                        "缺少 Base URL 且没有可用模型，无法构造预热请求".to_string(),
                    ));
                };
                ("GET", first, None, "models", None)
            }
        };

    let request = QuotaHttpRequest {
        method: method.to_string(),
        url: url.clone(),
        headers,
        body,
    };
    let secrets = record_secrets(&record);
    let response = match transport.send(&request) {
        Ok(response) => response,
        Err(error) => {
            let message = format!("预热请求失败：{error}");
            let state = json!({
                "at": now_ms,
                "day": local_day_key(now_ms),
                "ok": false,
                "kind": kind,
                "model": model_used,
                "url": url,
                "message": message,
            });
            record_state(&id, "warmup", state.clone());
            return Ok(json!({
                "ok": false,
                "providerId": id,
                "kind": kind,
                "model": model_used,
                "url": url,
                "message": message,
                "at": now_ms,
                "state": state,
            }));
        }
    };
    let ok = (200..=299).contains(&response.status);
    let message = if ok {
        format!(
            "预热成功（HTTP {} · {} ms）",
            response.status, response.latency_ms
        )
    } else {
        let snippet = http::redact_known_secrets(
            &truncate_chars(&response.body, BODY_SNIPPET_CHARS),
            &secrets,
        );
        format!("预热失败: HTTP {} {}", response.status, snippet.trim())
    };
    let state = json!({
        "at": now_ms,
        "day": local_day_key(now_ms),
        "ok": ok,
        "status": response.status,
        "kind": kind,
        "model": model_used,
        "url": url,
        "latencyMs": response.latency_ms,
        "message": message,
    });
    record_state(&id, "warmup", state.clone());
    Ok(json!({
        "ok": ok,
        "providerId": id,
        "kind": kind,
        "model": model_used,
        "status": response.status,
        "latencyMs": response.latency_ms,
        "url": url,
        "message": message,
        "at": now_ms,
        "state": state,
    }))
}

// ---------------------------------------------------------------------------
// 按日调度入口（幂等）—— 尚未接入进程内 scheduler，见模块头「调度缺口」
// ---------------------------------------------------------------------------

fn ran_ok_today(provider_state: &Value, key: &str, today: &str) -> bool {
    let Some(entry) = provider_state.get(key) else {
        return false;
    };
    entry.get("day").and_then(Value::as_str) == Some(today)
        && entry.get("ok").and_then(Value::as_bool).unwrap_or(false)
}

/// 按日调度入口：对每个启用且 `quota.warmupDaily=true` / `quota.checkin=true` 的供应商，
/// 若状态文件里「今日已成功」则跳过（**同日幂等**），否则各执行一次。
///
/// **调度缺口**：`schedule.rs::ScheduleTask` / `scheduler::run_scheduled_task` 本波不在改动范围，
/// 因此本函数目前**没有**被进程内定时循环调用；后续把供应商每日任务接进 scheduler 时，
/// 在 `run_scheduled_task` 里加一类任务调用 `providers_quota::run_daily_due(config::now_ms())` 即可。
pub fn run_daily_due(now_ms: i64) -> Value {
    run_daily_due_with(now_ms, default_transport())
}

/// 可注入传输版本（离线测试用）。
pub fn run_daily_due_with(now_ms: i64, transport: &dyn QuotaTransport) -> Value {
    let today = local_day_key(now_ms);
    let mut warmup_results: Vec<Value> = Vec::new();
    let mut checkin_results: Vec<Value> = Vec::new();
    let list = providers::list(Value::Null).unwrap_or(Value::Null);
    let providers_list = list
        .get("providers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for provider in providers_list {
        let Some(id) = provider.get("id").and_then(Value::as_str) else {
            continue;
        };
        if provider.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let quota = provider.get("quota").cloned().unwrap_or(Value::Null);
        let state = load_state_provider(id);
        if quota.get("warmupDaily").and_then(Value::as_bool) == Some(true) {
            if ran_ok_today(&state, "warmup", &today) {
                warmup_results.push(json!({
                    "providerId": id,
                    "skipped": true,
                    "reason": "already_ran_today",
                }));
            } else {
                let result = warmup_now_with(&json!({ "id": id }), transport, now_ms)
                    .unwrap_or_else(|error| json!({ "ok": false, "providerId": id, "error": error }));
                warmup_results.push(result);
            }
        }
        if quota.get("checkin").and_then(Value::as_bool) == Some(true) {
            if ran_ok_today(&state, "checkin", &today) {
                checkin_results.push(json!({
                    "providerId": id,
                    "skipped": true,
                    "reason": "already_ran_today",
                }));
            } else {
                let result = checkin_with(&json!({ "id": id }), transport, now_ms)
                    .unwrap_or_else(|error| json!({ "ok": false, "providerId": id, "error": error }));
                checkin_results.push(result);
            }
        }
    }
    json!({
        "ok": true,
        "day": today,
        "at": now_ms,
        "warmup": warmup_results,
        "checkin": checkin_results,
        "schedulerWired": false,
    })
}

// ---------------------------------------------------------------------------
// 测试（全部离线：假传输 / 127.0.0.1 本地 mock；不触外网）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    struct FnTransport<F>(F);

    impl<F> QuotaTransport for FnTransport<F>
    where
        F: Fn(&QuotaHttpRequest) -> Result<QuotaHttpResponse, String> + Send + Sync,
    {
        fn send(&self, request: &QuotaHttpRequest) -> Result<QuotaHttpResponse, String> {
            (self.0)(request)
        }
    }

    fn ok_response(status: u16, body: impl Into<String>) -> QuotaHttpResponse {
        QuotaHttpResponse {
            status,
            body: body.into(),
            latency_ms: 7,
        }
    }

    fn save_provider(value: Value) {
        providers::save(value).expect("保存供应商");
    }

    fn write_ledger(home: &Path, keys: Value) {
        let path = home.join(".buddy-switch").join("key_budgets.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, json!({ "keys": keys }).to_string()).unwrap();
    }

    // ── 纯函数：余额解析 / 告警阈值 ──

    #[test]
    fn parse_balance_amount_supports_common_shapes() {
        assert_eq!(parse_balance_amount(&json!(12.5)), Some(12.5));
        assert_eq!(parse_balance_amount(&json!("3.25")), Some(3.25));
        assert_eq!(parse_balance_amount(&json!({"balance": 8.0})), Some(8.0));
        assert_eq!(
            parse_balance_amount(&json!({"data": {"total_balance": "9.5", "currency": "USD"}})),
            Some(9.5)
        );
        // OpenAI billing：额度 - 已用
        assert_eq!(
            parse_balance_amount(&json!({"hard_limit_usd": 100.0, "total_usage": 12.5})),
            Some(87.5)
        );
        // 透支不让余额变负
        assert_eq!(
            parse_balance_amount(&json!({"hard_limit_usd": 10.0, "total_usage": 15.0})),
            Some(0.0)
        );
        // balance_infos[]
        assert_eq!(
            parse_balance_amount(&json!({"balance_infos": [{"currency": "CNY", "total_balance": "42.0"}]})),
            Some(42.0)
        );
        assert_eq!(parse_balance_amount(&json!({"foo": "bar"})), None);
        assert_eq!(parse_balance_amount(&json!({})), None);
    }

    #[test]
    fn evaluate_alerts_marks_triggered_by_threshold_and_respects_disabled() {
        let alerts = vec![
            ProviderQuotaAlert { at_pct: 80.0, channel: None, enabled: Some(true) },
            ProviderQuotaAlert { at_pct: 95.0, channel: Some("webhook".into()), enabled: Some(true) },
            ProviderQuotaAlert { at_pct: 50.0, channel: None, enabled: Some(false) },
        ];
        let out = evaluate_alerts(&alerts, Some(85.0));
        assert_eq!(out.len(), 3, "告警配置逐条返回，不静默吞掉");
        assert_eq!(out[0]["triggered"], json!(true));
        assert_eq!(out[0]["channel"], json!("inapp"));
        assert!(out[0]["message"].is_string());
        assert_eq!(out[1]["triggered"], json!(false));
        assert_eq!(out[1]["channel"], json!("webhook"));
        assert!(out[1]["message"].is_null());
        assert_eq!(out[2]["triggered"], json!(false), "enabled=false 永不触发");
        assert_eq!(out[2]["usedPct"], json!(85.0));
        // 不可评估：条目照旧返回，全 false。
        let unknown = evaluate_alerts(&alerts, None);
        assert!(unknown.iter().all(|a| a["triggered"] == json!(false)));
        assert!(unknown[0]["usedPct"].is_null());
        assert!(!any_triggered(&unknown));
        assert!(any_triggered(&out));
    }

    // ── ① 余额探测 ──

    #[test]
    fn balance_probe_per_key_masks_keys_and_writes_back_state() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        save_provider(json!({
            "id": "p-bal",
            "name": "余额探测",
            "baseUrl": "https://api.example.com/v1",
            "apiFormat": "openai-chat",
            "apiKey": "sk-main-secret-1234",
            "keys": [
                {"id": "k-a", "apiKey": "sk-key-aaaa-0001", "enabled": true},
                {"id": "k-b", "apiKey": "sk-key-bbbb-0002", "enabled": true},
                {"id": "k-off", "apiKey": "sk-key-off-0003", "enabled": false}
            ],
            "quota": {
                "balanceProbe": {"url": "https://balance.example.com", "path": "/v1/balance", "method": "GET", "auth": "bearer", "keyOwnBalances": true},
                "budget": 100.0,
                "alerts": [{"atPct": 80.0}, {"atPct": 95.0}]
            }
        }));
        let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let transport = FnTransport(move |req: &QuotaHttpRequest| {
            let auth = req
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .map(|(_, value)| value.clone())
                .unwrap_or_default();
            sink.lock().unwrap().push((req.url.clone(), auth));
            // 不同 Key 返回不同余额：k-a 2.0 / k-b 3.0（合计 5.0 ⇒ 相对 budget=100 的 usedPct = 95% ⇒ 80 与 95 两条告警都触发）
            let amount = if req.headers.iter().any(|(_, v)| v.contains("aaaa")) { "2.0" } else { "3.0" };
            Ok(ok_response(200, &json!({"data": {"total_balance": amount, "currency": "USD"}}).to_string()))
        });

        let out = balance_probe_with(&json!({"id": "p-bal"}), &transport, 1_700_000_000_000).unwrap();
        assert_eq!(out["ok"], json!(true));
        assert_eq!(out["perKey"], json!(true));
        assert_eq!(out["providerId"], json!("p-bal"));
        assert_eq!(out["items"].as_array().unwrap().len(), 2, "禁用 Key 不参与探测");
        assert_eq!(out["items"][0]["keyId"], json!("k-a"));
        assert_eq!(out["items"][0]["amount"], json!(2.0));
        assert_eq!(out["items"][1]["keyId"], json!("k-b"));
        assert_eq!(out["items"][1]["amount"], json!(3.0));
        assert_eq!(out["amount"], json!(5.0));
        let rendered = out.to_string();
        assert!(!rendered.contains("sk-key-aaaa-0001"), "不得泄漏 Key 明文: {rendered}");
        assert!(!rendered.contains("sk-key-bbbb-0002"), "不得泄漏 Key 明文: {rendered}");
        assert_eq!(out["items"][0]["key"], json!(providers::mask_secret("sk-key-aaaa-0001")));
        // 请求：URL 拼接 + 每 Key 各带自己的 Bearer 头
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].0, "https://balance.example.com/v1/balance");
        assert_eq!(seen[0].1, "Bearer sk-key-aaaa-0001");
        assert_eq!(seen[1].1, "Bearer sk-key-bbbb-0002");
        // 告警：budget=100 余额合计 5.0 ⇒ usedPct = 95% ⇒ 80 与 95 两条都 triggered
        assert_eq!(out["usedPct"], json!(95.0));
        assert_eq!(out["triggered"], json!(true));
        assert_eq!(out["alerts"][0]["triggered"], json!(true));
        assert_eq!(out["alerts"][1]["triggered"], json!(true));
        // 写回状态文件
        let state = load_state_provider("p-bal");
        assert_eq!(state["balance"]["ok"], json!(true));
        assert_eq!(state["balance"]["amount"], json!(5.0));
        assert_eq!(state["balance"]["items"][0]["keyId"], json!("k-a"));
    }

    #[test]
    fn balance_probe_uses_token_override_and_reports_http_and_parse_failures() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        save_provider(json!({
            "id": "p-tok",
            "name": "令牌探测",
            "baseUrl": "https://api.example.com/v1",
            "apiFormat": "openai-chat",
            "apiKey": "sk-provider-key-9999",
            "quota": {
                "balanceProbe": {"url": "https://api.example.com", "path": "https://billing.example.com/me", "method": "POST", "token": "probe-token-abcdef", "auth": "x-api-key"},
                "budget": 50.0,
                "alerts": [{"atPct": 80.0}]
            }
        }));
        let captured: Arc<Mutex<Vec<QuotaHttpRequest>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = captured.clone();
        let transport = FnTransport(move |req: &QuotaHttpRequest| {
            sink.lock().unwrap().push(req.clone());
            match req.headers.iter().find(|(name, _)| name == "x-api-key").map(|(_, v)| v.as_str()) {
                Some("probe-token-abcdef") => Ok(ok_response(200, r#"{"balance":"10"}"#)),
                _ => Ok(ok_response(500, "boom probe-token-abcdef")),
            }
        });

        // ① 200：token 覆盖 apiKey、绝对 path 直接生效、POST 带 `{}` 体；余额 10 ⇒ usedPct=(50-10)/50=80% ⇒ 告警触发。
        let out = balance_probe_with(&json!({"providerId": "p-tok"}), &transport, 1_700_000_000_000).unwrap();
        assert_eq!(out["ok"], json!(true));
        assert_eq!(out["perKey"], json!(false));
        assert_eq!(out["amount"], json!(10.0));
        assert_eq!(out["usedPct"], json!(80.0));
        assert_eq!(out["triggered"], json!(true), "budget=50 余额=10 ⇒ 80% 达到阈值 80%");
        assert_eq!(out["alerts"][0]["atPct"], json!(80.0));
        assert_eq!(out["alerts"][0]["triggered"], json!(true));
        let first = captured.lock().unwrap()[0].clone();
        assert_eq!(first.url, "https://billing.example.com/me", "http(s) 绝对 path 直接作为 URL");
        assert_eq!(first.method, "POST");
        assert_eq!(first.body.as_deref(), Some("{}"));
        assert!(!first.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("authorization")), "auth=x-api-key 不应再加 Bearer");
        assert_eq!(out["items"][0]["key"], json!(providers::mask_secret("probe-token-abcdef")));
        assert!(!out.to_string().contains("probe-token-abcdef"), "token 明文不得出现在响应");

        // ② 500：错误归因 + body 中的 token 被脱敏。
        let failing = FnTransport(|_: &QuotaHttpRequest| Ok(ok_response(500, "boom probe-token-abcdef")));
        let out = balance_probe_with(&json!({"id": "p-tok"}), &failing, 1_700_000_000_000).unwrap();
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["items"][0]["status"], json!(500));
        let error = out["items"][0]["error"].as_str().unwrap();
        assert!(error.contains("余额探测失败: HTTP 500"), "{error}");
        assert!(!error.contains("probe-token-abcdef"), "错误详情必须脱敏: {error}");
        assert_eq!(load_state_provider("p-tok")["balance"]["ok"], json!(false));

        // ③ 200 但无法解析余额：明确失败，不把 0 当余额。
        let unparseable = FnTransport(|_: &QuotaHttpRequest| Ok(ok_response(200, r#"{"hello":"world"}"#)));
        let out = balance_probe_with(&json!({"id": "p-tok"}), &unparseable, 1_700_000_000_000).unwrap();
        assert_eq!(out["ok"], json!(false));
        assert!(out["items"][0]["error"].as_str().unwrap().contains("未能解析出余额"));
        assert!(out["amount"].is_null());
        assert_eq!(out["alerts"][0]["triggered"], json!(false), "不可评估时不误报");
    }

    #[test]
    fn balance_probe_reports_unconfigured_and_missing_key() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        save_provider(json!({"id": "p-plain", "name": "无配额", "baseUrl": "https://api.example.com/v1"}));
        let transport = FnTransport(|_: &QuotaHttpRequest| panic!("未配置余额探测时不得发请求"));
        let out = balance_probe_with(&json!({"id": "p-plain"}), &transport, 0).unwrap();
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["reason"], json!("balance_not_configured"));

        save_provider(json!({
            "id": "p-nokey",
            "name": "无 Key",
            "baseUrl": "https://api.example.com/v1",
            "quota": {"balanceProbe": {"url": "https://api.example.com/balance"}}
        }));
        let out = balance_probe_with(&json!({"id": "p-nokey"}), &transport, 0).unwrap();
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["reason"], json!("no_key"));
        // 缺 id / 不存在的供应商：Err
        assert!(balance_probe_with(&json!({}), &transport, 0).unwrap_err().contains("缺少供应商 id"));
        assert!(balance_probe_with(&json!({"id": "nope"}), &transport, 0).unwrap_err().contains("供应商不存在"));
    }

    // ── ③ 预算状态 ──

    #[test]
    fn budget_status_computes_used_remaining_and_key_caps_from_shared_ledger() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        let now = 1_780_000_000_000i64; // 任意固定时刻
        let day = local_day_key(now);
        let month = local_month_key(now);
        save_provider(json!({
            "id": "p-budget",
            "name": "预算",
            "baseUrl": "https://api.example.com/v1",
            "apiKey": "sk-main-secret-1234",
            "keys": [{"id": "k-a", "apiKey": "sk-key-aaaa-0001", "enabled": true}],
            "quota": {
                "budget": 100.0,
                "keySpendCaps": {"k-a": 2.0, "k-ghost": 5.0},
                "alerts": [{"atPct": 70.0}, {"atPct": 90.0}]
            }
        }));
        write_ledger(dir.path(), json!({
            "provider:p-budget": {"spentDailyUsd": 5.0, "spentMonthlyUsd": 75.0, "dayKey": day, "monthKey": month},
            "provider:p-budget:k-a": {"spentDailyUsd": 3.0, "spentMonthlyUsd": 3.0, "dayKey": day, "monthKey": month},
            "provider:p-budget:k-ghost": {"spentDailyUsd": 0.5, "spentMonthlyUsd": 1.0, "dayKey": day, "monthKey": month},
            "unified:gateway-key": {"spentDailyUsd": 999.0, "spentMonthlyUsd": 999.0, "dayKey": day, "monthKey": month}
        }));

        let out = budget_status_with(&json!({"id": "p-budget"}), now).unwrap();
        assert_eq!(out["ok"], json!(true));
        assert_eq!(out["budget"], json!(100.0));
        assert_eq!(out["used"], json!(75.0));
        assert_eq!(out["usedToday"], json!(5.0));
        assert_eq!(out["remaining"], json!(25.0));
        assert_eq!(out["usedPct"], json!(75.0));
        assert_eq!(out["exceeded"], json!(true), "k-a 花 3 超封顶 2 ⇒ 整体超限");
        assert_eq!(out["budgetExceeded"], json!(false));
        assert_eq!(out["keyExceeded"], json!(true));
        assert_eq!(out["ledgerFound"], json!(true));
        assert_eq!(out["ledgerScope"], json!("provider:p-budget"));
        let keys = out["keys"].as_array().unwrap();
        assert_eq!(keys.len(), 2, "池内 k-a + 配置了封顶但池内不存在的 k-ghost");
        assert_eq!(keys[0]["keyId"], json!("k-a"));
        assert_eq!(keys[0]["keyFound"], json!(true));
        assert_eq!(keys[0]["cap"], json!(2.0));
        assert_eq!(keys[0]["spent"], json!(3.0));
        assert_eq!(keys[0]["remaining"], json!(0.0));
        assert_eq!(keys[0]["usedPct"], json!(150.0));
        assert_eq!(keys[0]["exceeded"], json!(true));
        assert_eq!(keys[1]["keyId"], json!("k-ghost"));
        assert_eq!(keys[1]["keyFound"], json!(false));
        assert_eq!(keys[1]["spent"], json!(1.0));
        assert_eq!(keys[1]["exceeded"], json!(false));
        // 告警：provider 级 usedPct=75（优先于 Key 级 150）⇒ 70 触发 / 90 不触发
        assert_eq!(out["alerts"][0]["triggered"], json!(true));
        assert_eq!(out["alerts"][0]["usedPct"], json!(75.0));
        assert_eq!(out["alerts"][1]["triggered"], json!(false));
        assert_eq!(out["triggered"], json!(true));
        assert!(out["note"].as_str().unwrap().contains("key_budgets.json"));
        // 状态文件里已由余额探测等写入的键原样带出（此处为空对象）
        assert!(out["state"].is_null() || out["state"].is_object());
    }

    #[test]
    fn budget_status_handles_exceeded_stale_period_and_missing_ledger() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        let now = 1_780_000_000_000i64;
        let day = local_day_key(now);
        let month = local_month_key(now);
        save_provider(json!({
            "id": "p-over",
            "name": "超预算",
            "baseUrl": "https://api.example.com/v1",
            "quota": {"budget": 50.0, "alerts": [{"atPct": 80.0}]}
        }));
        write_ledger(dir.path(), json!({
            "provider:p-over": {"spentDailyUsd": 1.0, "spentMonthlyUsd": 80.0, "dayKey": day, "monthKey": month}
        }));
        let out = budget_status_with(&json!({"id": "p-over"}), now).unwrap();
        assert_eq!(out["used"], json!(80.0));
        assert_eq!(out["remaining"], json!(0.0), "已用超过上限，余量为 0（不为负）");
        assert_eq!(out["usedPct"], json!(160.0));
        assert_eq!(out["exceeded"], json!(true));
        assert_eq!(out["budgetExceeded"], json!(true));
        assert_eq!(out["alerts"][0]["triggered"], json!(true));

        // 过期的 dayKey/monthKey：账本有键但周期已滚动 ⇒ 按 0 计（与 key_budget.rs 同口径）。
        let out = budget_status_with(
            &json!({"id": "p-over"}),
            now + 40 * 24 * 3600 * 1000, // 40 天后（跨月）
        )
        .unwrap();
        assert_eq!(out["ledgerFound"], json!(true));
        assert_eq!(out["used"], json!(0.0));
        assert_eq!(out["usedToday"], json!(0.0));
        assert_eq!(out["exceeded"], json!(false));

        // 没有账本文件：ledgerFound=false、used=0、note 说明，不估算。
        save_provider(json!({
            "id": "p-noledger",
            "name": "无账本",
            "baseUrl": "https://api.example.com/v1",
            "quota": {"budget": 20.0}
        }));
        let out = budget_status_with(&json!({"id": "p-noledger"}), now).unwrap();
        assert_eq!(out["ledgerFound"], json!(false));
        assert_eq!(out["used"], json!(0.0));
        assert_eq!(out["remaining"], json!(20.0));
        assert_eq!(out["exceeded"], json!(false));
        assert!(out["note"].as_str().unwrap().contains("ledgerFound=false"));
        assert_eq!(out["alerts"], json!([]));
        assert_eq!(out["triggered"], json!(false));
    }

    // ── ② 用量探测 ──

    #[test]
    fn usage_probe_reports_ledger_usage_and_optionally_probes_balance() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        let now = 1_780_000_000_000i64;
        let day = local_day_key(now);
        let month = local_month_key(now);
        save_provider(json!({
            "id": "p-usage",
            "name": "用量",
            "baseUrl": "https://api.example.com/v1",
            "apiKey": "sk-usage-key-1234",
            "quota": {
                "balanceProbe": {"path": "/balance"},
                "budget": 100.0,
                "alerts": [{"atPct": 40.0}]
            }
        }));
        write_ledger(dir.path(), json!({
            "provider:p-usage": {"spentDailyUsd": 12.0, "spentMonthlyUsd": 44.0, "dayKey": day, "monthKey": month}
        }));
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        let transport = FnTransport(move |req: &QuotaHttpRequest| {
            counter.fetch_add(1, Ordering::SeqCst);
            assert_eq!(req.url, "https://api.example.com/v1/balance");
            Ok(ok_response(200, r#"{"balance": 56.0}"#))
        });

        let out = usage_probe_with(&json!({"id": "p-usage"}), &transport, now).unwrap();
        assert_eq!(out["ok"], json!(true));
        assert_eq!(out["usedToday"], json!(12.0));
        assert_eq!(out["usedThisMonth"], json!(44.0));
        assert_eq!(out["ledgerFound"], json!(true));
        assert_eq!(out["budget"], json!(100.0));
        assert_eq!(out["remaining"], json!(56.0));
        assert_eq!(out["usedPct"], json!(44.0));
        assert_eq!(out["exceeded"], json!(false));
        // 余额探测实时发生一次，复用平衡探测逻辑
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(out["balanceProbed"], json!(true));
        assert_eq!(out["balance"]["amount"], json!(56.0));
        // 告警：44% ≥ 40% ⇒ 触发
        assert_eq!(out["alerts"][0]["triggered"], json!(true));
        assert_eq!(out["triggered"], json!(true));
        assert!(out["method"].as_str().unwrap().contains("key_budgets.json"));
        // 状态文件：usage 子项 + balance 子项都写入
        let state = load_state_provider("p-usage");
        assert_eq!(state["usage"]["usedThisMonth"], json!(44.0));
        assert_eq!(state["balance"]["amount"], json!(56.0));

        // 未配置 balanceProbe ⇒ 不发任何请求，仅账本口径。
        save_provider(json!({
            "id": "p-usage2",
            "name": "用量无探测",
            "baseUrl": "https://api.example.com/v1",
            "quota": {"budget": 100.0, "alerts": [{"atPct": 40.0}]}
        }));
        let panic_transport = FnTransport(|_: &QuotaHttpRequest| panic!("未配置 balanceProbe 不得发请求"));
        let out = usage_probe_with(&json!({"id": "p-usage2"}), &panic_transport, now).unwrap();
        assert_eq!(out["ok"], json!(true));
        assert_eq!(out["balanceProbed"], json!(false));
        assert!(out["balance"].is_null());
        assert_eq!(out["ledgerFound"], json!(false));
        assert_eq!(out["usedThisMonth"], json!(0.0));
        assert_eq!(out["alerts"][0]["usedPct"], json!(0.0));
        assert_eq!(out["triggered"], json!(false));
    }

    // ── ④ 模型目录刷新 ──

    #[test]
    fn models_refresh_falls_back_on_404_updates_ledger_and_respects_filters() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        // baseUrl 以非 v1 版本段结尾（/v4）⇒ 候选 = [/v4/models, /v4/v1/models]；首个 404 时退到下一个。
        save_provider(json!({
            "id": "p-models",
            "name": "模型",
            "baseUrl": "https://api.example.com/v4",
            "apiFormat": "openai-chat",
            "apiKey": "sk-models-key-1234",
            "models": ["stale-model"],
            "modelFilters": {"include": ["gpt-*"]}
        }));
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let transport = FnTransport(move |req: &QuotaHttpRequest| {
            assert_eq!(req.method, "GET");
            assert!(req.headers.iter().any(|(name, value)| name == "Authorization" && value == "Bearer sk-models-key-1234"));
            sink.lock().unwrap().push(req.url.clone());
            if req.url.ends_with("/v4/models") {
                Ok(ok_response(404, "not found"))
            } else {
                Ok(ok_response(
                    200,
                    r#"{"data":[{"id":"gpt-4o"},{"id":"gpt-4o-mini"},{"id":"embedding-1"}]}"#,
                ))
            }
        });

        let out = models_refresh_with(&json!({"id": "p-models"}), &transport, 1_780_000_000_000).unwrap();
        assert_eq!(out["ok"], json!(true), "{out}");
        assert_eq!(out["models"], json!(["gpt-4o", "gpt-4o-mini"]), "modelFilters.include 过滤生效");
        assert_eq!(out["count"], json!(2));
        assert_eq!(out["rawCount"], json!(3));
        assert_eq!(out["updated"], json!(true));
        assert_eq!(out["sourceUrl"], json!("https://api.example.com/v4/v1/models"));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2, "先试 /v4/models 404 再退到 /v4/v1/models");
        assert_eq!(seen[0], "https://api.example.com/v4/models");
        assert_eq!(seen[1], "https://api.example.com/v4/v1/models");
        // 写回台账（providers.json）：models 更新、其它字段保留
        let record = providers::get_record("p-models").expect("记录仍在");
        assert_eq!(record.models, vec!["gpt-4o".to_string(), "gpt-4o-mini".to_string()]);
        assert_eq!(record.api_key, "sk-models-key-1234");
        assert_eq!(record.name, "模型");
        assert!(record.updated_at.is_some());
        // 状态文件
        assert_eq!(load_state_provider("p-models")["models"]["count"], json!(2));
    }

    #[test]
    fn models_refresh_reports_401_and_does_not_touch_ledger() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        save_provider(json!({
            "id": "p-models-bad",
            "name": "模型失败",
            "baseUrl": "https://api.example.com/v1",
            "apiFormat": "openai-chat",
            "apiKey": "sk-bad-models-key-9999",
            "models": ["keep-me"]
        }));
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        let transport = FnTransport(move |_: &QuotaHttpRequest| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(ok_response(401, "invalid key sk-bad-models-key-9999"))
        });
        let out = models_refresh_with(&json!({"id": "p-models-bad"}), &transport, 0).unwrap();
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["status"], json!(401));
        assert_eq!(hits.load(Ordering::SeqCst), 1, "401 不重试/不换候选");
        let message = out["message"].as_str().unwrap();
        assert!(message.contains("上游返回 HTTP 401"), "{message}");
        assert!(!message.contains("sk-bad-models-key-9999"), "错误详情必须脱敏: {message}");
        assert_eq!(providers::get_record("p-models-bad").unwrap().models, vec!["keep-me".to_string()]);
    }

    // ── ⑤ 签到 ──

    #[test]
    fn checkin_refuses_when_disabled_unknown_plan_or_unsupported_protocol() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        let panic_transport = FnTransport(|_: &QuotaHttpRequest| panic!("关卡未通过时不得发请求"));

        // ① 未开启 quota.checkin
        save_provider(json!({"id": "p-ci-off", "name": "未开启签到", "baseUrl": "https://api.example.com/v1", "apiKey": "tok"}));
        let out = checkin_with(&json!({"id": "p-ci-off"}), &panic_transport, 0).unwrap();
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["reason"], json!("checkin_not_enabled"));
        assert!(out["message"].as_str().unwrap().contains("quota.checkin"));

        // ② 开了 quota.checkin 但不在 upstream 注册表 ⇒ 无签到计划（可读失败，不伪造成功）
        save_provider(json!({
            "id": "p-ci-noplan",
            "name": "无计划",
            "baseUrl": "https://api.example.com/v1",
            "apiKey": "tok",
            "quota": {"checkin": true}
        }));
        let out = checkin_with(&json!({"id": "p-ci-noplan"}), &panic_transport, 0).unwrap();
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["reason"], json!("no_checkin_plan"));
        assert!(out["message"].as_str().unwrap().contains("checkin_plan"));
        assert_eq!(load_state_provider("p-ci-noplan")["checkin"]["ok"], json!(false));

        // ③ qoder 有签到计划 ⇒ 委托 qoder::checkin::run_cycle_for；隔离 home 下账号库为空 ⇒
        //    结构化 ok:false + reason "no_accounts"（不伪造成功、也不发任何上游请求）。
        //    直接写 providers.json，因为 "qoder" 是 upstream 保留字，不能走 providers::save。
        let providers_path = dir.path().join(".buddy-switch").join("providers.json");
        std::fs::write(
            &providers_path,
            json!({"version": 1, "providers": [{
                "id": "qoder",
                "name": "Qoder",
                "baseUrl": "https://api.qoder.com",
                "apiFormat": "openai-chat",
                "apiKey": "tok-qoder",
                "quota": {"checkin": true}
            }]})
            .to_string(),
        )
        .unwrap();
        providers::invalidate_cache();
        let now = 1_780_000_000_000i64;
        let out = checkin_with(&json!({"id": "qoder"}), &panic_transport, now).unwrap();
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["reason"], json!("no_accounts"), "{out}");
        assert_eq!(out["status"], json!("failed"));
        assert!(out["message"].as_str().unwrap().contains("Qoder"));
        // 区域由 baseUrl（api.qoder.com ⇒ global）推断。
        assert_eq!(out["state"]["region"], json!("global"));
        assert_eq!(out["state"]["platform"], json!("qoder"));
        assert_eq!(out["state"]["day"], json!(local_day_key(now)));
        assert_eq!(out["state"]["ok"], json!(false));
        // 记录 state 当日结果。
        assert_eq!(load_state_provider("qoder")["checkin"]["reason"], json!("no_accounts"));

        // ④ trae 有签到计划 ⇒ 委托 trae::checkin::run_checkin；隔离 home 下账号库为空 ⇒
        //    同样结构化 ok:false + reason "no_accounts"（不伪造成功、不触网）。
        std::fs::write(
            &providers_path,
            json!({"version": 1, "providers": [
                {
                    "id": "qoder",
                    "name": "Qoder",
                    "baseUrl": "https://api.qoder.com",
                    "apiFormat": "openai-chat",
                    "apiKey": "tok-qoder",
                    "quota": {"checkin": true}
                },
                {
                    "id": "trae",
                    "name": "Trae",
                    "baseUrl": "https://api.trae.example.com",
                    "apiFormat": "openai-chat",
                    "apiKey": "tok-trae",
                    "quota": {"checkin": true}
                }
            ]})
            .to_string(),
        )
        .unwrap();
        providers::invalidate_cache();
        let out = checkin_with(
            &json!({"id": "trae", "variant": "global"}),
            &panic_transport,
            now,
        )
        .unwrap();
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["reason"], json!("no_accounts"), "{out}");
        assert_eq!(out["status"], json!("failed"));
        assert!(out["message"].as_str().unwrap().contains("Trae"));
        // 前端区域词 "global" 经 parse_variant_id 落到国际版主程序（合并版：global_trae_merged）。
        assert_eq!(out["state"]["variant"], json!("global_trae_merged"));
        assert_eq!(out["state"]["day"], json!(local_day_key(now)));
        assert_eq!(load_state_provider("trae")["checkin"]["ok"], json!(false));

        // ⑤ 缺省 variant ⇒ TraeVariant::default()（合并版 CN：trae_merged）；账号库仍为空 ⇒ no_accounts。
        let out = checkin_with(&json!({"id": "trae"}), &panic_transport, now).unwrap();
        assert_eq!(out["reason"], json!("no_accounts"));
        assert_eq!(out["state"]["variant"], json!("trae_merged"));

        // ⑥ payload.region 优先于 baseUrl 推断：qoder + region=cn ⇒ cn 账号库同样为空。
        let out = checkin_with(
            &json!({"id": "qoder", "region": "cn"}),
            &panic_transport,
            now,
        )
        .unwrap();
        assert_eq!(out["reason"], json!("no_accounts"));
        assert_eq!(out["state"]["region"], json!("cn"));
        // baseUrl 无法识别区域（且无 payload.region）⇒ 默认 cn。
        std::fs::write(
            &providers_path,
            json!({"version": 1, "providers": [{
                "id": "qoder",
                "name": "Qoder",
                "baseUrl": "https://api.example.com/v1",
                "apiFormat": "openai-chat",
                "apiKey": "tok-qoder",
                "quota": {"checkin": true}
            }]})
            .to_string(),
        )
        .unwrap();
        providers::invalidate_cache();
        let out = checkin_with(&json!({"id": "qoder"}), &panic_transport, now).unwrap();
        assert_eq!(out["reason"], json!("no_accounts"));
        assert_eq!(out["state"]["region"], json!("cn"));
    }

    #[test]
    fn checkin_mcode_two_step_claim_uses_plan_urls_and_records_state() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        // "mcode" 是 upstream 保留字：直接写 providers.json 构造记录（模拟已保存的 mcode 供应商）。
        let providers_path = dir.path().join(".buddy-switch").join("providers.json");
        std::fs::write(
            &providers_path,
            json!({"version": 1, "providers": [{
                "id": "mcode",
                "name": "MiniMax Code",
                "baseUrl": "https://api.example.com/v1",
                "apiFormat": "openai-chat",
                "apiKey": "mm-access-token-1234",
                "quota": {"checkin": true}
            }]})
            .to_string(),
        )
        .unwrap();
        providers::invalidate_cache();

        // 计划 URL 来自 upstream 注册表里的固定上游基址；用假传输截住请求（不发外网）。
        let requests: Arc<Mutex<Vec<QuotaHttpRequest>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = requests.clone();
        let transport = FnTransport(move |req: &QuotaHttpRequest| {
            sink.lock().unwrap().push(req.clone());
            if req.method == "GET" {
                Ok(ok_response(
                    200,
                    json!({
                        "base_resp": {"status_code": 0, "status_msg": ""},
                        "data": {"days": [{"is_today": true, "status": 2, "points": 100.0, "day_no": 5}]}
                    })
                    .to_string(),
                ))
            } else {
                Ok(ok_response(
                    200,
                    json!({
                        "base_resp": {"status_code": 0, "status_msg": ""},
                        "data": {"claim_result": 1, "points": 100.0, "day_no": 5}
                    })
                    .to_string(),
                ))
            }
        });

        let out = checkin_with(&json!({"id": "mcode"}), &transport, 1_780_000_000_000).unwrap();
        assert_eq!(out["ok"], json!(true), "{out}");
        assert_eq!(out["status"], json!("claimed"));
        assert_eq!(out["already"], json!(false));
        assert_eq!(out["reward"], json!(100.0));
        assert_eq!(out["streak"], json!(5));
        assert_eq!(out["message"], json!("签到成功"));
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 2, "GET status → POST claim 两步");
        assert_eq!(requests[0].method, "GET");
        assert!(requests[0].url.ends_with("/status?timezone_id=Asia%2FShanghai"), "{}", requests[0].url);
        assert!(requests[0].headers.iter().any(|(name, value)| name == "Authorization" && value == "Bearer mm-access-token-1234"));
        assert!(requests[0].headers.iter().any(|(name, _)| name == "x-signature"));
        assert!(requests[0].headers.iter().any(|(name, _)| name == "x-timestamp"));
        assert_eq!(requests[1].method, "POST");
        assert!(requests[1].url.ends_with("/claim?timezone_id=Asia%2FShanghai"), "{}", requests[1].url);
        assert_eq!(requests[1].body.as_deref(), Some("{}"));
        // 状态文件写回
        let state = load_state_provider("mcode");
        assert_eq!(state["checkin"]["ok"], json!(true));
        assert_eq!(state["checkin"]["status"], json!("claimed"));
        assert_eq!(state["checkin"]["day"], json!(local_day_key(1_780_000_000_000)));
    }

    #[test]
    fn checkin_existing_done_status_is_ok_already_and_http_error_is_failed() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        let providers_path = dir.path().join(".buddy-switch").join("providers.json");
        std::fs::write(
            &providers_path,
            json!({"version": 1, "providers": [{
                "id": "mcode", "name": "MiniMax Code", "baseUrl": "https://api.example.com/v1",
                "apiFormat": "openai-chat", "apiKey": "mm-token", "quota": {"checkin": true}
            }]})
            .to_string(),
        )
        .unwrap();
        providers::invalidate_cache();

        // 已签到（status=3）⇒ done，不发 claim。
        let claims = Arc::new(AtomicUsize::new(0));
        let counter = claims.clone();
        let done_transport = FnTransport(move |req: &QuotaHttpRequest| {
            if req.method == "POST" {
                counter.fetch_add(1, Ordering::SeqCst);
            }
            Ok(ok_response(
                200,
                json!({"base_resp": {"status_code": 0}, "data": {"days": [{"is_today": true, "status": 3, "points": 100.0, "day_no": 4}]}})
                    .to_string(),
            ))
        });
        let out = checkin_with(&json!({"id": "mcode"}), &done_transport, 0).unwrap();
        assert_eq!(out["ok"], json!(true));
        assert_eq!(out["status"], json!("done"));
        assert_eq!(out["already"], json!(true));
        assert_eq!(claims.load(Ordering::SeqCst), 0, "已签到不得再发 claim");

        // 状态查询 HTTP 500 ⇒ failed（ok=false），不伪造成功。
        let failing = FnTransport(|_: &QuotaHttpRequest| Ok(ok_response(500, "boom")));
        let out = checkin_with(&json!({"id": "mcode"}), &failing, 0).unwrap();
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["status"], json!("failed"));
        assert!(out["message"].as_str().unwrap().contains("签到状态查询失败: HTTP 500"));
        // 令牌缺失
        providers_path_touch(&dir, json!({"id": "mcode", "name": "MiniMax Code", "baseUrl": "https://api.example.com/v1", "quota": {"checkin": true}}));
        let out = checkin_with(&json!({"id": "mcode"}), &failing, 0).unwrap();
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["reason"], json!("missing_token"));
    }

    fn providers_path_touch(dir: &tempfile::TempDir, record: Value) {
        let path = dir.path().join(".buddy-switch").join("providers.json");
        std::fs::write(&path, json!({"version": 1, "providers": [record]}).to_string()).unwrap();
        providers::invalidate_cache();
    }

    // ── ⑥ 预热 ──

    #[test]
    fn warmup_now_sends_minimal_chat_probe_and_records_state() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        save_provider(json!({
            "id": "p-warm",
            "name": "预热",
            "baseUrl": "https://api.example.com/v1",
            "apiFormat": "openai-chat",
            "apiKey": "sk-warm-key-1234",
            "models": ["gpt-4o-mini"],
            "quota": {"warmupDaily": true}
        }));
        let captured: Arc<Mutex<Vec<QuotaHttpRequest>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = captured.clone();
        let transport = FnTransport(move |req: &QuotaHttpRequest| {
            sink.lock().unwrap().push(req.clone());
            Ok(ok_response(200, "data: [DONE]\n\n"))
        });

        let now = 1_780_000_000_000;
        let out = warmup_now_with(&json!({"id": "p-warm"}), &transport, now).unwrap();
        assert_eq!(out["ok"], json!(true), "{out}");
        assert_eq!(out["kind"], json!("chat"));
        assert_eq!(out["model"], json!("gpt-4o-mini"));
        assert_eq!(out["status"], json!(200));
        assert!(out["message"].as_str().unwrap().contains("预热成功"));
        let captured = captured.lock().unwrap();
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].method, "POST");
        assert_eq!(captured[0].url, "https://api.example.com/v1/chat/completions");
        assert!(captured[0].headers.iter().any(|(name, value)| name == "Authorization" && value == "Bearer sk-warm-key-1234"));
        let body: Value = serde_json::from_str(captured[0].body.as_deref().unwrap()).unwrap();
        assert_eq!(body["model"], json!("gpt-4o-mini"));
        assert_eq!(body["max_tokens"], json!(1), "最小可用探测请求");
        // 状态写回
        let state = load_state_provider("p-warm");
        assert_eq!(state["warmup"]["ok"], json!(true));
        assert_eq!(state["warmup"]["day"], json!(local_day_key(now)));
        assert_eq!(state["warmup"]["model"], json!("gpt-4o-mini"));
    }

    #[test]
    fn warmup_now_falls_back_to_models_endpoint_and_reports_failures() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();

        // 未开启 warmupDaily：不发请求
        save_provider(json!({"id": "p-warm-off", "name": "未开启预热", "baseUrl": "https://api.example.com/v1", "apiKey": "sk"}));
        let panic_transport = FnTransport(|_: &QuotaHttpRequest| panic!("未开启预热不得发请求"));
        let out = warmup_now_with(&json!({"id": "p-warm-off"}), &panic_transport, 0).unwrap();
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["reason"], json!("warmup_not_enabled"));

        // 无模型：退回 GET 模型清单端点
        save_provider(json!({
            "id": "p-warm-nomodel",
            "name": "无模型预热",
            "baseUrl": "https://api.example.com/v1",
            "apiFormat": "openai-chat",
            "apiKey": "sk-warm-key-1234",
            "quota": {"warmupDaily": true}
        }));
        let captured: Arc<Mutex<Vec<QuotaHttpRequest>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = captured.clone();
        let transport = FnTransport(move |req: &QuotaHttpRequest| {
            sink.lock().unwrap().push(req.clone());
            Ok(ok_response(200, r#"{"data":[{"id":"m1"}]}"#))
        });
        let out = warmup_now_with(&json!({"id": "p-warm-nomodel"}), &transport, 1_780_000_000_000).unwrap();
        assert_eq!(out["ok"], json!(true), "{out}");
        assert_eq!(out["kind"], json!("models"));
        assert!(out["model"].is_null());
        let captured = captured.lock().unwrap();
        assert_eq!(captured[0].method, "GET");
        assert_eq!(captured[0].url, "https://api.example.com/v1/models");
        assert!(captured[0].headers.iter().any(|(name, value)| name == "Authorization" && value == "Bearer sk-warm-key-1234"));

        // 500：失败归因 + body 脱敏
        let failing = FnTransport(|_: &QuotaHttpRequest| Ok(ok_response(500, "upstream boom sk-warm-key-1234")));
        let out = warmup_now_with(&json!({"id": "p-warm-nomodel"}), &failing, 1_780_000_000_000).unwrap();
        assert_eq!(out["ok"], json!(false));
        assert_eq!(out["status"], json!(500));
        let message = out["message"].as_str().unwrap();
        assert!(message.contains("预热失败: HTTP 500"), "{message}");
        assert!(!message.contains("sk-warm-key-1234"), "错误详情必须脱敏: {message}");
        assert_eq!(load_state_provider("p-warm-nomodel")["warmup"]["ok"], json!(false));
    }

    // ── 按日调度入口（幂等） ──

    #[test]
    fn run_daily_due_is_idempotent_per_local_day() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        save_provider(json!({
            "id": "p-daily",
            "name": "按日",
            "baseUrl": "https://api.example.com/v1",
            "apiFormat": "openai-chat",
            "apiKey": "sk-daily-key-1234",
            "models": ["m1"],
            "quota": {"warmupDaily": true}
        }));
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        let transport = FnTransport(move |_: &QuotaHttpRequest| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(ok_response(200, "ok"))
        });

        let day_one = 1_780_000_000_000i64;
        let first = run_daily_due_with(day_one, &transport);
        assert_eq!(first["ok"], json!(true));
        assert_eq!(first["schedulerWired"], json!(false), "调度未接入进程内 scheduler，如实标注");
        assert_eq!(first["warmup"].as_array().unwrap().len(), 1);
        assert_eq!(first["warmup"][0]["ok"], json!(true));
        assert_eq!(first["checkin"].as_array().unwrap().len(), 0, "未开 quota.checkin 的供应商不参与");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // 同日第二次：已成功 ⇒ 跳过，不再发请求（幂等）。
        let second = run_daily_due_with(day_one, &transport);
        assert_eq!(second["warmup"][0]["skipped"], json!(true));
        assert_eq!(second["warmup"][0]["reason"], json!("already_ran_today"));
        assert_eq!(hits.load(Ordering::SeqCst), 1, "同日重复调用不得再发请求");

        // 次日：再跑一次。
        let third = run_daily_due_with(day_one + 24 * 3600 * 1000, &transport);
        assert_eq!(third["warmup"][0]["ok"], json!(true));
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    // ── 默认传输（reqwest）到 127.0.0.1 本地 mock 的端到端 ──

    fn spawn_local_mock(router: axum::Router) -> (String, tokio::sync::oneshot::Sender<()>, std::thread::JoinHandle<()>) {
        use std::net::TcpListener;
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("绑定本地端口");
        let addr = listener.local_addr().expect("取本地地址");
        listener.set_nonblocking(true).expect("非阻塞监听");
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let handle = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("mock runtime");
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).expect("tokio listener");
                let _ = axum::serve(listener, router)
                    .with_graceful_shutdown(async move {
                        let _ = rx.await;
                    })
                    .await;
            });
        });
        (format!("http://{addr}"), tx, handle)
    }

    #[test]
    fn public_entries_reach_local_mock_through_default_transport() {
        use axum::routing::{get, post};
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        let app = axum::Router::new()
            .route("/v1/balance", get(|| async { axum::Json(json!({"balance": 42.0})) }))
            .route("/v1/models", get(|| async { axum::Json(json!({"data": [{"id": "m-1"}, {"id": "m-2"}]})) }))
            .route(
                "/v1/chat/completions",
                post(|| async { (axum::http::StatusCode::OK, "data: [DONE]\n\n") }),
            );
        let (base, shutdown, handle) = spawn_local_mock(app);
        save_provider(json!({
            "id": "p-e2e",
            "name": "本地 mock",
            "baseUrl": format!("{base}/v1"),
            "apiFormat": "openai-chat",
            "apiKey": "sk-e2e-key-1234",
            "quota": {
                "balanceProbe": {"path": "/balance"},
                "budget": 100.0,
                "warmupDaily": true,
                "alerts": [{"atPct": 50.0}]
            }
        }));

        let balance = balance_probe(json!({"id": "p-e2e"})).expect("余额探测（默认 reqwest 传输）");
        assert_eq!(balance["ok"], json!(true), "{balance}");
        assert_eq!(balance["amount"], json!(42.0));
        let used_pct = balance["usedPct"].as_f64().expect("usedPct");
        assert!((used_pct - 58.0).abs() < 1e-6, "usedPct = {used_pct}（(100-42)/100）");
        assert_eq!(balance["triggered"], json!(true), "58% ≥ 50% 阈值");

        let models = models_refresh(json!({"id": "p-e2e"})).expect("模型刷新（默认传输）");
        assert_eq!(models["ok"], json!(true), "{models}");
        assert_eq!(models["models"], json!(["m-1", "m-2"]));
        assert_eq!(models["updated"], json!(true));

        let warmup = warmup_now(json!({"id": "p-e2e"})).expect("预热（默认传输）");
        assert_eq!(warmup["ok"], json!(true), "{warmup}");
        assert_eq!(warmup["kind"], json!("chat"));
        assert_eq!(warmup["model"], json!("m-1"));

        let _ = shutdown.send(());
        let _ = handle.join();
    }

    // ── 告警 → 通知中心（纯函数 / 去重 / 定向 / 闸门） ──

    #[test]
    fn plan_alert_notifications_only_picks_triggered_and_unnotified() {
        let alerts = vec![
            json!({"atPct": 50.0, "channel": "飞书主渠道", "enabled": true, "usedPct": 82.0, "triggered": true, "message": "x"}),
            json!({"atPct": 80.0, "channel": "inapp", "enabled": true, "usedPct": 82.0, "triggered": true, "message": "x"}),
            json!({"atPct": 95.0, "channel": "inapp", "enabled": true, "usedPct": 82.0, "triggered": false, "message": null}),
            // 同阈值重复条目：只出一条通知。
            json!({"atPct": 50.0, "channel": "飞书主渠道", "enabled": true, "usedPct": 82.0, "triggered": true, "message": "x"}),
        ];

        // 已通知过 80 阈值 ⇒ 只挑出 50；channel 非 inapp ⇒ target 定向；标题/正文含 provider / 阈值 / 已用 / 预算。
        let already = vec!["p1:80:20261226".to_string()];
        let plans = plan_alert_notifications("p1", "供应商甲", &alerts, Some(100.0), Some(82.0), "20261226", &already);
        assert_eq!(plans.len(), 1);
        let plan = &plans[0];
        assert_eq!(plan.dedup_key, "p1:50:20261226");
        assert_eq!(plan.target.as_deref(), Some("飞书主渠道"));
        assert_eq!(plan.channel, "飞书主渠道");
        assert_eq!(plan.at_pct, 50.0);
        assert_eq!(plan.used_pct, 82.0);
        assert!(plan.title.contains("供应商甲"), "标题含 provider: {}", plan.title);
        assert!(plan.title.contains("82.0%") && plan.title.contains("50.0%"), "标题含已用/阈值: {}", plan.title);
        assert!(plan.body.contains("供应商甲") && plan.body.contains("p1"), "正文含 provider: {}", plan.body);
        assert!(plan.body.contains("82.00") && plan.body.contains("100.00"), "正文含已用/预算: {}", plan.body);
        assert!(plan.body.contains("50.0%"), "正文含阈值: {}", plan.body);

        // 没有已通知记录：50 与 80 各一条（重复阈值去重、未触发不通知）；inapp ⇒ target None。
        // 未配置预算但给了已用值 ⇒ 正文写明「未配置预算」而不是编一个预算。
        let plans = plan_alert_notifications("p1", "供应商甲", &alerts, None, Some(82.0), "20261226", &[]);
        assert_eq!(
            plans.iter().map(|plan| plan.dedup_key.clone()).collect::<Vec<_>>(),
            vec!["p1:50:20261226".to_string(), "p1:80:20261226".to_string()]
        );
        assert_eq!(plans[1].target, None, "inapp 缺省 ⇒ 不定向");
        assert!(plans[1].body.contains("未配置预算"), "{}", plans[1].body);

        // 小数阈值保留原值；channel=generic（类型名）也作为定向目标原样带出。
        let frac = vec![json!({"atPct": 72.5, "channel": "generic", "usedPct": 75.0, "triggered": true})];
        let plans = plan_alert_notifications("p1", "供应商甲", &frac, None, None, "20261226", &[]);
        assert_eq!(plans[0].dedup_key, "p1:72.5:20261226");
        assert_eq!(plans[0].target.as_deref(), Some("generic"));

        // 未触发 / 停用（即使被手工标 triggered）也不进入：没有 triggered 字段或为 false 一律跳过。
        let none = plan_alert_notifications(
            "p1",
            "供应商甲",
            &[json!({"atPct": 50.0, "usedPct": 10.0, "triggered": false, "channel": "inapp"})],
            Some(100.0),
            Some(10.0),
            "20261226",
            &[],
        );
        assert!(none.is_empty());
    }

    #[test]
    fn summarize_trae_report_and_qoder_cycle_map_to_unified_status() {
        // trae：claimed（有 new 成功）
        let claimed = json!({"total": 2, "totalOk": 1, "already": 1, "failed": 0, "skipped": []});
        let (ok, already, status, message) = summarize_trae_report(&claimed);
        assert!(ok && !already && status == "claimed");
        assert!(message.contains("成功 1"), "{message}");

        // trae：全部今日已签被计划跳过（skipped.checked_today）⇒ done
        let done = json!({"total": 0, "totalOk": 0, "already": 0, "failed": 0,
            "skipped": [{"userId": "u1", "name": "甲", "reason": "checked_today"}]});
        let (ok, already, status, _) = summarize_trae_report(&done);
        assert!(ok && already && status == "done");

        // trae：report.already > 0 也算今日已签
        let done2 = json!({"total": 1, "totalOk": 0, "already": 1, "failed": 0, "skipped": []});
        assert_eq!(
            summarize_trae_report(&done2),
            (true, true, "done", "Trae 今日已签到：已签 1 · 跳过 0".to_string())
        );

        // trae：部分失败 ⇒ 不伪造成功（哪怕有成功账号）
        let partial = json!({"total": 3, "totalOk": 1, "already": 0, "failed": 1,
            "skipped": [{"reason": "jwt_expired"}]});
        let (ok, already, status, message) = summarize_trae_report(&partial);
        assert!(!ok && !already && status == "failed");
        assert!(message.contains("部分失败") && message.contains("成功 1") && message.contains("失败 1"), "{message}");

        // trae：没签也没失败（全部被跳过）⇒ ineligible
        let skipped = json!({"total": 0, "totalOk": 0, "already": 0, "failed": 0,
            "skipped": [{"reason": "jwt_expired"}, {"reason": "cooldown"}]});
        let (ok, _, status, message) = summarize_trae_report(&skipped);
        assert!(!ok && status == "ineligible");
        assert!(message.contains("2 个账号"), "{message}");

        // qoder：claimed（progress=true）
        let cycle = json!({"region": "cn", "total": 2, "okCount": 2, "earned": 200,
            "progress": true, "failures": 0, "retryAtMs": null});
        let (ok, already, status, message) = summarize_qoder_cycle(&cycle);
        assert!(ok && !already && status == "claimed");
        assert!(message.contains("200"), "{message}");

        // qoder：ok 但本轮无新到账（今日已领 / 未到实例切换点）⇒ done
        let cycle = json!({"total": 2, "okCount": 2, "earned": 0, "progress": false, "failures": 0});
        let (ok, already, status, _) = summarize_qoder_cycle(&cycle);
        assert!(ok && already && status == "done");

        // qoder：有失败 ⇒ failed（即使有成功也不报 ok）
        let cycle = json!({"total": 2, "okCount": 1, "earned": 100, "progress": true, "failures": 1});
        let (ok, _, status, message) = summarize_qoder_cycle(&cycle);
        assert!(!ok && status == "failed");
        assert!(message.contains("部分失败") && message.contains("失败 1"), "{message}");

        // qoder：全部未开放（okCount=0 且无失败）⇒ ineligible
        let cycle = json!({"total": 1, "okCount": 0, "earned": 0, "progress": false, "failures": 0});
        let (ok, _, status, message) = summarize_qoder_cycle(&cycle);
        assert!(!ok && status == "ineligible");
        assert!(message.contains("共 1 个"), "{message}");
    }

    #[test]
    fn balance_probe_notifies_triggered_alerts_dedupes_per_local_day_and_targets_channel() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        let now = 1_780_000_000_000i64;
        let day = local_day_key(now);
        save_provider(json!({
            "id": "p-alert",
            "name": "告警供应商",
            "baseUrl": "https://api.example.com/v1",
            "apiKey": "sk-alert-key-1234",
            "quota": {
                "balanceProbe": {"path": "/balance"},
                "budget": 100.0,
                "alerts": [
                    {"atPct": 50.0, "channel": "飞书主渠道"},
                    {"atPct": 80.0},
                    {"atPct": 95.0, "enabled": false}
                ]
            }
        }));
        let transport = FnTransport(|_: &QuotaHttpRequest| Ok(ok_response(200, r#"{"balance": 30.0}"#)));
        type SentFields = Vec<(Option<String>, String, String, Value)>;
        let sent: std::cell::RefCell<SentFields> =
            std::cell::RefCell::new(Vec::new());
        let sink = |title: &str, body: &str, target: Option<&str>, fields: Value| -> Option<&'static str> {
            sent.borrow_mut()
                .push((target.map(str::to_string), title.to_string(), body.to_string(), fields));
            None
        };

        // 余额 30 / 预算 100 ⇒ usedPct = 70% ⇒ 50 触发（定向「飞书主渠道」）；80 未触发、95 停用。
        let out = balance_probe_with_notifier(&json!({"id": "p-alert"}), &transport, now, &sink).unwrap();
        assert_eq!(out["triggered"], json!(true));
        let notes = &out["alertNotifications"];
        assert_eq!(notes["triggered"], json!(1));
        assert_eq!(notes["pending"], json!(1));
        assert_eq!(notes["dispatched"], json!(1));
        assert_eq!(notes["skipped"], json!(0));
        assert_eq!(notes["day"], json!(day));
        assert_eq!(notes["results"][0]["status"], json!("dispatched"));
        assert_eq!(notes["results"][0]["target"], json!("飞书主渠道"));
        assert_eq!(notes["results"][0]["dedupKey"], json!(format!("p-alert:50:{day}")));
        {
            let sent = sent.borrow();
            assert_eq!(sent.len(), 1);
            let (target, title, body, fields) = &sent[0];
            assert_eq!(target.as_deref(), Some("飞书主渠道"));
            assert!(title.contains("告警供应商") && title.contains("70.0%") && title.contains("50.0%"), "{title}");
            assert!(body.contains("告警供应商") && body.contains("p-alert"), "{body}");
            assert!(body.contains("70.00") && body.contains("100.00"), "正文含已用(预算-余额=70)/预算: {body}");
            assert!(body.contains("50.0%"), "正文含阈值: {body}");
            assert_eq!(fields["providerId"], json!("p-alert"));
            assert_eq!(fields["atPct"], json!(50.0));
            assert_eq!(fields["usedPct"], json!(70.0));
            assert_eq!(fields["channel"], json!("飞书主渠道"));
        }
        // 状态文件写入当日去重键（provider + 阈值 + 本地日）。
        let state = load_state_provider("p-alert");
        assert_eq!(state["alertNotified"]["day"], json!(day));
        assert_eq!(state["alertNotified"]["keys"], json!([format!("p-alert:50:{day}")]));

        // 同日重复评估：已通知过 ⇒ 不再派发（不刷屏）。
        let out = balance_probe_with_notifier(&json!({"id": "p-alert"}), &transport, now, &sink).unwrap();
        assert_eq!(out["triggered"], json!(true));
        assert_eq!(out["alertNotifications"]["pending"], json!(0));
        assert_eq!(out["alertNotifications"]["dispatched"], json!(0));
        assert_eq!(out["alertNotifications"]["deduped"], json!(1));
        assert_eq!(sent.borrow().len(), 1, "同日已通知的阈值不得重复派发");

        // 余额 10 ⇒ usedPct = 90% ⇒ 80 阈值首次触发（50 已通知不重复）；缺省 channel=inapp ⇒ target None。
        let transport2 = FnTransport(|_: &QuotaHttpRequest| Ok(ok_response(200, r#"{"balance": 10.0}"#)));
        let out = balance_probe_with_notifier(&json!({"id": "p-alert"}), &transport2, now, &sink).unwrap();
        assert_eq!(out["alertNotifications"]["triggered"], json!(2));
        assert_eq!(out["alertNotifications"]["dispatched"], json!(1), "{out}");
        assert_eq!(out["alertNotifications"]["deduped"], json!(1));
        {
            let sent = sent.borrow();
            assert_eq!(sent.len(), 2);
            assert_eq!(sent[1].0, None, "inapp 缺省 ⇒ 不定向（走全部启用渠道）");
            assert!(sent[1].1.contains("80.0%"), "{}", sent[1].1);
        }
        assert_eq!(
            load_state_provider("p-alert")["alertNotified"]["keys"],
            json!([format!("p-alert:50:{day}"), format!("p-alert:80:{day}")])
        );

        // 次日同一阈值重新可通知：跨日不去重，状态里的 keys 只保留当日。
        let next_day = now + 24 * 3600 * 1000;
        let next_day_key = local_day_key(next_day);
        let out = balance_probe_with_notifier(&json!({"id": "p-alert"}), &transport2, next_day, &sink).unwrap();
        assert_eq!(out["alertNotifications"]["day"], json!(next_day_key));
        assert_eq!(out["alertNotifications"]["dispatched"], json!(2), "{out}");
        assert_eq!(sent.borrow().len(), 4);
        assert_eq!(
            load_state_provider("p-alert")["alertNotified"]["keys"],
            json!([
                format!("p-alert:50:{next_day_key}"),
                format!("p-alert:80:{next_day_key}")
            ])
        );
    }

    #[test]
    fn quota_alert_notify_gates_skip_without_marking_notified() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        let now = 1_780_000_000_000i64;
        let day = local_day_key(now);
        let month = local_month_key(now);
        save_provider(json!({
            "id": "p-gate",
            "name": "闸门",
            "baseUrl": "https://api.example.com/v1",
            "apiKey": "sk-gate-key-1234",
            "quota": {"budget": 100.0, "alerts": [{"atPct": 60.0}]}
        }));
        write_ledger(dir.path(), json!({
            "provider:p-gate": {"spentDailyUsd": 5.0, "spentMonthlyUsd": 70.0, "dayKey": day, "monthKey": month}
        }));

        // ① 通知中心默认关闭（无 notify.json）⇒ 默认派发器 skipped/disabled，0 出站，且不记「已通知」。
        let out = budget_status_with(&json!({"id": "p-gate"}), now).unwrap();
        assert_eq!(out["triggered"], json!(true));
        let notes = &out["alertNotifications"];
        assert_eq!(notes["triggered"], json!(1));
        assert_eq!(notes["pending"], json!(1));
        assert_eq!(notes["dispatched"], json!(0));
        assert_eq!(notes["skipped"], json!(1));
        assert_eq!(notes["results"][0]["status"], json!("skipped"));
        assert_eq!(notes["results"][0]["reason"], json!("disabled"));
        assert!(
            load_state_provider("p-gate").get("alertNotified").is_none(),
            "跳过的告警不得记为已通知"
        );

        let channel = notify::NotifyChannel {
            id: "c1".to_string(),
            name: "本地钩子".to_string(),
            kind: notify::NotifyKind::Generic,
            enabled: true,
            url: "http://127.0.0.1:1/never-called".to_string(),
            secret: String::new(),
            token: String::new(),
            chat_id: String::new(),
        };

        // ② 通知总开关开、但 quotaAlert 事件开关关 ⇒ event_disabled，仍 0 出站、不记已通知。
        notify::save_notify_config(notify::NotifyConfig {
            enabled: true,
            events: notify::NotifyEvents {
                schedule_result: true,
                credential_alert: true,
                quota_alert: false,
            },
            channels: vec![channel.clone()],
            ..notify::NotifyConfig::default()
        })
        .expect("保存通知配置");
        let out = budget_status_with(&json!({"id": "p-gate"}), now).unwrap();
        assert_eq!(out["alertNotifications"]["dispatched"], json!(0));
        assert_eq!(out["alertNotifications"]["results"][0]["reason"], json!("event_disabled"));
        assert!(load_state_provider("p-gate").get("alertNotified").is_none());

        // ③ 事件开、渠道启用，但当前是同步上下文（无 tokio 运行时）⇒ no_runtime，仍 0 出站、不记已通知。
        notify::save_notify_config(notify::NotifyConfig {
            enabled: true,
            events: notify::NotifyEvents::default(),
            channels: vec![channel],
            ..notify::NotifyConfig::default()
        })
        .expect("保存通知配置");
        let out = budget_status_with(&json!({"id": "p-gate"}), now).unwrap();
        assert_eq!(out["alertNotifications"]["dispatched"], json!(0), "{out}");
        assert_eq!(out["alertNotifications"]["results"][0]["reason"], json!("no_runtime"));
        assert!(load_state_provider("p-gate").get("alertNotified").is_none());

        // ④ usage_probe：注入假派发器 ⇒ 真正派发并写去重；同日重复评估 ⇒ 0 派发（deduped）。
        let sent = std::cell::RefCell::new(0usize);
        let sink = |_title: &str, _body: &str, _target: Option<&str>, _fields: Value| -> Option<&'static str> {
            *sent.borrow_mut() += 1;
            None
        };
        let panic_transport = FnTransport(|_: &QuotaHttpRequest| panic!("未配置 balanceProbe 不得发请求"));
        let out = usage_probe_with_notifier(&json!({"id": "p-gate"}), &panic_transport, now, &sink).unwrap();
        assert_eq!(out["triggered"], json!(true));
        assert_eq!(out["alertNotifications"]["dispatched"], json!(1));
        assert_eq!(*sent.borrow(), 1);
        assert_eq!(
            load_state_provider("p-gate")["alertNotified"]["keys"],
            json!([format!("p-gate:60:{day}")])
        );
        let out = usage_probe_with_notifier(&json!({"id": "p-gate"}), &panic_transport, now, &sink).unwrap();
        assert_eq!(out["alertNotifications"]["dispatched"], json!(0));
        assert_eq!(out["alertNotifications"]["deduped"], json!(1));
        assert_eq!(*sent.borrow(), 1, "同日重复评估不得再派发");
    }

    // ── ③ 订阅额度四态 + pace（P4 B4） ──

    fn local_ms(year: i32, month: u32, day: u32) -> i64 {
        use chrono::TimeZone;
        chrono::Local
            .with_ymd_and_hms(year, month, day, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis()
    }

    #[test]
    fn quota_state_derives_four_states_from_credential_and_observations() {
        let now = local_ms(2026, 12, 20);
        // 无凭据 ⇒ not_found（即使有旧观测）。
        let state = json!({"balance": {"at": now, "ok": true, "items": []}});
        let out = derive_quota_state(false, &state, now);
        assert_eq!(out["state"], json!("not_found"));
        assert_eq!(out["reason"], json!("no_credential"));
        assert_eq!(out["credentialFound"], json!(false));

        // 401 ⇒ expired（优先于「观测成功」判定）。
        let rejected = json!({"balance": {"at": now, "ok": false, "items": [
            {"keyId": "k1", "ok": false, "status": 401, "error": "余额探测失败: HTTP 401"}
        ]}});
        let out = derive_quota_state(true, &rejected, now);
        assert_eq!(out["state"], json!("expired"));
        assert_eq!(out["reason"], json!("credential_rejected"));
        assert_eq!(out["lastStatus"], json!(401));
        assert!(out["lastError"].as_str().unwrap().contains("401"));

        // 新鲜成功 ⇒ valid。
        let fresh = json!({"usage": {"at": now - 3_600_000, "ok": true}});
        let out = derive_quota_state(true, &fresh, now);
        assert_eq!(out["state"], json!("valid"));
        assert_eq!(out["lastProbeKind"], json!("usage"));

        // 超过 24h ⇒ refresh_pending（stale_observation）。
        let stale = json!({"balance": {"at": now - 25 * 3600 * 1000, "ok": true, "items": []}});
        let out = derive_quota_state(true, &stale, now);
        assert_eq!(out["state"], json!("refresh_pending"));
        assert_eq!(out["reason"], json!("stale_observation"));

        // 从未探测 ⇒ refresh_pending（never_probed）。
        let out = derive_quota_state(true, &json!({}), now);
        assert_eq!(out["state"], json!("refresh_pending"));
        assert_eq!(out["reason"], json!("never_probed"));

        // 可重试失败 ⇒ refresh_pending（probe_failed）。
        let failed = json!({"balance": {"at": now, "ok": false, "items": [
            {"keyId": "k1", "ok": false, "status": 500, "error": "余额探测失败: HTTP 500"}
        ]}});
        let out = derive_quota_state(true, &failed, now);
        assert_eq!(out["state"], json!("refresh_pending"));
        assert_eq!(out["reason"], json!("probe_failed"));
        assert_eq!(out["lastStatus"], json!(500));
    }

    #[test]
    fn pace_projects_early_exhaustion_and_reports_no_data_as_dash() {
        // 2026-12-10（12 月 31 天，已过 10 天，剩余 21 天）：已用 50 / 预算 100 ⇒ 日速度 5，10 天后撞线。
        let now = local_ms(2026, 12, 10);
        let out = compute_pace(50.0, Some(100.0), true, now);
        assert_eq!(out["available"], json!(true));
        assert_eq!(out["cycleStart"], json!("2026-12-01"));
        assert_eq!(out["cycleEnd"], json!("2026-12-31"));
        assert_eq!(out["totalDays"], json!(31));
        assert_eq!(out["elapsedDays"], json!(10));
        assert_eq!(out["remainingDays"], json!(21));
        assert_eq!(out["dailyAvgUsd"], json!(5.0));
        assert_eq!(out["projectedUsd"], json!(155.0));
        assert_eq!(out["daysToLimit"], json!(10));
        assert_eq!(out["projectedExceedDate"], json!("2026-12-20"));
        assert_eq!(out["willExceed"], json!(true));
        assert!(out["message"].as_str().unwrap().contains("提前撞线"));

        // 无账本数据 ⇒ available=false / no_data，数值为 null（UI 显示 —）。
        let out = compute_pace(0.0, Some(100.0), false, now);
        assert_eq!(out["available"], json!(false));
        assert_eq!(out["reason"], json!("no_data"));
        assert!(out["dailyAvgUsd"].is_null());
        assert!(out["projectedUsd"].is_null());
        assert!(out["projectedExceedDate"].is_null());
        assert_eq!(out["willExceed"], json!(false));

        // 未配置预算 ⇒ no_budget。
        let out = compute_pace(10.0, None, true, now);
        assert_eq!(out["available"], json!(false));
        assert_eq!(out["reason"], json!("no_budget"));

        // 速度低 ⇒ 不撞线，无撞线日期。
        let out = compute_pace(1.0, Some(100.0), true, local_ms(2026, 12, 30));
        assert_eq!(out["available"], json!(true));
        assert_eq!(out["willExceed"], json!(false));
        assert!(out["projectedExceedDate"].is_null());

        // ceil 后撞线天数 == 剩余天数（投影略超预算）：不能留下空日期。
        // 12-20：已过 20 天、剩 11 天；已用 10、预算 15.4 ⇒ 日速 0.5、预计 15.5。
        let out = compute_pace(10.0, Some(15.4), true, local_ms(2026, 12, 20));
        assert_eq!(out["willExceed"], json!(true));
        assert_eq!(out["daysToLimit"], json!(11));
        assert_eq!(out["projectedExceedDate"], json!("2026-12-31"));
        let message = out["message"].as_str().unwrap();
        assert!(message.contains("2026-12-31"), "{message}");
        assert!(!message.contains("将在  提前撞线"), "{message}");
    }

    #[test]
    fn quota_state_ignores_stale_or_partial_rejections() {
        let now = local_ms(2026, 12, 20);
        // 多 Key：一把 401 但整体 ok=true（仍有可用 Key）⇒ valid，不是 expired。
        let partial = json!({"balance": {"at": now, "ok": true, "items": [
            {"keyId": "k1", "ok": true, "status": 200, "amount": 10.0},
            {"keyId": "k2", "ok": false, "status": 401, "error": "余额探测失败: HTTP 401"}
        ]}});
        let out = derive_quota_state(true, &partial, now);
        assert_eq!(out["state"], json!("valid"));
        assert_eq!(out["reason"], json!("fresh_observation"));

        // 更晚的一次成功 usage 探测之后，更早余额的 401 不应继续判 expired。
        let superseded = json!({
            "balance": {"at": now - 60_000, "ok": false, "items": [
                {"keyId": "k1", "ok": false, "status": 401, "error": "余额探测失败: HTTP 401"}
            ]},
            "usage": {"at": now, "ok": true}
        });
        let out = derive_quota_state(true, &superseded, now);
        assert_eq!(out["state"], json!("valid"));
        assert_eq!(out["reason"], json!("fresh_observation"));

        // 最近一次余额探测整体失败且 401 ⇒ expired 仍然成立。
        let rejected = json!({"balance": {"at": now, "ok": false, "items": [
            {"keyId": "k1", "ok": false, "status": 401}
        ]}});
        assert_eq!(derive_quota_state(true, &rejected, now)["state"], json!("expired"));
    }

    #[test]
    fn budget_status_includes_quota_state_and_pace_from_ledger() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(dir.path().join(".buddy-switch")).unwrap();
        let now = local_ms(2026, 12, 10);
        save_provider(json!({
            "id": "p-pace",
            "name": "四态",
            "baseUrl": "https://api.example.com/v1",
            "apiKey": "sk-pace-key-1234",
            "quota": {"budget": 100.0}
        }));
        write_ledger(dir.path(), json!({
            "provider:p-pace": {"spentDailyUsd": 5.0, "spentMonthlyUsd": 50.0, "dayKey": local_day_key(now), "monthKey": local_month_key(now)}
        }));
        let out = budget_status_with(&json!({"id": "p-pace"}), now).unwrap();
        assert_eq!(out["quotaState"]["state"], json!("refresh_pending"));
        assert_eq!(out["quotaState"]["reason"], json!("never_probed"));
        assert_eq!(out["quotaState"]["credentialFound"], json!(true));
        assert_eq!(out["pace"]["available"], json!(true));
        assert_eq!(out["pace"]["willExceed"], json!(true));
        assert_eq!(out["pace"]["projectedExceedDate"], json!("2026-12-20"));
        assert!(out["pace"]["message"].as_str().unwrap().contains("提前撞线"));

        // 无凭据的供应商 ⇒ not_found（pace 仍按账本/预算给出，但 state 如实为未找到）。
        save_provider(json!({
            "id": "p-nocred",
            "name": "无凭据",
            "baseUrl": "https://api.example.com/v1",
            "quota": {"budget": 10.0}
        }));
        let out = budget_status_with(&json!({"id": "p-nocred"}), now).unwrap();
        assert_eq!(out["quotaState"]["state"], json!("not_found"));
        assert_eq!(out["quotaState"]["credentialFound"], json!(false));
        assert_eq!(out["pace"]["available"], json!(false));
        assert_eq!(out["pace"]["reason"], json!("no_data"));
    }

    #[test]
    fn reset_reminder_flags_soon_reset_with_unused_quota_once_per_run() {
        use crate::modules::upstream_accounts::AccountQuotaWindow;
        let now = 1_000_000_000_000i64;
        let hour = 3_600_000i64;
        let window = |id: &str, used: Option<f64>, limit: Option<f64>, reset_in_ms: Option<i64>| {
            AccountQuotaWindow {
                id: id.to_string(),
                used,
                limit,
                reset_at: reset_in_ms.map(|ms| now + ms),
                label: None,
            }
        };
        let marks: HashMap<String, ResetReminderMark> = HashMap::new();

        // 7d 窗口 3 小时后重置且只用了 20% ⇒ 提醒。
        let plans = plan_reset_reminders(
            "acc-1",
            "我的账号",
            &[window("7d", Some(20.0), Some(100.0), Some(3 * hour))],
            &marks,
            now,
        );
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].window_id, "7d");
        assert!((plans[0].used_pct - 20.0).abs() < 1e-9);
        assert!(plans[0].title.contains("额度重置提醒"));
        assert!(plans[0].body.contains("我的账号"));

        // 同一次重置（reset_at 相差 10 分钟内）已提醒过 ⇒ 不重复。
        let mut same_run = HashMap::new();
        same_run.insert(
            "acc-1|7d".to_string(),
            ResetReminderMark { at: now - hour, until: now + 3 * hour + 2 * 60 * 1000 },
        );
        assert!(plan_reset_reminders(
            "acc-1",
            "我的账号",
            &[window("7d", Some(20.0), Some(100.0), Some(3 * hour))],
            &same_run,
            now,
        )
        .is_empty());

        // 新的窗口周期（reset_at 差 > 10 分钟）⇒ 再次提醒。
        let mut new_run = HashMap::new();
        new_run.insert(
            "acc-1|7d".to_string(),
            ResetReminderMark { at: now - 6 * hour, until: now + 3 * hour },
        );
        assert_eq!(
            plan_reset_reminders(
                "acc-1",
                "我的账号",
                &[window("7d", Some(20.0), Some(100.0), Some(10 * hour))],
                &new_run,
                now,
            )
            .len(),
            1
        );

        // 已用 >= 85% / 超出 24h 提醒窗 / 已过期 / 小时级短窗口 / 字段缺失 ⇒ 都不提醒。
        for w in [
            window("7d", Some(85.0), Some(100.0), Some(3 * hour)),
            window("7d", Some(20.0), Some(100.0), Some(25 * hour)),
            window("7d", Some(20.0), Some(100.0), Some(-hour)),
            window("5h", Some(10.0), Some(100.0), Some(2 * hour)),
            window("hourly", Some(10.0), Some(100.0), Some(2 * hour)),
            window("7d", None, Some(100.0), Some(3 * hour)),
            window("7d", Some(20.0), None, Some(3 * hour)),
            window("7d", Some(20.0), Some(0.0), Some(3 * hour)),
            window("7d", Some(20.0), Some(100.0), None),
        ] {
            assert!(
                plan_reset_reminders("acc-1", "", &[w.clone()], &marks, now).is_empty(),
                "不应提醒：{w:?}"
            );
        }
    }
}