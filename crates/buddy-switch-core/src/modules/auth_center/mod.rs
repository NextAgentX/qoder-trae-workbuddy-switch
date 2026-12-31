//! 授权中心 P0 执行层（`buddy_switch_core::modules::auth_center`）。
//!
//! # 定位（spec `docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md` §4.5 / §6.1）
//!
//! - **一账号**：授权账号与手动账号同属 `upstream_accounts` 账本（不建第二本账）；
//!   [`overview`] 提供唯一统一投影 `accounts_overview`，不建 `/api/auth-center/*` 平行命令族。
//! - **一目录**：服务目录 = `upstream_providers::registry()` 的 `auth` 能力块（不建第二张注册表）。
//! - 13 个公开入口统一签名 `pub fn xxx(payload: serde_json::Value) -> Result<serde_json::Value, String>`，
//!   出参 / 入参全部 camelCase，与 HTTP / Tauri 双通道同契约。
//! - HTTP 经 [`http::HttpTransport`] 注入（生产 [`http::ReqwestTransport`]，测试 `FakeTransport`），
//!   adapter 只做纯函数请求构造 / 响应解析。
//!
//! # 已接入（P0 + P1）
//!
//! - P0 三家：`codex`（device / browser PKCE / 粘贴回调 / 额度 / relogin）、`copilot`（GitHub 设备码 +
//!   GHE 域 + 额度 / relogin）、`grokbuild`（xAI OIDC 设备码 / relogin）。
//! - P1 七家：`claude`（CLI 登录 + 快照收录 + 写回原生槽 + 额度 + 终端入口）、`kimi`（设备码 +
//!   原生凭据收录/写回 + 额度）、`dsh`（browser 授权页 + 粘贴回调兑换 + 钱包额度 + 收录）、
//!   `agy`（仅本地：CLI 登录 + 系统钥匙串槽位 + 当前账号额度）、`workbuddy`（快照收录/写回 +
//!   需关客户端进程守卫 + 额度）、`codebuddy`（CLI 登录 / 快照收录 + 写回 + 额度）、
//!   `qoder`（browser 授权页 + 轮询 + 收录 + CLI 槽位切换 + 额度）。
//! - 需要关客户端的服务（workbuddy / codebuddy / qoder / agy）在 `switch_app` 做真实进程探测：
//!   应用运行中返回 `{ok:false, appRunning:true}`（不写盘、不改在用标记）。
//!
//! 兼容：`login_start` 的 method 同时接受前端契约字面量（`device|browser|paste|cli|snapshot`）
//! 与内部规范名（`deviceCode|browserPkce|pasteCallback|cliSignin|snapshotCollect`）。

pub mod adapters;
pub mod flow;
pub mod http;
pub mod native;
pub mod overview;

use serde_json::{json, Value};

use self::adapters::{
    agy, claude, codebuddy, codex, copilot, dsh, kimi, qoder as qoder_adapter, workbuddy, xai,
    DevicePoll, NativeAccount, SwitchOutcome,
};
use self::flow::{FlowKind, FlowRecord, FlowState};
use self::http::{HttpResponse, HttpTransport, ReqwestTransport};
use super::upstream_accounts::{
    self, AccountIdentity, AccountQuotaCache, AuthorizedAccountInput,
};
use super::upstream_providers;

// ─────────────────────────── 公共入口（13 条） ───────────────────────────

/// `accounts_overview({ agentId? })` → `{ agents: AgentAccountsView[] }`。
pub fn accounts_overview(payload: Value) -> Result<Value, String> {
    overview::build(&payload)
}

/// `accounts_login_start({ agentId, method, options? })` → `{ flowId, kind, url?, userCode?, verifyUrl?, expiresAt? }`。
pub fn login_start(payload: Value) -> Result<Value, String> {
    login_start_with(&payload, &ReqwestTransport::new())
}

/// `accounts_login_poll({ flowId })` → `{ status, accountId?, error? }`。
pub fn login_poll(payload: Value) -> Result<Value, String> {
    login_poll_with(&payload, &ReqwestTransport::new())
}

/// `accounts_login_submit({ flowId, codeOrUrl })` → 同 poll（粘贴回调 / 授权码）。
pub fn login_submit(payload: Value) -> Result<Value, String> {
    login_submit_with(&payload, &ReqwestTransport::new())
}

/// `accounts_login_cancel({ flowId })` → `{ ok }`。
pub fn login_cancel(payload: Value) -> Result<Value, String> {
    login_cancel_with(&payload)
}

/// `accounts_collect({ agentId })` → `{ accountId }`（显式收录当前登录；P0 未接线）。
pub fn collect(payload: Value) -> Result<Value, String> {
    collect_with(&payload)
}

/// `accounts_set_default({ agentId, accountId })` → `{ ok }`（每 Agent 至多 1 个默认）。
pub fn set_default(payload: Value) -> Result<Value, String> {
    set_default_with(&payload)
}

/// `accounts_switch_app({ agentId, accountId })` → `{ ok, requiresRestart, appRunning? }`。
pub fn switch_app(payload: Value) -> Result<Value, String> {
    switch_app_with(&payload)
}

/// `accounts_relogin({ accountId })` → 同 login/start（同一行刷新凭据，保留绑定与统计）。
pub fn relogin(payload: Value) -> Result<Value, String> {
    relogin_with(&payload, &ReqwestTransport::new())
}

/// `accounts_remove_preview({ accountId })` → `{ impact: { isDefault, inUse, providerRefs, agentBindings, keyScopes } }`。
pub fn remove_preview(payload: Value) -> Result<Value, String> {
    remove_preview_with(&payload)
}

/// `accounts_remove({ accountId })` → `{ ok }`（与既有 delete 共用同一 core 函数）。
pub fn remove(payload: Value) -> Result<Value, String> {
    remove_with(&payload)
}

/// `accounts_quota_refresh({ accountId?, agentId?, all? })` → `{ refreshed }`。
pub fn quota_refresh(payload: Value) -> Result<Value, String> {
    quota_refresh_with(&payload, &ReqwestTransport::new())
}

/// `accounts_open_terminal({ accountId })` → `{ ok }`（仅 `auth.switch.terminalEntry` 服务）。
pub fn open_terminal(payload: Value) -> Result<Value, String> {
    open_terminal_with(&payload)
}

// ─────────────────────────── 入参 / 错误辅助 ───────────────────────────

fn required_str(payload: &Value, key: &str) -> Result<String, String> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("缺少必填参数 {key}"))
}

fn optional_str(payload: &Value, key: &str) -> Option<String> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn coded(code: &str, message: impl Into<String>) -> String {
    crate::modules::providers::coded_error(code, message)
}

fn response_error(what: &str, response: &HttpResponse) -> String {
    let detail = response
        .body
        .get("error_description")
        .and_then(Value::as_str)
        .or_else(|| response.body.get("error").and_then(Value::as_str))
        .or_else(|| response.body.get("raw").and_then(Value::as_str))
        .unwrap_or("未知错误");
    format!("{what} 失败（HTTP {}）: {detail}", response.status)
}

fn ensure_ok(what: &str, response: HttpResponse) -> Result<Value, String> {
    if response.is_success() {
        Ok(response.body)
    } else {
        Err(response_error(what, &response))
    }
}

fn agent_capability(agent_id: &str) -> Result<upstream_providers::AgentAuthCapability, String> {
    let meta = upstream_providers::provider(agent_id)
        .ok_or_else(|| format!("未知 Agent: {agent_id}"))?;
    meta.auth
        .ok_or_else(|| format!("该 Agent 未接入授权中心: {agent_id}"))
}

/// 前端契约的 method 字面量 → 内部规范名（两套都接受，向后兼容）。
fn normalize_method(method: &str) -> &str {
    match method.trim() {
        "device" => "deviceCode",
        "browser" => "browserPkce",
        "paste" => "pasteCallback",
        "cli" => "cliSignin",
        "snapshot" => "snapshotCollect",
        other => other,
    }
}

fn cli_login_hint(agent_id: &str) -> &'static str {
    match agent_id {
        "claude" => "请在终端执行 `claude auth login` 完成登录，再回到这里点「我已完成登录」",
        "agy" => "请在终端执行 `agy`（Antigravity CLI）并按其提示完成登录，再回到这里点「我已完成登录」",
        "codebuddy" => "请在终端执行 CodeBuddy CLI 登录（或直接登录 CodeBuddy 客户端），完成后点「我已完成登录」",
        "dsh" => "请在终端启动 DSH 并完成 DeepSeek 账号登录，完成后点「我已完成登录」",
        _ => "请先在官方客户端 / CLI 完成登录，再点「我已完成登录」",
    }
}

fn method_allowed(cap: &upstream_providers::AgentAuthCapability, method: &str) -> Result<(), String> {
    let allowed = match method {
        "deviceCode" => cap.login.device_code,
        "browserPkce" => cap.login.browser_pkce,
        "pasteCallback" => cap.login.paste_callback,
        "cliSignin" => cap.login.cli_signin,
        "snapshotCollect" => cap.login.snapshot_collect,
        "manual" => cap.login.manual,
        other => return Err(format!("未知登录方式: {other}")),
    };
    if !allowed {
        return Err(format!("该服务不支持登录方式 {method}"));
    }
    Ok(())
}

/// 默认账号作用域：`auth` 服务取注册表 `account_scopes` 首个。
fn default_scope(agent_id: &str) -> Result<String, String> {
    let meta = upstream_providers::provider(agent_id)
        .ok_or_else(|| format!("未知 Agent: {agent_id}"))?;
    meta.account_scopes
        .first()
        .cloned()
        .ok_or_else(|| format!("{agent_id} 未配置账号作用域"))
}

/// 把新流程写进内存 store 并返回对外 `login_start` 出参。
fn register_flow(record: FlowRecord) -> Value {
    let expires_at = record.expires_at;
    let flow_id = record.id.clone();
    let kind = record.kind.as_str().to_string();
    let url = record.url.clone();
    let user_code = record.user_code.clone();
    let verify_url = record.verify_url.clone();
    flow::insert(record);
    json!({
        "flowId": flow_id,
        "kind": kind,
        "url": url,
        "userCode": user_code,
        "verifyUrl": verify_url,
        "expiresAt": expires_at,
    })
}

fn fresh_flow_view(flow: &FlowRecord, now: i64) -> Value {
    flow.poll_view(now)
}

// ─────────────────────────── login_start ───────────────────────────

pub(crate) fn login_start_with(
    payload: &Value,
    transport: &dyn HttpTransport,
) -> Result<Value, String> {
    let agent_id = required_str(payload, "agentId")?;
    let method = required_str(payload, "method")?;
    let options = payload.get("options").cloned().unwrap_or(Value::Null);
    login_start_inner(&agent_id, &method, &options, None, transport)
}

fn login_start_inner(
    agent_id: &str,
    raw_method: &str,
    options: &Value,
    relogin_account_id: Option<&str>,
    transport: &dyn HttpTransport,
) -> Result<Value, String> {
    let method = normalize_method(raw_method);
    let cap = agent_capability(agent_id)?;
    method_allowed(&cap, method)?;
    let now = flow::now_millis();
    let id = uuid::Uuid::new_v4().to_string();

    let record = match (agent_id, method) {
        ("codex", "deviceCode") => {
            let response = transport.send(&codex::device_start_request())?;
            let body = ensure_ok("Codex 设备码申请", response)?;
            let start = codex::parse_device_start(&body)?;
            let expires_at = now + (start.expires_in as i64) * 1000;
            FlowRecord {
                id,
                agent_id: agent_id.to_string(),
                method: method.to_string(),
                kind: FlowKind::Device,
                state: FlowState::Pending,
                created_at: now,
                expires_at,
                user_code: Some(start.user_code),
                verify_url: Some(start.verify_url),
                device_code: Some(start.device_code),
                interval_secs: start.interval_secs,
                url: None,
                code_verifier: None,
                oauth_state: None,
                relogin_account_id: relogin_account_id.map(str::to_string),
                meta: json!({ "redirectUri": codex::DEVICE_REDIRECT_URI }),
                error: None,
            }
        }
        ("codex", "browserPkce") | ("codex", "pasteCallback") => {
            let start = codex::start_browser_pkce();
            let kind = if method == "browserPkce" {
                FlowKind::Browser
            } else {
                FlowKind::Paste
            };
            FlowRecord {
                id,
                agent_id: agent_id.to_string(),
                method: method.to_string(),
                kind,
                state: FlowState::Pending,
                created_at: now,
                expires_at: now + flow::DEFAULT_TTL_MS,
                user_code: None,
                verify_url: None,
                device_code: None,
                interval_secs: 0,
                url: Some(start.url),
                code_verifier: Some(start.code_verifier),
                oauth_state: Some(start.state),
                relogin_account_id: relogin_account_id.map(str::to_string),
                meta: json!({ "redirectUri": codex::BROWSER_REDIRECT_URI }),
                error: None,
            }
        }
        ("copilot", "deviceCode") => {
            let raw_domain = options
                .get("domain")
                .and_then(Value::as_str)
                .or_else(|| options.get("gheDomain").and_then(Value::as_str))
                .unwrap_or(copilot::DEFAULT_DOMAIN);
            let domain = copilot::normalize_domain(raw_domain)?;
            let response = transport.send(&copilot::device_start_request(&domain))?;
            let body = ensure_ok("GitHub 设备码申请", response)?;
            let start = copilot::parse_device_start(&body)?;
            let expires_at = now + (start.expires_in as i64) * 1000;
            FlowRecord {
                id,
                agent_id: agent_id.to_string(),
                method: method.to_string(),
                kind: FlowKind::Device,
                state: FlowState::Pending,
                created_at: now,
                expires_at,
                user_code: Some(start.user_code),
                verify_url: Some(start.verify_url),
                device_code: Some(start.device_code),
                interval_secs: start.interval_secs,
                url: None,
                code_verifier: None,
                oauth_state: None,
                relogin_account_id: relogin_account_id.map(str::to_string),
                meta: json!({ "domain": domain }),
                error: None,
            }
        }
        ("grokbuild", "deviceCode") => {
            let discovery_body = ensure_ok(
                "xAI OIDC discovery",
                transport.send(&xai::discovery_request())?,
            )?;
            let discovery = xai::parse_discovery(&discovery_body)?;
            let response = transport.send(&xai::device_start_request(&discovery))?;
            let body = ensure_ok("xAI 设备码申请", response)?;
            let start = xai::parse_device_start(&body)?;
            let expires_at = now + (start.expires_in as i64) * 1000;
            FlowRecord {
                id,
                agent_id: agent_id.to_string(),
                method: method.to_string(),
                kind: FlowKind::Device,
                state: FlowState::Pending,
                created_at: now,
                expires_at,
                user_code: Some(start.user_code),
                verify_url: Some(start.verify_url),
                device_code: Some(start.device_code),
                interval_secs: start.interval_secs,
                url: None,
                code_verifier: None,
                oauth_state: None,
                relogin_account_id: relogin_account_id.map(str::to_string),
                meta: json!({
                    "discovery": {
                        "deviceAuthorizationEndpoint": discovery.device_authorization_endpoint,
                        "tokenEndpoint": discovery.token_endpoint,
                    }
                }),
                error: None,
            }
        }
        ("kimi", "deviceCode") => {
            let response = transport.send(&kimi::device_start_request())?;
            let body = ensure_ok("Kimi 设备码申请", response)?;
            let start = kimi::parse_device_start(&body)?;
            let expires_at = now + (start.expires_in as i64) * 1000;
            FlowRecord {
                id,
                agent_id: agent_id.to_string(),
                method: method.to_string(),
                kind: FlowKind::Device,
                state: FlowState::Pending,
                created_at: now,
                expires_at,
                user_code: Some(start.user_code),
                verify_url: Some(start.verify_url),
                device_code: Some(start.device_code),
                interval_secs: start.interval_secs,
                url: None,
                code_verifier: None,
                oauth_state: None,
                relogin_account_id: relogin_account_id.map(str::to_string),
                meta: json!({}),
                error: None,
            }
        }
        ("dsh", "browserPkce") => {
            let (request, meta) = dsh::auth_init_request()?;
            let response = transport.send(&request)?;
            let body = ensure_ok("DeepSeek 登录发起", response)?;
            let start = dsh::parse_auth_init(&body)?;
            let expires_at = now + ((start.expires_in.max(60)) as i64) * 1000;
            FlowRecord {
                id,
                agent_id: agent_id.to_string(),
                method: method.to_string(),
                kind: FlowKind::Browser,
                state: FlowState::Pending,
                created_at: now,
                expires_at,
                user_code: None,
                verify_url: None,
                device_code: None,
                interval_secs: 0,
                url: Some(start.authorize_url),
                code_verifier: meta.get("verifier").and_then(Value::as_str).map(str::to_string),
                oauth_state: meta.get("state").and_then(Value::as_str).map(str::to_string),
                relogin_account_id: relogin_account_id.map(str::to_string),
                meta: json!({
                    "authorizeId": start.authorize_id,
                    "redirectUri": meta.get("redirectUri").cloned().unwrap_or(Value::Null),
                    "deviceId": meta.get("deviceId").cloned().unwrap_or(Value::Null),
                }),
                error: None,
            }
        }
        // claude / codebuddy / agy：CLI 登录（含 agy 的 browser/paste 口径）——流程内不联网，
        // 由用户在官方 CLI 完成登录后在界面确认，`login_submit` 读本机原生登录态入库。
        // dsh 的 cliSignin / snapshotCollect 同属「确认后读原生登录」。
        ("claude", "cliSignin")
        | ("claude", "pasteCallback")
        | ("agy", "cliSignin")
        | ("agy", "pasteCallback")
        | ("agy", "browserPkce")
        | ("codebuddy", "cliSignin")
        | ("dsh", "cliSignin") => FlowRecord {
            id,
            agent_id: agent_id.to_string(),
            method: method.to_string(),
            kind: FlowKind::Cli,
            state: FlowState::Pending,
            created_at: now,
            expires_at: now + flow::DEFAULT_TTL_MS,
            user_code: None,
            verify_url: None,
            device_code: None,
            interval_secs: 0,
            url: None,
            code_verifier: None,
            oauth_state: None,
            relogin_account_id: relogin_account_id.map(str::to_string),
            meta: json!({ "hint": cli_login_hint(agent_id) }),
            error: None,
        },
        // 快照收录流：前端在 `accountsCollect` 后关闭流程卡；`login_submit` 也兼容为读原生登录。
        (_, "snapshotCollect") => FlowRecord {
            id,
            agent_id: agent_id.to_string(),
            method: method.to_string(),
            kind: FlowKind::Snapshot,
            state: FlowState::Pending,
            created_at: now,
            expires_at: now + flow::DEFAULT_TTL_MS,
            user_code: None,
            verify_url: None,
            device_code: None,
            interval_secs: 0,
            url: None,
            code_verifier: None,
            oauth_state: None,
            relogin_account_id: relogin_account_id.map(str::to_string),
            meta: json!({ "hint": cli_login_hint(agent_id) }),
            error: None,
        },
        ("qoder", "browserPkce") => {
            let region = qoder_region(options);
            let start = qoder_adapter::login_start(region)?;
            let expires_at = now + (start.expires_in_secs.max(1) as i64) * 1000;
            FlowRecord {
                id,
                agent_id: agent_id.to_string(),
                method: method.to_string(),
                kind: FlowKind::Browser,
                state: FlowState::Pending,
                created_at: now,
                expires_at,
                user_code: None,
                verify_url: None,
                device_code: None,
                interval_secs: 0,
                url: Some(start.url),
                code_verifier: None,
                oauth_state: None,
                relogin_account_id: relogin_account_id.map(str::to_string),
                meta: json!({ "region": region, "loginId": start.login_id }),
                error: None,
            }
        }
        _ => {
            return Err(format!(
                "{agent_id} 的 {method} 登录流程尚未接入"
            ));
        }
    };

    Ok(register_flow(record))
}

/// Qoder 区域：`options.region`（"cn" / "global"，大小写容忍），缺省 `cn`。
fn qoder_region(options: &Value) -> &'static str {
    match options.get("region").and_then(Value::as_str).map(str::trim) {
        Some(value) if value.eq_ignore_ascii_case("global") => "global",
        Some(value) if value.eq_ignore_ascii_case("intl") => "global",
        _ => "cn",
    }
}

// ─────────────────────────── login_poll ───────────────────────────

pub(crate) fn login_poll_with(
    payload: &Value,
    transport: &dyn HttpTransport,
) -> Result<Value, String> {
    let flow_id = required_str(payload, "flowId")?;
    let now = flow::now_millis();
    let Some(flow) = flow::refresh_expiry(&flow_id) else {
        return Ok(json!({
            "status": "expired",
            "accountId": Value::Null,
            "error": "登录流程不存在或已过期，请重新发起",
        }));
    };
    if flow.state.is_terminal() {
        return Ok(fresh_flow_view(&flow, now));
    }
    if flow.kind != FlowKind::Device {
        // Qoder 的 browser 流由登录会话轮询取令牌（不依赖回调端口）；
        // 其它 browser / paste / cli / snapshot 流等待用户在界面上确认。
        if flow.kind == FlowKind::Browser && flow.agent_id == "qoder" {
            return Ok(poll_qoder_browser(&flow_id, &flow, now));
        }
        return Ok(fresh_flow_view(&flow, now));
    }

    match flow.agent_id.as_str() {
        "codex" => poll_codex_device(&flow_id, &flow, transport, now),
        "copilot" => poll_copilot_device(&flow_id, &flow, transport, now),
        "grokbuild" => poll_xai_device(&flow_id, &flow, transport, now),
        "kimi" => poll_kimi_device(&flow_id, &flow, transport, now),
        other => {
            let message = format!("{other} 的设备码轮询尚未接入");
            flow::mark_error(&flow_id, &message, now);
            Ok(json!({ "status": "error", "accountId": Value::Null, "error": message }))
        }
    }
}

/// Kimi 设备码轮询：待授权 / 慢下来 / 过期 / 拒绝 / 成功（成功后拉 `/me` 身份并入库）。
fn poll_kimi_device(
    flow_id: &str,
    flow: &FlowRecord,
    transport: &dyn HttpTransport,
    now: i64,
) -> Result<Value, String> {
    let Some(device_code) = flow.device_code.as_deref() else {
        return Ok(mark_error_view(flow_id, "登录流程缺少设备码", now));
    };
    let response = transport.send(&kimi::device_poll_request(device_code))?;
    match kimi::parse_device_poll(response.status, &response.body) {
        DevicePoll::Pending | DevicePoll::SlowDown(_) => Ok(pending_view()),
        DevicePoll::Expired => Ok(mark_expired(flow_id, "Kimi 设备码已过期，请重新发起登录")),
        DevicePoll::Denied(message) => Ok(mark_error_view(flow_id, &message, now)),
        DevicePoll::Failed(message) => Ok(mark_error_view(flow_id, &message, now)),
        DevicePoll::Authorized {
            access_token,
            refresh_token,
            expires_at,
        } => {
            // 身份拉取失败不阻断入库（identity 留空即可）。
            let identity = match transport.send(&kimi::identity_request(&access_token)) {
                Ok(response) if response.is_success() => kimi::parse_identity(&response.body),
                _ => AccountIdentity::default(),
            };
            let collected =
                kimi::native_from_tokens(&access_token, refresh_token.as_deref(), expires_at, identity);
            Ok(finish_login_native(flow_id, flow, collected, now))
        }
    }
}

/// Qoder 浏览器授权轮询（复用 `qoder::oauth::login_poll_for`）。
fn poll_qoder_browser(flow_id: &str, flow: &FlowRecord, now: i64) -> Value {
    let region = flow
        .meta
        .get("region")
        .and_then(Value::as_str)
        .unwrap_or("cn")
        .to_string();
    let Some(login_id) = flow.meta.get("loginId").and_then(Value::as_str) else {
        return mark_error_view(flow_id, "登录流程缺少 Qoder loginId", now);
    };
    match qoder_adapter::login_poll(&region, login_id) {
        qoder_adapter::QoderPoll::Pending | qoder_adapter::QoderPoll::SlowDown => pending_view(),
        qoder_adapter::QoderPoll::Expired => mark_expired(flow_id, "Qoder 登录已过期，请重新发起"),
        qoder_adapter::QoderPoll::Denied(message) => mark_error_view(flow_id, &message, now),
        qoder_adapter::QoderPoll::Done { account } => {
            finish_login_native(flow_id, flow, *account, now)
        }
    }
}

/// 本机原生登录态读取（快照 / CLI 确认 / relogin 快照型共用）。
fn collect_native_for_agent(agent_id: &str) -> Result<Option<NativeAccount>, String> {
    match agent_id {
        "claude" => claude::collect_native(),
        "kimi" => kimi::collect_native(),
        "dsh" => dsh::collect_native(),
        "agy" => agy::collect_native(),
        "workbuddy" => workbuddy::collect_native(),
        "codebuddy" => codebuddy::collect_native(),
        "qoder" => qoder_adapter::collect_native(),
        _ => Ok(None),
    }
}

/// 原生登录态 → 写账（`add_authorized`；`relogin_account_id` 存在时原地刷新该行）。
/// 返回落账后的 accountId；`in_use=true` 时同时把它标为在用。
fn upsert_collected(
    agent_id: &str,
    collected: NativeAccount,
    relogin_account_id: Option<&str>,
) -> Result<String, String> {
    let cap = agent_capability(agent_id)?;
    // 单账号服务（如 dsh）：本机登录态就是唯一账号，收录 / 登录直接原地刷新既有行，
    // 不按昵称新建第二行（否则 collect 与登录行会并存，账本出现「同一个本机账号两行」）。
    let single_account = !cap.accounts.multi;
    let effective_relogin: Option<String> = match relogin_account_id {
        Some(id) => Some(id.to_string()),
        None if single_account => upstream_accounts::account_records()
            .into_iter()
            .find(|record| record.agent_id == agent_id)
            .map(|record| record.id),
        None => None,
    };
    let relogin_account_id = effective_relogin.as_deref();
    let relogin_record = relogin_account_id.and_then(upstream_accounts::get_record);
    let scope = match &relogin_record {
        Some(record) => record.scope.clone(),
        None => default_scope(agent_id)?,
    };
    let NativeAccount {
        name,
        identity,
        credential,
        refresh_credential,
        envelope,
        expires_at,
        native_slot,
        in_use,
        credential_kind,
        secret_kind,
    } = collected;
    let name = match &relogin_record {
        Some(record) => record.name.clone(),
        None => {
            if name.trim().is_empty() {
                fallback_name(agent_id, &identity)
            } else {
                name
            }
        }
    };
    let envelope_text = serde_json::to_string(&envelope).unwrap_or_else(|_| "{}".to_string());
    let saved = upstream_accounts::add_authorized(AuthorizedAccountInput {
        agent_id,
        scope: &scope,
        name: &name,
        credential_kind,
        secret_kind,
        credential: &credential,
        refresh_credential: refresh_credential.as_deref(),
        secret_envelope: Some(&envelope_text),
        identity: Some(identity),
        quota: None,
        expires_at,
        native_slot,
        relogin_account_id,
    })?;
    let account_id = saved
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if in_use && (relogin_account_id.is_none() || single_account) {
        let _ = upstream_accounts::set_in_use(agent_id, &account_id);
    }
    Ok(account_id)
}

/// 收录 / CLI 确认 / Qoder 轮询成功 → 入库并把流程置 done。
fn finish_login_native(flow_id: &str, flow: &FlowRecord, collected: NativeAccount, now: i64) -> Value {
    match upsert_collected(&flow.agent_id, collected, flow.relogin_account_id.as_deref()) {
        Ok(account_id) => {
            flow::mark_done(flow_id, &account_id, now);
            json!({
                "status": "done",
                "accountId": account_id,
                "error": Value::Null,
            })
        }
        Err(message) => mark_error_view(flow_id, &message, now),
    }
}

fn mark_expired(flow_id: &str, message: &str) -> Value {
    flow::update(flow_id, |record| {
        record.state = FlowState::Expired;
        record.error = Some(message.to_string());
    });
    json!({ "status": "expired", "accountId": Value::Null, "error": message })
}

fn mark_error_view(flow_id: &str, message: &str, now: i64) -> Value {
    flow::mark_error(flow_id, message, now);
    json!({ "status": "error", "accountId": Value::Null, "error": message })
}

fn pending_view() -> Value {
    json!({ "status": "pending", "accountId": Value::Null, "error": Value::Null })
}

fn poll_codex_device(
    flow_id: &str,
    flow: &FlowRecord,
    transport: &dyn HttpTransport,
    now: i64,
) -> Result<Value, String> {
    let Some(device_code) = flow.device_code.as_deref() else {
        return Ok(mark_error_view(flow_id, "登录流程缺少设备码", now));
    };
    let user_code = flow.user_code.clone().unwrap_or_default();
    let response = transport.send(&codex::device_poll_request(device_code, &user_code))?;
    match codex::parse_device_poll(response.status, &response.body) {
        codex::DevicePoll::Pending => Ok(pending_view()),
        codex::DevicePoll::SlowDown(_) => Ok(pending_view()),
        codex::DevicePoll::Expired => {
            Ok(mark_expired(flow_id, "设备码已过期，请重新发起登录"))
        }
        codex::DevicePoll::Denied(message) => Ok(mark_error_view(flow_id, &message, now)),
        codex::DevicePoll::Failed(message) => Ok(mark_error_view(flow_id, &message, now)),
        codex::DevicePoll::Authorized {
            code,
            code_verifier,
        } => {
            let token_body = if code_verifier.trim().is_empty() {
                // 少数环境直接返回 access_token。
                json!({ "access_token": code })
            } else {
                let redirect_uri = flow
                    .meta
                    .get("redirectUri")
                    .and_then(Value::as_str)
                    .unwrap_or(codex::DEVICE_REDIRECT_URI);
                let exchange = transport.send(&codex::token_exchange_request(
                    &code,
                    &code_verifier,
                    redirect_uri,
                ))?;
                ensure_ok("Codex token 交换", exchange)?
            };
            let tokens = match codex::parse_token_response(&token_body) {
                Ok(tokens) => tokens,
                Err(message) => return Ok(mark_error_view(flow_id, &message, now)),
            };
            let identity = codex::identity_from_tokens(&tokens);
            let envelope = json!({
                "kind": "codex-oauth",
                "accessToken": tokens.access_token,
                "refreshToken": tokens.refresh_token,
                "idToken": tokens.id_token,
                "accountId": tokens.account_id,
            });
            finish_login(
                flow_id,
                flow,
                "codex-oauth",
                &tokens.access_token,
                tokens.refresh_token.as_deref(),
                &envelope,
                identity,
                tokens.expires_at,
                now,
            )
        }
    }
}

fn poll_copilot_device(
    flow_id: &str,
    flow: &FlowRecord,
    transport: &dyn HttpTransport,
    now: i64,
) -> Result<Value, String> {
    let Some(device_code) = flow.device_code.as_deref() else {
        return Ok(mark_error_view(flow_id, "登录流程缺少设备码", now));
    };
    let domain = flow
        .meta
        .get("domain")
        .and_then(Value::as_str)
        .unwrap_or(copilot::DEFAULT_DOMAIN)
        .to_string();
    let response = transport.send(&copilot::device_poll_request(&domain, device_code))?;
    match copilot::parse_device_poll(response.status, &response.body) {
        copilot::DevicePoll::Pending | copilot::DevicePoll::SlowDown(_) => Ok(pending_view()),
        copilot::DevicePoll::Expired => {
            Ok(mark_expired(flow_id, "设备码已过期，请重新发起登录"))
        }
        copilot::DevicePoll::Denied(message) | copilot::DevicePoll::Failed(message) => {
            Ok(mark_error_view(flow_id, &message, now))
        }
        copilot::DevicePoll::Authorized { access_token } => {
            let identity = match transport.send(&copilot::user_request(&domain, &access_token)) {
                Ok(user_response) if user_response.is_success() => copilot::parse_user(&user_response.body),
                _ => AccountIdentity::default(),
            };
            let envelope = json!({
                "kind": "copilot-oauth",
                "domain": domain,
                "accessToken": access_token,
                "identity": identity,
            });
            finish_login(
                flow_id,
                flow,
                "copilot-oauth",
                &access_token,
                None,
                &envelope,
                identity,
                None,
                now,
            )
        }
    }
}

fn poll_xai_device(
    flow_id: &str,
    flow: &FlowRecord,
    transport: &dyn HttpTransport,
    now: i64,
) -> Result<Value, String> {
    let Some(device_code) = flow.device_code.as_deref() else {
        return Ok(mark_error_view(flow_id, "登录流程缺少设备码", now));
    };
    let discovery_json = flow.meta.get("discovery").cloned().unwrap_or(Value::Null);
    let discovery = match (
        discovery_json.get("deviceAuthorizationEndpoint").and_then(Value::as_str),
        discovery_json.get("tokenEndpoint").and_then(Value::as_str),
    ) {
        (Some(device_endpoint), Some(token_endpoint)) => xai::Discovery {
            device_authorization_endpoint: device_endpoint.to_string(),
            token_endpoint: token_endpoint.to_string(),
            userinfo_endpoint: None,
        },
        _ => return Ok(mark_error_view(flow_id, "登录流程缺少 xAI 端点信息", now)),
    };
    let response = transport.send(&xai::device_poll_request(&discovery, device_code))?;
    match xai::parse_device_poll(response.status, &response.body) {
        xai::DevicePoll::Pending | xai::DevicePoll::SlowDown(_) => Ok(pending_view()),
        xai::DevicePoll::Expired => Ok(mark_expired(flow_id, "设备码已过期，请重新发起登录")),
        xai::DevicePoll::Denied(message) | xai::DevicePoll::Failed(message) => {
            Ok(mark_error_view(flow_id, &message, now))
        }
        xai::DevicePoll::Authorized(tokens) => {
            let identity = xai::identity_from_tokens(&tokens);
            let envelope = json!({
                "kind": "xai-oauth",
                "accessToken": tokens.access_token,
                "refreshToken": tokens.refresh_token,
                "idToken": tokens.id_token,
            });
            finish_login(
                flow_id,
                flow,
                "xai-oauth",
                &tokens.access_token,
                tokens.refresh_token.as_deref(),
                &envelope,
                identity,
                tokens.expires_at,
                now,
            )
        }
    }
}

/// 登录成功 → 落 `upstream_accounts` 账本（同一本账）→ 流程置 done。
#[allow(clippy::too_many_arguments)]
fn finish_login(
    flow_id: &str,
    flow: &FlowRecord,
    secret_kind: &str,
    access_token: &str,
    refresh_token: Option<&str>,
    envelope: &Value,
    identity: AccountIdentity,
    expires_at: Option<i64>,
    now: i64,
) -> Result<Value, String> {
    let scope = match flow.relogin_account_id.as_deref() {
        Some(account_id) => match upstream_accounts::get_record(account_id) {
            Some(record) => record.scope,
            None => default_scope(&flow.agent_id)?,
        },
        None => default_scope(&flow.agent_id)?,
    };
    let name = match flow.relogin_account_id.as_deref() {
        Some(account_id) => upstream_accounts::get_record(account_id)
            .map(|record| record.name)
            .unwrap_or_else(|| fallback_name(&flow.agent_id, &identity)),
        None => fallback_name(&flow.agent_id, &identity),
    };
    let envelope_text = serde_json::to_string(envelope).unwrap_or_else(|_| "{}".to_string());
    let saved = match upstream_accounts::add_authorized(AuthorizedAccountInput {
        agent_id: &flow.agent_id,
        scope: &scope,
        name: &name,
        credential_kind: "oauth",
        secret_kind,
        credential: access_token,
        refresh_credential: refresh_token,
        secret_envelope: Some(&envelope_text),
        identity: Some(identity),
        quota: None,
        expires_at,
        native_slot: None,
        relogin_account_id: flow.relogin_account_id.as_deref(),
    }) {
        Ok(saved) => saved,
        Err(message) => return Ok(mark_error_view(flow_id, &message, now)),
    };
    let account_id = saved
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    flow::mark_done(flow_id, &account_id, now);
    Ok(json!({
        "status": "done",
        "accountId": account_id,
        "error": Value::Null,
    }))
}

fn fallback_name(agent_id: &str, identity: &AccountIdentity) -> String {
    identity
        .login
        .clone()
        .filter(|login| !login.trim().is_empty())
        .unwrap_or_else(|| format!("{agent_id} 授权账号"))
}

// ─────────────────────────── login_submit ───────────────────────────

pub(crate) fn login_submit_with(
    payload: &Value,
    transport: &dyn HttpTransport,
) -> Result<Value, String> {
    let flow_id = required_str(payload, "flowId")?;
    // cli / snapshot 流前端传 ""；只有 codex(paste/browser) 与 dsh(browser) 真正消费粘贴内容。
    let code_or_url = payload
        .get("codeOrUrl")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let now = flow::now_millis();
    let Some(flow) = flow::refresh_expiry(&flow_id) else {
        return Ok(json!({
            "status": "expired",
            "accountId": Value::Null,
            "error": "登录流程不存在或已过期，请重新发起",
        }));
    };
    if flow.state.is_terminal() {
        return Ok(fresh_flow_view(&flow, now));
    }
    if flow.kind == FlowKind::Device {
        return Err("该登录流程是设备码流，请使用 accounts_login_poll 轮询，无需提交回调".to_string());
    }
    match flow.agent_id.as_str() {
        "codex" => {
            if code_or_url.is_empty() {
                return Ok(mark_error_view(&flow_id, "请粘贴回调地址或授权码", now));
            }
            submit_codex(&flow_id, &flow, &code_or_url, transport, now)
        }
        "dsh" => submit_dsh(&flow_id, &flow, &code_or_url, transport, now),
        "qoder" => Ok(poll_qoder_browser(&flow_id, &flow, now)),
        "claude" | "kimi" | "agy" | "workbuddy" | "codebuddy" => {
            // CLI 登录确认 / 快照收录确认：粘贴内容不参与换令牌，直接读本机原生登录态入库。
            match collect_native_for_agent(&flow.agent_id) {
                Ok(Some(collected)) => Ok(finish_login_native(&flow_id, &flow, collected, now)),
                Ok(None) => Ok(mark_error_view(
                    &flow_id,
                    &format!(
                        "未检测到本机 {} 登录：请先在官方客户端 / CLI 完成登录，再点「我已完成登录」",
                        flow.agent_id
                    ),
                    now,
                )),
                Err(message) => Ok(mark_error_view(&flow_id, &message, now)),
            }
        }
        other => Err(format!("{other} 的回调提交尚未接入")),
    }
}

/// Codex：粘贴回调地址 / 授权码 → 换令牌 → 入库。
fn submit_codex(
    flow_id: &str,
    flow: &FlowRecord,
    code_or_url: &str,
    transport: &dyn HttpTransport,
    now: i64,
) -> Result<Value, String> {
    let parsed = match codex::parse_callback_input(code_or_url) {
        Ok(parsed) => parsed,
        Err(message) => return Ok(mark_error_view(flow_id, &message, now)),
    };
    if let (Some(expected), Some(got)) = (flow.oauth_state.as_deref(), parsed.state.as_deref()) {
        if expected != got {
            return Ok(mark_error_view(
                flow_id,
                "state 不匹配（回调地址不属于本次登录流程），请重新发起",
                now,
            ));
        }
    }
    let redirect_uri = flow
        .meta
        .get("redirectUri")
        .and_then(Value::as_str)
        .unwrap_or(codex::BROWSER_REDIRECT_URI);
    let verifier = flow.code_verifier.clone().unwrap_or_default();
    let response = transport.send(&codex::token_exchange_request(
        &parsed.code,
        verifier.as_str(),
        redirect_uri,
    ))?;
    let exchange = match ensure_ok("Codex token 交换", response) {
        Ok(body) => body,
        Err(message) => return Ok(mark_error_view(flow_id, &message, now)),
    };
    let tokens = match codex::parse_token_response(&exchange) {
        Ok(tokens) => tokens,
        Err(message) => return Ok(mark_error_view(flow_id, &message, now)),
    };
    let identity = codex::identity_from_tokens(&tokens);
    let envelope = json!({
        "kind": "codex-oauth",
        "accessToken": tokens.access_token,
        "refreshToken": tokens.refresh_token,
        "idToken": tokens.id_token,
        "accountId": tokens.account_id,
    });
    finish_login(
        flow_id,
        flow,
        "codex-oauth",
        &tokens.access_token,
        tokens.refresh_token.as_deref(),
        &envelope,
        identity,
        tokens.expires_at,
        now,
    )
}

/// DSH（browser 流）：粘贴回调 URL / 查询串 / 裸授权码 → `auth_exchange` 换 grant → 入库。
fn submit_dsh(
    flow_id: &str,
    flow: &FlowRecord,
    code_or_url: &str,
    transport: &dyn HttpTransport,
    now: i64,
) -> Result<Value, String> {
    let params = adapters::parse_query_params(code_or_url);
    let code = params
        .iter()
        .find(|(key, _)| key == "code")
        .map(|(_, value)| value.trim().to_string())
        .filter(|code| !code.is_empty())
        .or_else(|| {
            let looks_like_url_or_query = code_or_url.contains("://")
                || code_or_url.contains('?')
                || code_or_url.contains('=')
                || code_or_url.contains('/');
            if looks_like_url_or_query || code_or_url.is_empty() {
                None
            } else {
                Some(code_or_url.to_string())
            }
        });
    let Some(code) = code else {
        return Ok(mark_error_view(
            flow_id,
            "没有在粘贴内容里找到授权码（code）：请粘贴浏览器地址栏里的完整回调地址",
            now,
        ));
    };
    if let Some((_, got_state)) = params.iter().find(|(key, _)| key == "state") {
        if let Some(expected) = flow.oauth_state.as_deref() {
            if expected != got_state.trim() {
                return Ok(mark_error_view(
                    flow_id,
                    "state 不匹配（回调地址不属于本次登录流程），请重新发起",
                    now,
                ));
            }
        }
    }
    let response = transport.send(&dsh::exchange_request(&code, &flow.meta))?;
    let body = match ensure_ok("DeepSeek 授权码兑换", response) {
        Ok(body) => body,
        Err(message) => return Ok(mark_error_view(flow_id, &message, now)),
    };
    let token = match dsh::parse_exchange(&body) {
        Ok(token) => token,
        Err(message) => return Ok(mark_error_view(flow_id, &message, now)),
    };
    // 写回本机 DSH 凭据文档（records["deepseek-account-platform/default"]）：单账号服务没有
    // 「切换」，登录成功即落本机默认槽，DSH 重载文件后生效（对齐参考 store_account_grant）。
    if let Err(message) = dsh::store_account_grant(&token, dsh::PLATFORM_ORIGIN) {
        return Ok(mark_error_view(
            flow_id,
            &format!("写入 DSH 本机凭据失败：{message}"),
            now,
        ));
    }
    let identity = match transport.send(&dsh::profile_request(&token)) {
        Ok(response) if response.is_success() => dsh::parse_profile(&response.body),
        _ => AccountIdentity::default(),
    };
    let collected = dsh::native_from_token(&token, dsh::PLATFORM_ORIGIN, identity);
    Ok(finish_login_native(flow_id, flow, collected, now))
}

// ─────────────────────────── login_cancel / collect ───────────────────────────

pub(crate) fn login_cancel_with(payload: &Value) -> Result<Value, String> {
    let flow_id = required_str(payload, "flowId")?;
    let now = flow::now_millis();
    if flow::get(&flow_id).is_none() {
        return Ok(json!({ "ok": false }));
    }
    flow::cancel(&flow_id, now);
    Ok(json!({ "ok": true }))
}

pub(crate) fn collect_with(payload: &Value) -> Result<Value, String> {
    let agent_id = required_str(payload, "agentId")?;
    let cap = agent_capability(&agent_id)?;
    if !cap.login.snapshot_collect {
        return Err(format!("{agent_id} 不支持「收录当前登录」"));
    }
    let collected = collect_native_for_agent(&agent_id)?
        .ok_or_else(|| format!("未检测到本机 {agent_id} 登录：请先在官方客户端完成登录后重试"))?;
    let account_id = upsert_collected(&agent_id, collected, None)?;
    Ok(json!({
        "ok": true,
        "accountId": account_id,
    }))
}

// ─────────────────────────── set_default / switch_app ───────────────────────────

pub(crate) fn set_default_with(payload: &Value) -> Result<Value, String> {
    let agent_id = required_str(payload, "agentId")?;
    let account_id = required_str(payload, "accountId")?;
    upstream_accounts::set_default(&agent_id, &account_id)
}

pub(crate) fn switch_app_with(payload: &Value) -> Result<Value, String> {
    switch_app_probe(payload, &adapters::process_running)
}

/// `switch_app` 核心（`probe` 可注入，单测不依赖真机进程状态）。
///
/// - `native_slot = none`（codex / copilot / grokbuild）：「选账号 = 在用标记」；
/// - `native_slot = file-set / keychain`：写回原生槽 + 标记在用；`requires_closed` 的服务
///   先做真实进程探测，运行中返回 `{ok:false, appRunning:true}`（不写盘、不改在用标记）；
/// - 写回前先尽力收录本机当前登录（首次收录语义：避免当前未收录账号被覆盖丢失）。
fn switch_app_probe(payload: &Value, probe: &dyn Fn(&str) -> bool) -> Result<Value, String> {
    let agent_id = required_str(payload, "agentId")?;
    let account_id = required_str(payload, "accountId")?;
    let cap = agent_capability(&agent_id)?;
    let record = upstream_accounts::get_record(&account_id).ok_or_else(|| {
        coded("upstream_account_not_found", format!("账号不存在: {account_id}"))
    })?;
    if record.agent_id != agent_id {
        return Err(coded(
            "upstream_account_agent_mismatch",
            format!("账号 {account_id} 属于 {}，与切换目标 {agent_id} 不一致", record.agent_id),
        ));
    }
    if cap.accounts.native_slot == "none" {
        upstream_accounts::set_in_use(&agent_id, &account_id)?;
        return Ok(json!({ "ok": true, "requiresRestart": false, "appRunning": false }));
    }
    if !cap.accounts.multi || agent_id == "dsh" {
        return Err(coded(
            "switch_unsupported",
            format!("{agent_id} 为单账号服务，不支持切换原生槽位"),
        ));
    }
    let envelope: Value = record
        .secret_envelope
        .as_deref()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .ok_or_else(|| {
            coded(
                "switch_unsupported",
                format!("账号 {account_id} 缺少可写回的原生快照，请重新收录或重新登录"),
            )
        })?;

    // ① 需关客户端：真实进程探测（fail-closed：探测失败视为运行中）。
    if cap.switch.requires_closed && adapters::agent_app_running(&agent_id, probe) {
        let images = adapters::closed_guard_images(&agent_id).join(" / ");
        let name = upstream_providers::provider(&agent_id)
            .map(|meta| meta.name)
            .unwrap_or_else(|| agent_id.clone());
        return Ok(json!({
            "ok": false,
            "appRunning": true,
            "requiresRestart": false,
            "message": format!("{name} 正在运行（{images}）：请先完全退出客户端（含托盘进程）后再切换"),
        }));
    }

    // ② Claude 默认槽在 WSL / 自定义 CLAUDE_CONFIG_DIR 下禁用切换。
    if agent_id == "claude" {
        if let Some(reason) = claude::blocked_reason() {
            return Err(coded("claude_switch_unsupported", reason));
        }
    }

    // ③ 写回前把本机当前登录尽力收录进账本（失败不阻断切换）。
    if cap.login.snapshot_collect {
        if let Ok(Some(current)) = collect_native_for_agent(&agent_id) {
            let _ = upsert_collected(&agent_id, current, None);
        }
    }

    // ④ 写回原生槽。
    let outcome: Result<SwitchOutcome, String> = match agent_id.as_str() {
        "claude" => claude::switch_native(&account_id, &envelope),
        "kimi" => kimi::switch_native(&account_id, &envelope),
        "agy" => agy::switch_native(&account_id, &envelope),
        "workbuddy" => workbuddy::switch_native(&account_id, &envelope),
        "codebuddy" => codebuddy::switch_native(&account_id, &envelope),
        "qoder" => qoder_adapter::switch_native(&account_id, &envelope),
        "dsh" => dsh::switch_native(&account_id, &envelope),
        other => Err(format!("{other} 的原生槽切换尚未接入")),
    };
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(message) => {
            if message.contains("app_running") || message.contains("正在运行") {
                return Ok(json!({
                    "ok": false,
                    "appRunning": true,
                    "requiresRestart": false,
                    "message": message,
                }));
            }
            return Err(message);
        }
    };
    upstream_accounts::set_in_use(&agent_id, &account_id)?;
    Ok(json!({
        "ok": true,
        "requiresRestart": outcome.requires_restart,
        "appRunning": false,
    }))
}

// ─────────────────────────── relogin ───────────────────────────

pub(crate) fn relogin_with(
    payload: &Value,
    transport: &dyn HttpTransport,
) -> Result<Value, String> {
    let account_id = required_str(payload, "accountId")?;
    let record = upstream_accounts::get_record(&account_id).ok_or_else(|| {
        coded("upstream_account_not_found", format!("账号不存在: {account_id}"))
    })?;
    let method = match record.agent_id.as_str() {
        // codex 走粘贴回调（浏览器授权页 + 粘贴回调地址），无需本机回调端口。
        "codex" => "pasteCallback",
        "copilot" | "grokbuild" | "kimi" => "deviceCode",
        "claude" | "codebuddy" | "agy" => "cliSignin",
        "dsh" | "qoder" => "browserPkce",
        // 快照型服务（仅收录、无交互登录）：重新登录 = 重新读本机当前登录并**原地刷新**该行
        // （保留绑定 / 统计 / 默认标记），返回一个已完成的 snapshot 流程，前端 poll 即刻拿到 done。
        "workbuddy" => {
            let cap = agent_capability(&record.agent_id)?;
            if !cap.login.snapshot_collect {
                return Err(format!("{} 不支持重新登录", record.agent_id));
            }
            let collected = collect_native_for_agent(&record.agent_id)?.ok_or_else(|| {
                format!(
                    "未检测到本机 {} 登录：请先在官方客户端完成登录后重试",
                    record.agent_id
                )
            })?;
            let refreshed_id =
                upsert_collected(&record.agent_id, collected, Some(account_id.as_str()))?;
            let now = flow::now_millis();
            let flow_id = uuid::Uuid::new_v4().to_string();
            let out = register_flow(FlowRecord {
                id: flow_id.clone(),
                agent_id: record.agent_id.clone(),
                method: "snapshotCollect".to_string(),
                kind: FlowKind::Snapshot,
                state: FlowState::Pending,
                created_at: now,
                expires_at: now + flow::DEFAULT_TTL_MS,
                user_code: None,
                verify_url: None,
                device_code: None,
                interval_secs: 0,
                url: None,
                code_verifier: None,
                oauth_state: None,
                relogin_account_id: Some(refreshed_id.clone()),
                meta: json!({}),
                error: None,
            });
            flow::mark_done(&flow_id, &refreshed_id, now);
            return Ok(out);
        }
        other => return Err(format!("{other} 的重新登录尚未接入")),
    };
    login_start_inner(
        &record.agent_id,
        method,
        &Value::Null,
        Some(account_id.as_str()),
        transport,
    )
}

// ─────────────────────────── remove_preview / remove ───────────────────────────

/// 读取 `gateway_keys.json` 的 Key 名称：`scopeAccounts` 里引用了该 accountId 的（未吊销）Key。
fn key_scopes_referencing(account_id: &str) -> Vec<String> {
    let path = crate::modules::config::store_dir().join("gateway_keys.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(records) = serde_json::from_str::<Vec<Value>>(&text) else {
        return Vec::new();
    };
    records
        .iter()
        .filter(|record| record.get("revokedAt").map(Value::is_null).unwrap_or(true))
        .filter(|record| {
            record
                .get("scopeAccounts")
                .and_then(Value::as_array)
                .is_some_and(|scopes| {
                    scopes
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|scope| scope == account_id)
                })
        })
        .map(|record| {
            record
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| record.get("id").and_then(Value::as_str))
                .unwrap_or("未命名 Key")
                .to_string()
        })
        .collect()
}

/// 供应商（providers.json）中引用了该 accountId 的条目 id。
fn provider_refs(account_id: &str) -> Vec<String> {
    let Ok(value) = super::providers::list(Value::Null) else {
        return Vec::new();
    };
    let Some(providers) = value.get("providers").and_then(Value::as_array) else {
        return Vec::new();
    };
    providers
        .iter()
        .filter(|provider| {
            let text = provider.to_string();
            text.contains(account_id)
        })
        .filter_map(|provider| provider.get("id").and_then(Value::as_str).map(str::to_string))
        .collect()
}

/// Agent 绑定台账里引用了该账号（providerId / keyId / namespace）的绑定条目。
fn agent_bindings_referencing(account_id: &str, scope: &str) -> Vec<String> {
    let Ok(value) = super::agent_bindings::list(Value::Null) else {
        return Vec::new();
    };
    let Some(bindings) = value.get("bindings").and_then(Value::as_array) else {
        return Vec::new();
    };
    bindings
        .iter()
        .filter(|binding| {
            let provider_id = binding.get("providerId").and_then(Value::as_str).unwrap_or("");
            let key_id = binding.get("keyId").and_then(Value::as_str).unwrap_or("");
            let namespace = binding.get("namespace").and_then(Value::as_str).unwrap_or("");
            provider_id == account_id || key_id == account_id || (!scope.is_empty() && namespace == scope)
        })
        .map(|binding| {
            let agent_id = binding.get("agentId").and_then(Value::as_str).unwrap_or("?");
            let provider_name = binding
                .get("providerName")
                .and_then(Value::as_str)
                .unwrap_or("?");
            format!("{agent_id}/{provider_name}")
        })
        .collect()
}

pub(crate) fn remove_preview_with(payload: &Value) -> Result<Value, String> {
    let account_id = required_str(payload, "accountId")?;
    let record = upstream_accounts::get_record(&account_id).ok_or_else(|| {
        coded("upstream_account_not_found", format!("账号不存在: {account_id}"))
    })?;
    Ok(json!({
        "impact": {
            "isDefault": record.is_default,
            "inUse": record.in_use,
            "providerRefs": provider_refs(&account_id),
            "agentBindings": agent_bindings_referencing(&account_id, &record.scope),
            "keyScopes": key_scopes_referencing(&account_id),
        }
    }))
}

pub(crate) fn remove_with(payload: &Value) -> Result<Value, String> {
    let account_id = required_str(payload, "accountId")?;
    upstream_accounts::delete(&account_id)
}

// ─────────────────────────── quota_refresh ───────────────────────────

pub(crate) fn quota_refresh_with(
    payload: &Value,
    transport: &dyn HttpTransport,
) -> Result<Value, String> {
    let account_id = optional_str(payload, "accountId");
    let agent_id = optional_str(payload, "agentId");
    let all = payload.get("all").and_then(Value::as_bool).unwrap_or(false);
    if account_id.is_none() && agent_id.is_none() && !all {
        return Err("需要指定 accountId、agentId 或 all=true".to_string());
    }
    let records = upstream_accounts::account_records();
    let targets: Vec<_> = records
        .into_iter()
        .filter(|record| {
            if let Some(id) = account_id.as_deref() {
                return record.id == id;
            }
            if let Some(agent) = agent_id.as_deref() {
                return record.agent_id == agent;
            }
            true
        })
        .collect();

    let mut refreshed = 0u32;
    let mut skipped = 0u32;
    for record in targets {
        let kind = record.credential_kind_or_default();
        if kind != "oauth" && kind != "snapshot" {
            skipped += 1;
            continue;
        }
        // 原生快照信封（P1 七家 adapter 用）；codex / copilot 直接吃 record.credential。
        let envelope: Option<Value> = record
            .secret_envelope
            .as_deref()
            .and_then(|text| serde_json::from_str::<Value>(text).ok());
        let result: Result<Option<AccountQuotaCache>, String> = match record.agent_id.as_str() {
            "codex" => {
                if record.credential.trim().is_empty() {
                    Ok(None)
                } else {
                    let account_id_hint = record
                        .identity
                        .as_ref()
                        .and_then(|identity| identity.org.as_deref());
                    match transport.send(&codex::usage_request(&record.credential, account_id_hint)) {
                        Ok(response) if response.is_success() => Ok(Some(codex::parse_usage(&response.body))),
                        Ok(response) => Err(format!("Codex 额度刷新失败：HTTP {}", response.status)),
                        Err(message) => Err(message),
                    }
                }
            }
            "copilot" => {
                if record.credential.trim().is_empty() {
                    Ok(None)
                } else {
                    match transport.send(&copilot::quota_request(&record.credential)) {
                        Ok(response) if response.is_success() => Ok(Some(copilot::parse_quota(&response.body))),
                        Ok(response) => Err(format!("Copilot 额度刷新失败：HTTP {}", response.status)),
                        Err(message) => Err(message),
                    }
                }
            }
            // 旧手动账号 / 无快照信封：没有可用的原生凭据，跳过（不算失败）。
            _ if envelope.is_none() => Ok(None),
            "claude" => claude::quota_refresh(transport, envelope.as_ref().unwrap()).map(Some),
            "kimi" => kimi::quota_refresh(transport, envelope.as_ref().unwrap()).map(Some),
            "dsh" => dsh::quota_refresh(transport, envelope.as_ref().unwrap()).map(Some),
            "codebuddy" => codebuddy::quota_refresh(transport, envelope.as_ref().unwrap()).map(Some),
            "workbuddy" => workbuddy::quota_refresh(transport, envelope.as_ref().unwrap()).map(Some),
            "qoder" => qoder_adapter::quota_refresh(transport, envelope.as_ref().unwrap()).map(Some),
            // agy：信封里保存了收录时的整条凭据 JSON（含 refresh_token），任意 agy 账号
            // 都能查额度（不再限于钥匙串当前登录账号）；无信封的手动账号已在上面
            // `envelope.is_none()` 分支跳过。
            "agy" => agy::quota_refresh(transport, envelope.as_ref().unwrap()).map(Some),
            // grokbuild：用 OAuth access token 调 grok.com gRPC-web 账单端点
            // （与 cc-switch `subscription_grok.rs` 同源）；无凭据的手动账号跳过。
            "grokbuild" => {
                if record.credential.trim().is_empty() {
                    Ok(None)
                } else {
                    xai::quota_refresh(transport, &record.credential).map(Some)
                }
            }
            _ => Ok(None),
        };
        match result {
            Ok(Some(quota)) => {
                // 重置前浪费提醒（移植 magpie #720）：窗口即将重置且大部分额度未用时经
                // `quota_alert` 事件提醒一次；通知被 0 出站跳过时不记已提醒。
                let _ = super::providers_quota::check_reset_reminders(
                    &record.id,
                    &record.name,
                    &quota.windows,
                    super::config::now_ms(),
                );
                if upstream_accounts::update_quota_cache(&record.id, quota).is_ok() {
                    refreshed += 1;
                }
            }
            Ok(None) => skipped += 1,
            Err(message) => {
                // 保留上次成功缓存，仅记录最近失败原因（不清空已有额度）。
                let mut failed = record.quota.clone().unwrap_or_default();
                failed.last_error = Some(message.chars().take(300).collect());
                let _ = upstream_accounts::update_quota_cache(&record.id, failed);
            }
        }
    }
    Ok(json!({ "refreshed": refreshed, "skipped": skipped }))
}

// ─────────────────────────── open_terminal ───────────────────────────

pub(crate) fn open_terminal_with(payload: &Value) -> Result<Value, String> {
    open_terminal_with_launcher(payload, &native::launch_terminal)
}

/// `open_terminal` 核心（`launcher` 可注入，单测记录启动参数而不真起终端）。
fn open_terminal_with_launcher(
    payload: &Value,
    launcher: &dyn Fn(&native::TerminalLaunch) -> Result<(), String>,
) -> Result<Value, String> {
    let account_id = required_str(payload, "accountId")?;
    let record = upstream_accounts::get_record(&account_id).ok_or_else(|| {
        coded("upstream_account_not_found", format!("账号不存在: {account_id}"))
    })?;
    let cap = agent_capability(&record.agent_id)?;
    if !cap.switch.terminal_entry {
        return Err(format!("{} 不支持终端登录入口", record.agent_id));
    }
    if record.agent_id != "claude" {
        return Err(format!("{} 的终端入口尚未接入", record.agent_id));
    }
    let envelope: Value = record
        .secret_envelope
        .as_deref()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .ok_or_else(|| {
            coded(
                "claude_terminal_unavailable",
                "该账号缺少 Claude 凭据快照：请先收录当前登录或重新登录后再打开终端",
            )
        })?;
    let launch = claude::terminal_launch(&account_id, &envelope)?;
    launcher(&launch)?;
    Ok(json!({ "ok": true, "display": launch.display }))
}

// ─────────────────────────── 单测（FakeTransport + 隔离 home） ───────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::config::{self, HomeOverrideGuard};
    use crate::modules::auth_center::http::FakeTransport;
    use serde_json::json;

    /// 同一测试进程内隔离 home 的用例必须串行（HomeOverrideGuard 是进程级环境变量）。
    /// 与 adapters 下各模块单测共用 `adapters::env_test_lock`，跨模块并行也不会互串 HOME。
    fn home_lock() -> std::sync::MutexGuard<'static, ()> {
        crate::modules::auth_center::adapters::env_test_lock()
    }

    // 在单独的测试进程中故意提供互相冲突的假宿主目录，避免给其他用例改环境。
    #[test]
    fn fixture_home_beats_inherited_client_directories() {
        const CHILD: &str = "BS_FIXTURE_DIR_PROBE";
        if std::env::var_os(CHILD).is_some() {
            let root = tempfile::tempdir().unwrap();
            let outside = tempfile::tempdir().unwrap();
            let home = root.path();
            let guard = HomeOverrideGuard::set(home);
            assert_eq!(dirs::home_dir().as_deref(), Some(home));
            assert!(dirs::config_dir().unwrap().starts_with(home));
            assert!(dirs::data_dir().unwrap().starts_with(home));
            assert!(dirs::data_local_dir().unwrap().starts_with(home));
            assert_eq!(dsh::credentials_path(), home.join(".dsh/.credentials.yaml"));
            assert_eq!(kimi::home_dir(), home.join(".kimi-code"));
            assert_eq!(claude::config_dir(), home.join(".claude"));
            assert!(codebuddy::auth_dir().starts_with(home));
            assert!(crate::modules::qoder::paths::roaming_dir().starts_with(home));
            assert_eq!(
                crate::modules::auth_file::config_root_for(crate::modules::region::Region::Cn),
                home.join(".workbuddy")
            );
            assert_eq!(std::thread::spawn(dsh::home_dir).join().unwrap(), home.join(".dsh"));
            let denied = outside.path().join("example.json");
            assert!(native::read_json(&denied).is_err());
            assert!(native::write_file(&denied, b"{}").is_err());
            assert!(!config::fixture_allows(&home.join("../other.json")));
            let link = home.join("linked");
            #[cfg(unix)]
            std::os::unix::fs::symlink(outside.path(), &link).unwrap();
            #[cfg(windows)]
            if let Err(err) = std::os::windows::fs::symlink_dir(outside.path(), &link) {
                assert_eq!(err.raw_os_error(), Some(1314), "{err}");
            }
            if link.is_symlink() {
                assert!(native::write_file(&link.join("example.json"), b"{}").is_err());
            }
            assert!(!denied.exists());
            assert!(dsh::collect_native().unwrap().is_none());
            dsh::store_account_grant("fixture", "https://example.invalid").unwrap();
            assert!(home.join(".dsh/.credentials.yaml").is_file());
            drop(guard);
            assert!(config::fixture_home().is_none());
            println!("fixture-paths-verified");
            return;
        }

        let host = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let sentinel = host.path().join(".credentials.yaml");
        std::fs::write(&sentinel, b"synthetic-host").unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child.env_clear();
        for key in ["SystemRoot", "WINDIR", "USERNAME", "USERDOMAIN", "COMPUTERNAME", "LD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH"] {
            if let Some(value) = std::env::var_os(key) {
                child.env(key, value);
            }
        }
        for key in ["TEMP", "TMP", "TMPDIR", "HOME", "USERPROFILE", "BUDDY_SWITCH_HOME"] {
            child.env(key, scratch.path());
        }
        for key in ["DSH_HOME", "KIMI_CODE_HOME", "CLAUDE_CONFIG_DIR", "CC_SWITCH_CODEBUDDY_AUTH_DIR", "WORKBUDDY_CONFIG_DIR", "APPDATA", "LOCALAPPDATA"] {
            child.env(key, host.path());
        }
        let result = child
            .env(CHILD, "1")
            .args(["--exact", "modules::auth_center::tests::fixture_home_beats_inherited_client_directories", "--nocapture"])
            .output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        assert!(String::from_utf8_lossy(&result.stdout).contains("fixture-paths-verified"));
        assert_eq!(std::fs::read(sentinel).unwrap(), b"synthetic-host");
        assert_eq!(std::fs::read_dir(host.path()).unwrap().count(), 1);
    }

    fn ok(body: Value) -> Result<HttpResponse, String> {
        Ok(HttpResponse::ok(body))
    }

    fn codex_jwt() -> String {
        // {"exp":1700000000,"email":"dev@example.com","https://api.openai.com/auth":{"chatgpt_account_id":"acct-1","chatgpt_plan_type":"plus"}}
        let claims = "eyJleHAiOjE3MDAwMDAwMDAsImVtYWlsIjoiZGV2QGV4YW1wbGUuY29tIiwiaHR0cHM6Ly9hcGkub3BlbmFpLmNvbS9hdXRoIjp7ImNoYXRncHRfYWNjb3VudF9pZCI6ImFjY3QtMSIsImNoYXRncHRfcGxhbl90eXBlIjoicGx1cyJ9fQ";
        format!("hdr.{claims}.sig")
    }

    fn codex_tokens_body() -> Value {
        json!({
            "access_token": "at-secret-1",
            "refresh_token": "rt-secret-1",
            "id_token": codex_jwt(),
            "expires_in": 3600,
        })
    }

    #[test]
    fn codex_device_flow_end_to_end_writes_ledger_and_redacts() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());

        let fake = FakeTransport::new(vec![
            ok(json!({ "device_auth_id": "dev-1", "user_code": "CODE-1", "interval": 5 })),
            Ok(HttpResponse { status: 403, body: json!({}), ..Default::default() }),
            ok(json!({ "authorization_code": "auth-code", "code_verifier": "ver-1" })),
            ok(codex_tokens_body()),
        ]);

        let started = login_start_with(
            &json!({ "agentId": "codex", "method": "deviceCode" }),
            &fake,
        )
        .expect("login start");
        assert_eq!(started["kind"], "device");
        assert_eq!(started["userCode"], "CODE-1");
        assert_eq!(started["verifyUrl"], codex::DEVICE_VERIFICATION_URL);
        assert!(started["expiresAt"].as_i64().unwrap() > flow::now_millis());
        let flow_id = started["flowId"].as_str().unwrap().to_string();

        let pending = login_poll_with(&json!({ "flowId": flow_id }), &fake).expect("poll 1");
        assert_eq!(pending["status"], "pending");

        let done = login_poll_with(&json!({ "flowId": flow_id }), &fake).expect("poll 2");
        assert_eq!(done["status"], "done");
        let account_id = done["accountId"].as_str().unwrap().to_string();
        assert!(!account_id.is_empty());

        // 账本：同一本 upstream_accounts，oauth 字段齐全；脱敏视图不含任何 token。
        let record = upstream_accounts::get_record(&account_id).expect("record");
        assert_eq!(record.agent_id, "codex");
        assert_eq!(record.scope, "codex-cn");
        assert_eq!(record.credential_kind_or_default(), "oauth");
        assert_eq!(record.secret_kind.as_deref(), Some("codex-oauth"));
        assert!(record.is_default, "首个授权账号自动成为默认");
        assert_eq!(record.credential, "at-secret-1");
        assert_eq!(record.refresh_credential, "rt-secret-1");
        let identity = record.identity.clone().unwrap();
        assert_eq!(identity.login.as_deref(), Some("dev@example.com"));
        assert_eq!(identity.plan.as_deref(), Some("Plus"));
        assert_eq!(identity.org.as_deref(), Some("acct-1"));

        let view_text = upstream_accounts::list_view().unwrap().to_string();
        assert!(!view_text.contains("at-secret-1"));
        assert!(!view_text.contains("rt-secret-1"));
        assert!(!view_text.contains("secret_envelope"));
        let account_row = upstream_accounts::list_view()
            .unwrap()["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == account_id.as_str())
            .cloned()
            .unwrap();
        assert_eq!(account_row["credentialKind"], "oauth");
        assert_eq!(account_row["secretKind"], "codex-oauth");
        assert_eq!(account_row["default"], true);
        assert_eq!(account_row["identity"]["login"], "dev@example.com");
        assert!(account_row.get("credential").is_none());
        assert!(account_row.get("secretEnvelope").is_none());

        // 第三次轮询：终态幂等返回 done。
        let again = login_poll_with(&json!({ "flowId": flow_id }), &fake).expect("poll 3");
        assert_eq!(again["status"], "done");
        assert_eq!(again["accountId"], account_id.as_str());

        // 4 条请求顺序与形状：usercode → device token(403 待授权) → device token(授权码) → oauth token（form）。
        let requests = fake.take_requests();
        assert_eq!(requests.len(), 4);
        assert_eq!(requests[0].url, codex::DEVICE_USERCODE_URL);
        assert_eq!(requests[1].url, codex::DEVICE_TOKEN_URL);
        assert_eq!(requests[2].url, codex::DEVICE_TOKEN_URL);
        assert_eq!(requests[3].url, codex::OAUTH_TOKEN_URL);
        assert!(requests[3]
            .form
            .as_ref()
            .unwrap()
            .contains(&("code_verifier".into(), "ver-1".into())));
    }

    #[test]
    fn codex_paste_callback_flow_and_relogin_update_in_place() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());

        let fake = FakeTransport::new(vec![ok(codex_tokens_body()), ok(codex_tokens_body())]);
        let started = login_start_with(
            &json!({ "agentId": "codex", "method": "pasteCallback" }),
            &fake,
        )
        .expect("start paste");
        assert_eq!(started["kind"], "paste");
        let url = started["url"].as_str().unwrap();
        assert!(url.starts_with(codex::AUTHORIZE_URL));
        assert!(url.contains("code_challenge_method=S256"));
        let flow_id = started["flowId"].as_str().unwrap().to_string();

        // state 不匹配：拒绝且不落账。
        let mismatch = login_submit_with(
            &json!({ "flowId": flow_id, "codeOrUrl": "http://localhost:1455/auth/callback?code=c1&state=wrong" }),
            &fake,
        )
        .expect("mismatch");
        assert_eq!(mismatch["status"], "error");
        assert!(mismatch["error"].as_str().unwrap().contains("state"));

        // 换一条新 flow 走通：粘贴完整回调地址。
        let started = login_start_with(
            &json!({ "agentId": "codex", "method": "pasteCallback" }),
            &fake,
        )
        .expect("start paste 2");
        let flow_id = started["flowId"].as_str().unwrap().to_string();
        let state = flow::get(&flow_id).unwrap().oauth_state.clone().unwrap();
        let submitted = login_submit_with(
            &json!({
                "flowId": flow_id,
                "codeOrUrl": format!("http://localhost:1455/auth/callback?code=cb-code&state={state}")
            }),
            &fake,
        )
        .expect("submit");
        assert_eq!(submitted["status"], "done");
        let account_id = submitted["accountId"].as_str().unwrap().to_string();
        let before = upstream_accounts::get_record(&account_id).unwrap();
        assert_eq!(before.credential, "at-secret-1");

        // relogin：同一行刷新凭据（不新建行、保留名称 / 默认标记），完成后清 needsRelogin。
        upstream_accounts::set_needs_relogin(&account_id, true, Some("401")).unwrap();
        let relogin_fake = FakeTransport::new(vec![ok(json!({
            "access_token": "at-secret-2",
            "refresh_token": "rt-secret-2",
            "id_token": codex_jwt(),
            "expires_in": 3600,
        }))]);
        let relogin_start =
            relogin_with(&json!({ "accountId": account_id }), &relogin_fake).expect("relogin start");
        assert_eq!(relogin_start["kind"], "paste");
        let relogin_flow = relogin_start["flowId"].as_str().unwrap().to_string();
        let state = flow::get(&relogin_flow).unwrap().oauth_state.clone().unwrap();
        let finished = login_submit_with(
            &json!({
                "flowId": relogin_flow,
                "codeOrUrl": format!("http://localhost:1455/auth/callback?code=cb-2&state={state}")
            }),
            &relogin_fake,
        )
        .expect("relogin submit");
        assert_eq!(finished["status"], "done");
        assert_eq!(finished["accountId"], account_id.as_str(), "relogin 原地更新同一行");

        let accounts = upstream_accounts::list_view().unwrap();
        let rows = accounts["accounts"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "relogin 不新建第二行");
        let after = upstream_accounts::get_record(&account_id).unwrap();
        assert_eq!(after.credential, "at-secret-2");
        assert_eq!(after.refresh_credential, "rt-secret-2");
        assert!(!after.needs_relogin);
        assert_eq!(after.name, before.name);
        assert!(after.is_default);
    }

    #[test]
    fn copilot_device_flow_accepts_ghe_domain_and_persists_identity() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());

        let fake = FakeTransport::new(vec![
            ok(json!({
                "device_code": "gh-dev-1",
                "user_code": "WXYZ",
                "verification_uri": "https://ghe.example.com/login/device",
                "expires_in": 900,
                "interval": 5
            })),
            ok(json!({ "access_token": "gho_token_1", "token_type": "bearer" })),
            ok(json!({ "login": "octocat", "email": "octo@example.com", "company": "ACME" })),
        ]);
        let started = login_start_with(
            &json!({ "agentId": "copilot", "method": "deviceCode", "options": { "gheDomain": "https://GHE.example.com/" } }),
            &fake,
        )
        .expect("start");
        assert_eq!(started["kind"], "device");
        assert_eq!(started["verifyUrl"], "https://ghe.example.com/login/device");
        let flow_id = started["flowId"].as_str().unwrap().to_string();
        let done = login_poll_with(&json!({ "flowId": flow_id }), &fake).expect("poll");
        assert_eq!(done["status"], "done");
        let account_id = done["accountId"].as_str().unwrap();
        let record = upstream_accounts::get_record(account_id).unwrap();
        assert_eq!(record.scope, "copilot-cn");
        assert_eq!(record.secret_kind.as_deref(), Some("copilot-oauth"));
        assert_eq!(record.name, "octocat");
        let identity = record.identity.unwrap();
        assert_eq!(identity.login.as_deref(), Some("octocat"));
        assert_eq!(identity.org.as_deref(), Some("ACME"));
        let requests = fake.take_requests();
        assert_eq!(requests[0].url, "https://ghe.example.com/login/device/code");
        assert!(requests[0]
            .form
            .as_ref()
            .unwrap()
            .contains(&("client_id".into(), copilot::CLIENT_ID_GHES.into())));
        assert_eq!(requests[2].url, "https://ghe.example.com/api/v3/user");
    }

    #[test]
    fn grokbuild_xai_device_flow_persists_tokens() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());

        let fake = FakeTransport::new(vec![
            ok(json!({
                "device_authorization_endpoint": "https://auth.x.ai/oauth2/device/code",
                "token_endpoint": "https://auth.x.ai/oauth2/token"
            })),
            ok(json!({
                "device_code": "xai-dev-1",
                "user_code": "XAI-1",
                "verification_uri": "https://auth.x.ai/device",
                "expires_in": 1800,
                "interval": 10
            })),
            ok(json!({ "error": "authorization_pending" })),
            ok(json!({ "access_token": "xai-at-1", "refresh_token": "xai-rt-1", "expires_in": 3600 })),
        ]);
        let started = login_start_with(
            &json!({ "agentId": "grokbuild", "method": "deviceCode" }),
            &fake,
        )
        .expect("start");
        assert_eq!(started["userCode"], "XAI-1");
        let flow_id = started["flowId"].as_str().unwrap().to_string();
        assert_eq!(login_poll_with(&json!({ "flowId": flow_id }), &fake).unwrap()["status"], "pending");
        let done = login_poll_with(&json!({ "flowId": flow_id }), &fake).unwrap();
        assert_eq!(done["status"], "done");
        let record = upstream_accounts::get_record(done["accountId"].as_str().unwrap()).unwrap();
        assert_eq!(record.agent_id, "grokbuild");
        assert_eq!(record.secret_kind.as_deref(), Some("xai-oauth"));
        assert_eq!(record.credential, "xai-at-1");
        assert_eq!(record.refresh_credential, "xai-rt-1");
    }

    #[test]
    fn login_cancel_and_unknown_flow_and_method_validation() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());
        let fake = FakeTransport::new(vec![ok(json!({ "device_auth_id": "d", "user_code": "u" }))]);
        let started = login_start_with(&json!({ "agentId": "codex", "method": "deviceCode" }), &fake).unwrap();
        let flow_id = started["flowId"].as_str().unwrap().to_string();
        assert_eq!(login_cancel_with(&json!({ "flowId": flow_id })).unwrap()["ok"], true);
        let cancelled = login_poll_with(&json!({ "flowId": flow_id }), &fake).unwrap();
        assert_eq!(cancelled["status"], "error");
        assert!(cancelled["error"].as_str().unwrap().contains("取消"));
        // 未知 flow → expired（不报错，前端可据此停止轮询）
        let unknown = login_poll_with(&json!({ "flowId": "no-such-flow" }), &fake).unwrap();
        assert_eq!(unknown["status"], "expired");
        // 未授权的方式（如 claude 不支持设备码）→ 明确错误
        let err = login_start_with(&json!({ "agentId": "claude", "method": "deviceCode" }), &fake).unwrap_err();
        assert!(err.contains("不支持"), "err={err}");
        let err = login_start_with(&json!({ "agentId": "kimi", "method": "browser" }), &fake).unwrap_err();
        assert!(err.contains("不支持"), "err={err}");
        let err = login_start_with(&json!({ "agentId": "codex", "method": "cliSignin" }), &fake).unwrap_err();
        assert!(err.contains("不支持"), "err={err}");
        let err = login_start_with(&json!({ "agentId": "nope", "method": "deviceCode" }), &fake).unwrap_err();
        assert!(err.contains("未知 Agent"), "err={err}");
    }

    #[test]
    fn overview_projects_agents_and_redacts_secrets() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());

        // 1 个手动账号（旧式 add）+ 1 个授权账号（add_authorized）
        upstream_accounts::add(upstream_accounts::NewAccount {
            agent_id: "kimi",
            scope: "kimi-cn",
            name: "kimi-manual",
            credential: "manual-secret-xyz",
            refresh_credential: None,
            note: None,
            weight: None,
        })
        .expect("manual add");
        let saved = upstream_accounts::add_authorized(AuthorizedAccountInput {
            agent_id: "codex",
            scope: "codex-cn",
            name: "dev@example.com",
            credential_kind: "oauth",
            secret_kind: "codex-oauth",
            credential: "oauth-secret-abc",
            refresh_credential: Some("oauth-refresh-abc"),
            secret_envelope: Some("{\"accessToken\":\"oauth-secret-abc\"}"),
            identity: Some(AccountIdentity {
                login: Some("dev@example.com".into()),
                plan: Some("Plus".into()),
                org: Some("acct-1".into()),
                edition: None,
            }),
            quota: Some(AccountQuotaCache {
                plan: Some("Plus".into()),
                source: Some("codex".into()),
                fetched_at: Some(1),
                ..Default::default()
            }),
            expires_at: Some(1_900_000_000_000),
            native_slot: None,
            relogin_account_id: None,
        })
        .expect("authorized add");
        let codex_id = saved["id"].as_str().unwrap().to_string();

        let overview = accounts_overview(json!({})).expect("overview");
        let agents = overview["agents"].as_array().unwrap();
        assert_eq!(agents.len(), 10, "10 家授权中心服务全部有入口（空态）");
        let order: Vec<&str> = agents.iter().map(|a| a["agentId"].as_str().unwrap()).collect();
        assert_eq!(
            order,
            vec![
                "claude", "codex", "copilot", "grokbuild", "kimi", "dsh", "agy", "workbuddy",
                "codebuddy", "qoder"
            ]
        );
        let text = overview.to_string();
        assert!(!text.contains("oauth-secret-abc"), "overview 不得回传 token");
        assert!(!text.contains("oauth-refresh-abc"));
        assert!(!text.contains("manual-secret-xyz"));
        assert!(!text.contains("secretEnvelope"));

        let codex = agents.iter().find(|a| a["agentId"] == "codex").unwrap();
        assert_eq!(codex["capacity"]["total"], 1);
        assert_eq!(codex["capacity"]["defaultAccountId"], codex_id.as_str());
        assert_eq!(codex["accounts"][0]["credentialKind"], "oauth");
        assert_eq!(codex["accounts"][0]["default"], true);
        assert_eq!(codex["accounts"][0]["hasSecret"], true);
        assert_eq!(codex["accounts"][0]["identity"]["login"], "dev@example.com");
        assert_eq!(codex["accounts"][0]["identity"]["plan"], "Plus");
        assert_eq!(codex["accounts"][0]["quota"]["source"], "codex");
        assert_eq!(codex["sections"]["auth"]["available"], true);
        assert_eq!(codex["sections"]["auth"]["gateway"], true);

        let kimi = agents.iter().find(|a| a["agentId"] == "kimi").unwrap();
        assert_eq!(kimi["accounts"][0]["credentialKind"], "manual", "旧账号缺省 manual");
        assert_eq!(kimi["accounts"][0]["identity"]["login"], "kimi-manual");
        assert_eq!(kimi["sections"]["ledger"]["count"], 1);
        assert_eq!(kimi["sections"]["auth"]["count"], 0);

        // 单 agent 过滤
        let only = accounts_overview(json!({ "agentId": "copilot" })).unwrap();
        assert_eq!(only["agents"].as_array().unwrap().len(), 1);
        assert_eq!(only["agents"][0]["agentId"], "copilot");
    }

    #[test]
    fn remove_preview_reports_default_in_use_and_key_scopes() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());

        let saved = upstream_accounts::add_authorized(AuthorizedAccountInput {
            agent_id: "codex",
            scope: "codex-cn",
            name: "dev@example.com",
            credential_kind: "oauth",
            secret_kind: "codex-oauth",
            credential: "tok-1",
            refresh_credential: None,
            secret_envelope: None,
            identity: None,
            quota: None,
            expires_at: None,
            native_slot: None,
            relogin_account_id: None,
        })
        .unwrap();
        let account_id = saved["id"].as_str().unwrap().to_string();
        set_default_with(&json!({ "agentId": "codex", "accountId": account_id })).unwrap();
        let switched = switch_app_with(&json!({ "agentId": "codex", "accountId": account_id })).unwrap();
        assert_eq!(switched["ok"], true);
        assert_eq!(switched["requiresRestart"], false);

        // 写一份 gateway_keys.json：k1 引用该账号（未吊销），k2 已吊销，k3 不引用。
        std::fs::create_dir_all(config::store_dir()).unwrap();
        std::fs::write(
            config::store_dir().join("gateway_keys.json"),
            serde_json::to_vec(&json!([
                { "id": "k1", "name": "demo key", "scopeAccounts": [account_id], "revokedAt": null },
                { "id": "k2", "name": "revoked key", "scopeAccounts": [account_id], "revokedAt": 123 },
                { "id": "k3", "name": "other key", "scopeAccounts": ["other"], "revokedAt": null }
            ]))
            .unwrap(),
        )
        .unwrap();

        let preview = remove_preview_with(&json!({ "accountId": account_id })).unwrap();
        let impact = &preview["impact"];
        assert_eq!(impact["isDefault"], true);
        assert_eq!(impact["inUse"], true);
        assert!(impact["providerRefs"].as_array().unwrap().is_empty());
        assert!(impact["agentBindings"].as_array().unwrap().is_empty());
        let keys: Vec<&str> = impact["keyScopes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k.as_str().unwrap())
            .collect();
        assert_eq!(keys, vec!["demo key"]);

        // remove 复用 upstream_accounts::delete
        let removed = remove_with(&json!({ "accountId": account_id })).unwrap();
        assert_eq!(removed["ok"], true);
        assert!(upstream_accounts::get_record(&account_id).is_none());
        assert!(remove_with(&json!({ "accountId": account_id })).is_err());
        assert!(remove_preview_with(&json!({ "accountId": account_id })).is_err());
    }

    #[test]
    fn quota_refresh_codex_updates_cache_and_keeps_last_on_failure() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());

        let saved = upstream_accounts::add_authorized(AuthorizedAccountInput {
            agent_id: "codex",
            scope: "codex-cn",
            name: "dev@example.com",
            credential_kind: "oauth",
            secret_kind: "codex-oauth",
            credential: "at-quota-1",
            refresh_credential: None,
            secret_envelope: None,
            identity: Some(AccountIdentity { org: Some("acct-1".into()), ..Default::default() }),
            quota: Some(AccountQuotaCache { plan: Some("Plus".into()), source: Some("codex".into()), fetched_at: Some(1), ..Default::default() }),
            expires_at: None,
            native_slot: None,
            relogin_account_id: None,
        })
        .unwrap();
        let account_id = saved["id"].as_str().unwrap().to_string();

        let fake = FakeTransport::new(vec![ok(json!({
            "plan_type": "plus",
            "rate_limit": { "primary_window": { "used_percent": 12, "limit_window_seconds": 18000, "reset_at": 1700003600 } }
        }))]);
        let result = quota_refresh_with(&json!({ "accountId": account_id }), &fake).unwrap();
        assert_eq!(result["refreshed"], 1);
        let record = upstream_accounts::get_record(&account_id).unwrap();
        let quota = record.quota.unwrap();
        assert_eq!(quota.plan.as_deref(), Some("Plus"));
        assert_eq!(quota.windows.len(), 1);
        assert_eq!(quota.windows[0].used, Some(12.0));
        assert!(quota.fetched_at.unwrap() > 1);
        let requests = fake.take_requests();
        assert_eq!(requests[0].url, codex::USAGE_URL);
        assert!(requests[0]
            .headers
            .contains(&("ChatGPT-Account-Id".into(), "acct-1".into())));

        // 失败：保留上次缓存并记 lastError，refreshed 不增加
        let failing = FakeTransport::new(vec![Ok(HttpResponse { status: 500, body: json!({}), ..Default::default() })]);
        let result = quota_refresh_with(&json!({ "agentId": "codex" }), &failing).unwrap();
        assert_eq!(result["refreshed"], 0);
        let quota = upstream_accounts::get_record(&account_id).unwrap().quota.unwrap();
        assert_eq!(quota.windows.len(), 1, "失败保留上次成功缓存");
        assert!(quota.last_error.is_some());
        // 无范围参数 → 明确错误
        assert!(quota_refresh_with(&json!({}), &failing).is_err());
    }

    fn write_claude_fixture(home: &std::path::Path, email: &str, account_uuid: &str) {
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::write(
            home.join(".claude").join(".credentials.json"),
            json!({
                "claudeAiOauth": {
                    "accessToken": "at-claude-1",
                    "refreshToken": "rt-claude-1",
                    "expiresAt": 1_900_000_000_000_i64,
                    "refreshTokenExpiresAt": 1_950_000_000_000_i64,
                    "subscriptionType": "Max"
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            home.join(".claude.json"),
            json!({
                "oauthAccount": {
                    "emailAddress": email,
                    "organizationUuid": "org-1",
                    "accountUuid": account_uuid
                },
                "theme": "dark"
            })
            .to_string(),
        )
        .unwrap();
    }

    #[test]
    fn login_start_accepts_frontend_method_aliases() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());
        let fake = FakeTransport::new(vec![]);

        // 前端契约字面量 "cli" → 内部 cliSignin；不联网。
        let started = login_start_with(&json!({ "agentId": "claude", "method": "cli" }), &fake).unwrap();
        assert_eq!(started["kind"], "cli");
        assert!(started["flowId"].as_str().is_some());
        // "snapshot" → snapshotCollect；claude 允许。
        let snap = login_start_with(&json!({ "agentId": "claude", "method": "snapshot" }), &fake).unwrap();
        assert_eq!(snap["kind"], "snapshot");
        // 不支持的别名 → 明确错误。
        let err = login_start_with(&json!({ "agentId": "claude", "method": "device" }), &fake).unwrap_err();
        assert!(err.contains("不支持"), "err={err}");
        let _ = login_cancel_with(&json!({ "flowId": started["flowId"] }));
        let _ = login_cancel_with(&json!({ "flowId": snap["flowId"] }));
    }

    #[test]
    fn claude_cli_flow_collects_native_switch_and_terminal() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());
        write_claude_fixture(dir.path(), "claude@example.com", "acc-1");

        // 1) CLI 流程：start → pending → submit("") 读本机登录入库。
        let fake = FakeTransport::new(vec![]);
        let started = login_start_with(&json!({ "agentId": "claude", "method": "cli" }), &fake).unwrap();
        let flow_id = started["flowId"].as_str().unwrap().to_string();
        let polled = login_poll_with(&json!({ "flowId": flow_id }), &fake).unwrap();
        assert_eq!(polled["status"], "pending");
        let submitted = login_submit_with(&json!({ "flowId": flow_id, "codeOrUrl": "" }), &fake).unwrap();
        assert_eq!(submitted["status"], "done", "submitted={submitted}");
        let account_id = submitted["accountId"].as_str().unwrap().to_string();

        let record = upstream_accounts::get_record(&account_id).unwrap();
        assert_eq!(record.agent_id, "claude");
        assert_eq!(record.credential_kind.as_deref(), Some("snapshot"));
        assert_eq!(record.secret_kind.as_deref(), Some("claude-snapshot"));
        assert_eq!(record.identity.as_ref().and_then(|i| i.login.as_deref()), Some("claude@example.com"));
        assert!(record.is_default, "首个账号自动默认");
        assert!(record.secret_envelope.is_some());
        // 终态幂等：再 poll 同一 flow 返回 done。
        let polled = login_poll_with(&json!({ "flowId": flow_id }), &fake).unwrap();
        assert_eq!(polled["status"], "done");
        assert_eq!(polled["accountId"], account_id.as_str());
        let view = upstream_accounts::list_view().unwrap().to_string();
        assert!(!view.contains("at-claude-1"), "列表脱敏不得泄露 token");

        // 2) collect 重复收录：同一账号 upsert，不新增行。
        let before = upstream_accounts::account_records().len();
        let collected = collect_with(&json!({ "agentId": "claude" })).unwrap();
        assert_eq!(collected["accountId"], account_id.as_str());
        assert_eq!(upstream_accounts::account_records().len(), before);
        assert!(upstream_accounts::get_record(&account_id).unwrap().in_use);

        // 3) 原生槽写回（claude requires_closed=false，探测永远返回 true 也不拦）。
        let switched = switch_app_probe(
            &json!({ "agentId": "claude", "accountId": account_id }),
            &|_| true,
        )
        .unwrap();
        assert_eq!(switched["ok"], true, "switched={switched}");
        assert_eq!(switched["requiresRestart"], true);
        assert_eq!(switched["appRunning"], false);
        // 写回后本机默认槽仍是该账号（读回 credentials 仍是 fixture 里的 token）。
        let creds = std::fs::read_to_string(dir.path().join(".claude").join(".credentials.json")).unwrap();
        assert!(creds.contains("at-claude-1"));

        // 4) 终端入口：注入假启动器，记录 launch 且生成独立配置目录。
        let captured: std::cell::RefCell<Option<native::TerminalLaunch>> = std::cell::RefCell::new(None);
        let opened = open_terminal_with_launcher(&json!({ "accountId": account_id }), &|launch| {
            *captured.borrow_mut() = Some(launch.clone());
            Ok(())
        })
        .unwrap();
        assert!(opened["ok"].as_bool().unwrap_or(false), "opened={opened}");
        let launch = captured.borrow().clone().expect("launcher called");
        assert_eq!(launch.program, "claude");
        let env_dir = launch
            .env
            .iter()
            .find(|(key, _)| key == "CLAUDE_CONFIG_DIR")
            .map(|(_, value)| std::path::PathBuf::from(value))
            .expect("CLAUDE_CONFIG_DIR env");
        assert!(env_dir.join(".credentials.json").exists(), "终端目录应含该账号凭据快照");
        assert!(env_dir.join(".claude.json").exists());

        // 5) 不支持终端入口的服务明确报错。
        let wb = upstream_accounts::add_authorized(AuthorizedAccountInput {
            agent_id: "workbuddy",
            scope: "wb-cn",
            name: "wb-user",
            credential_kind: "snapshot",
            secret_kind: "workbuddy-snapshot",
            credential: "",
            refresh_credential: None,
            secret_envelope: Some("{}"),
            identity: None,
            quota: None,
            expires_at: None,
            native_slot: Some("file-set"),
            relogin_account_id: None,
        })
        .unwrap();
        let wb_id = wb["id"].as_str().unwrap();
        let err = open_terminal_with(&json!({ "accountId": wb_id })).unwrap_err();
        assert!(err.contains("不支持"), "err={err}");

        // codex 的能力位 terminal_entry=false（与 cc-switch 一致：只有 provider 级终端，不按账号），
        // 明确报「不支持终端登录入口」而不是含糊的「尚未接入」。
        let cx = upstream_accounts::add_authorized(AuthorizedAccountInput {
            agent_id: "codex",
            scope: "codex-cn",
            name: "codex-user",
            credential_kind: "oauth",
            secret_kind: "codex-oauth",
            credential: "at-codex-x",
            refresh_credential: None,
            secret_envelope: Some("{}"),
            identity: None,
            quota: None,
            expires_at: None,
            native_slot: Some("none"),
            relogin_account_id: None,
        })
        .unwrap();
        let cx_id = cx["id"].as_str().unwrap();
        let err = open_terminal_with(&json!({ "accountId": cx_id })).unwrap_err();
        assert!(err.contains("codex 不支持终端登录入口"), "err={err}");
    }

    #[test]
    fn switch_app_requires_closed_gates_on_process_probe() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());
        let wb = upstream_accounts::add_authorized(AuthorizedAccountInput {
            agent_id: "workbuddy",
            scope: "wb-cn",
            name: "wb-user",
            credential_kind: "snapshot",
            secret_kind: "workbuddy-snapshot",
            credential: "",
            refresh_credential: None,
            secret_envelope: Some("{}"),
            identity: None,
            quota: None,
            expires_at: None,
            native_slot: Some("file-set"),
            relogin_account_id: None,
        })
        .unwrap();
        let wb_id = wb["id"].as_str().unwrap().to_string();

        // 进程运行中：返回 appRunning:true，不写盘、不改在用标记（且探测按该服务的进程名询问）。
        let probed: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
        let result = switch_app_probe(&json!({ "agentId": "workbuddy", "accountId": wb_id }), &|image| {
            probed.borrow_mut().push(image.to_string());
            image == "WorkBuddy.exe"
        })
        .unwrap();
        assert_eq!(result["ok"], false, "result={result}");
        assert_eq!(result["appRunning"], true);
        assert!(probed.borrow().iter().any(|image| image == "WorkBuddy.exe"));
        assert!(!upstream_accounts::get_record(&wb_id).unwrap().in_use, "运行中不得标记在用");

        // 进程未运行：进入写回（本 fixture 的信封是空对象，workbuddy adapter 会明确报错——不假装成功）。
        let err = switch_app_probe(&json!({ "agentId": "workbuddy", "accountId": wb_id }), &|_| false)
            .unwrap_err();
        assert!(!err.contains("app_running"), "不再无条件返回 app_running: {err}");
        assert!(!upstream_accounts::get_record(&wb_id).unwrap().in_use);

        // 账号不属于该 Agent：明确错误码。
        let err = switch_app_probe(&json!({ "agentId": "claude", "accountId": wb_id }), &|_| false).unwrap_err();
        assert!(err.contains("upstream_account_agent_mismatch"), "err={err}");
    }

    #[test]
    fn quota_refresh_claude_uses_usage_endpoint_and_keeps_old_cache_on_failure() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());
        write_claude_fixture(dir.path(), "claude@example.com", "acc-1");
        let collected = collect_with(&json!({ "agentId": "claude" })).unwrap();
        let account_id = collected["accountId"].as_str().unwrap().to_string();

        let fake = FakeTransport::new(vec![ok(json!({
            "five_hour": { "utilization": 13.0, "resets_at": "2026-12-26T12:00:00Z" },
            "seven_day": { "utilization": 2.0, "resets_at": "2027-01-01T00:00:00Z" }
        }))]);
        let result = quota_refresh_with(&json!({ "accountId": account_id }), &fake).unwrap();
        assert_eq!(result["refreshed"], 1, "result={result}");
        let quota = upstream_accounts::get_record(&account_id).unwrap().quota.unwrap();
        assert_eq!(quota.source.as_deref(), Some("claude"));
        assert_eq!(quota.windows.len(), 2);
        assert_eq!(quota.windows[0].used, Some(13.0));
        let requests = fake.take_requests();
        assert!(requests[0].url.contains("/api/oauth/usage"));
        assert!(requests[0]
            .headers
            .iter()
            .any(|(key, value)| key.eq_ignore_ascii_case("authorization") && value == "Bearer at-claude-1"));

        // 失败：保留上次成功缓存 + 记 lastError；refreshed 不增加。
        let failing = FakeTransport::new(vec![Ok(HttpResponse { status: 500, body: json!({}), ..Default::default() })]);
        let result = quota_refresh_with(&json!({ "accountId": account_id }), &failing).unwrap();
        assert_eq!(result["refreshed"], 0);
        let quota = upstream_accounts::get_record(&account_id).unwrap().quota.unwrap();
        assert_eq!(quota.windows.len(), 2, "失败保留上次成功缓存");
        assert!(quota.last_error.is_some());
    }

    #[test]
    fn kimi_device_flow_relogin_switch_and_quota() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());

        let device = json!({
            "device_code": "kimi-dev-1",
            "user_code": "KIMI-1",
            "verification_uri_complete": "https://auth.kimi.com/verify?user_code=KIMI-1",
            "expires_in": 600,
            "interval": 5
        });
        let fake = FakeTransport::new(vec![
            ok(device.clone()),
            ok(json!({ "error": "authorization_pending" })),
            ok(json!({ "access_token": "at-kimi-1", "refresh_token": "rt-kimi-1", "expires_in": 3600 })),
            ok(json!({ "nickname": "kimi-dev", "user_id": "u-kimi" })),
        ]);
        let started = login_start_with(&json!({ "agentId": "kimi", "method": "device" }), &fake).unwrap();
        assert_eq!(started["kind"], "device");
        assert_eq!(started["userCode"], "KIMI-1");
        assert!(started["verifyUrl"].as_str().unwrap().contains("user_code=KIMI-1"));
        let flow_id = started["flowId"].as_str().unwrap().to_string();

        assert_eq!(login_poll_with(&json!({ "flowId": flow_id }), &fake).unwrap()["status"], "pending");
        let done = login_poll_with(&json!({ "flowId": flow_id }), &fake).unwrap();
        assert_eq!(done["status"], "done", "done={done}");
        let account_id = done["accountId"].as_str().unwrap().to_string();

        let record = upstream_accounts::get_record(&account_id).unwrap();
        assert_eq!(record.agent_id, "kimi");
        assert_eq!(record.credential_kind.as_deref(), Some("oauth"));
        assert_eq!(record.secret_kind.as_deref(), Some("kimi-oauth"));
        assert_eq!(record.credential, "at-kimi-1");
        assert_eq!(record.identity.as_ref().and_then(|i| i.login.as_deref()), Some("kimi-dev"));
        assert!(record.in_use);
        let urls: Vec<String> = fake.take_requests().into_iter().map(|r| r.url).collect();
        assert_eq!(urls.len(), 4, "urls={urls:?}");
        assert!(urls[0].ends_with("/api/oauth/device_authorization"));
        assert!(urls[1].ends_with("/api/oauth/token"));
        assert!(urls[2].ends_with("/api/oauth/token"));
        assert!(urls[3].ends_with("/coding/v1/me"));

        // 额度：新版比例口径 → 写入缓存。
        let quota_fake = FakeTransport::new(vec![ok(json!({
            "user_level_name": "Pro",
            "usages": {
                "limit_5h": { "used_ratio": 0.25, "reset_time": "2026-12-26T12:00:00Z" },
                "limit_7d": { "used_ratio": 0.5 }
            }
        }))]);
        let refreshed = quota_refresh_with(&json!({ "accountId": account_id }), &quota_fake).unwrap();
        assert_eq!(refreshed["refreshed"], 1, "refreshed={refreshed}");
        let quota = upstream_accounts::get_record(&account_id).unwrap().quota.unwrap();
        assert_eq!(quota.source.as_deref(), Some("kimi"));
        assert_eq!(quota.plan.as_deref(), Some("Pro"));
        assert_eq!(quota.windows[0].used, Some(25.0));

        // 切换原生槽：kimi 不要求关客户端（探针恒 true 也不拦），写回 ~/.kimi-code/credentials/kimi-code.json。
        let switched = switch_app_probe(&json!({ "agentId": "kimi", "accountId": account_id }), &|_| true).unwrap();
        assert_eq!(switched["ok"], true, "switched={switched}");
        assert_eq!(switched["requiresRestart"], false);
        assert_eq!(switched["appRunning"], false);
        let native_path = dir.path().join(".kimi-code").join("credentials").join("kimi-code.json");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&native_path).unwrap()).unwrap();
        assert_eq!(saved["access_token"], "at-kimi-1");
        assert_eq!(saved["refresh_token"], "rt-kimi-1");

        // relogin：设备码流重新授权 → 原地刷新同一行。
        let relogin_fake = FakeTransport::new(vec![
            ok(device),
            ok(json!({ "access_token": "at-kimi-2", "refresh_token": "rt-kimi-2", "expires_in": 3600 })),
            ok(json!({ "nickname": "kimi-dev", "user_id": "u-kimi" })),
        ]);
        let again = relogin_with(&json!({ "accountId": account_id }), &relogin_fake).unwrap();
        assert_eq!(again["kind"], "device");
        assert_eq!(again["userCode"], "KIMI-1");
        let relogin_flow = again["flowId"].as_str().unwrap().to_string();
        let polled = login_poll_with(&json!({ "flowId": relogin_flow }), &relogin_fake).unwrap();
        assert_eq!(polled["status"], "done", "polled={polled}");
        assert_eq!(polled["accountId"], account_id.as_str(), "relogin 应原地刷新同一行");
        assert_eq!(upstream_accounts::get_record(&account_id).unwrap().credential, "at-kimi-2");
    }

    #[test]
    fn dsh_browser_flow_writes_grant_collect_and_wallet_quota() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());
        let path = dir.path().join(".dsh/.credentials.yaml");
        assert_eq!(dsh::credentials_path(), path);

        let start_fake = FakeTransport::new(vec![ok(json!({
            "code": 0,
            "data": { "biz_data": {
                "authorize_url": "https://platform.deepseek.com/dsh/authorize?authorize_id=auth-1",
                "authorize_id": "auth-1",
                "expires_in": 600
            } }
        }))]);
        let started = login_start_with(&json!({ "agentId": "dsh", "method": "browser" }), &start_fake).unwrap();
        assert_eq!(started["kind"], "browser");
        assert!(started["url"].as_str().unwrap().starts_with("https://platform.deepseek.com/dsh/authorize"));
        let flow_id = started["flowId"].as_str().unwrap().to_string();
        assert_eq!(login_poll_with(&json!({ "flowId": flow_id }), &start_fake).unwrap()["status"], "pending");

        // 回调 URL 里带 flow 的 state → 兑换令牌 + 身份 + 写回本机 .credentials.yaml。
        let state = flow::get(&flow_id).unwrap().oauth_state.expect("flow state");
        let callback = format!("http://127.0.0.1:53682/oauth/callback?code=dsh-code-1&state={state}");
        let submit_fake = FakeTransport::new(vec![
            ok(json!({ "code": 0, "data": { "biz_data": { "token": "dsh-token-1" } } })),
            ok(json!({ "code": 0, "data": { "biz_data": {
                "id": "u-dsh",
                "id_profile": { "name": "DeepSeek 用户" }
            } } })),
        ]);
        let submitted = login_submit_with(&json!({ "flowId": flow_id, "codeOrUrl": callback }), &submit_fake).unwrap();
        assert_eq!(submitted["status"], "done", "submitted={submitted}");
        let account_id = submitted["accountId"].as_str().unwrap().to_string();

        let record = upstream_accounts::get_record(&account_id).unwrap();
        assert_eq!(record.agent_id, "dsh");
        assert_eq!(record.credential_kind.as_deref(), Some("oauth"));
        assert_eq!(record.secret_kind.as_deref(), Some("dsh-grant"));
        assert_eq!(record.credential, "dsh-token-1");
        assert_eq!(record.identity.as_ref().and_then(|i| i.login.as_deref()), Some("DeepSeek 用户"));
        let urls: Vec<String> = submit_fake.take_requests().into_iter().map(|r| r.url).collect();
        assert_eq!(urls.len(), 2);
        assert!(urls[0].ends_with("/auth-api/v0/dsh/auth_exchange"));
        assert!(urls[1].ends_with("/auth-api/v0/users/current"));

        // 本机 .credentials.yaml 已写入 grant（DSH 重载即登录）且保留设备 id 记录。
        let yaml_text = std::fs::read_to_string(path).unwrap();
        assert!(yaml_text.contains("dsh-token-1"), "yaml={yaml_text}");
        assert!(yaml_text.contains("deepseek-account-platform/device"), "yaml={yaml_text}");

        // 收录：单账号原地刷新同一行（不新增第二行）。
        let before = upstream_accounts::account_records().len();
        let collected = collect_with(&json!({ "agentId": "dsh" })).unwrap();
        assert_eq!(collected["accountId"], account_id.as_str(), "collect 应刷新登录行");
        assert_eq!(upstream_accounts::account_records().len(), before);
        assert!(upstream_accounts::get_record(&account_id).unwrap().in_use);

        // 钱包额度：get_user_summary → 充值钱包 + 赠钱包余额。
        let wallet_fake = FakeTransport::new(vec![ok(json!({
            "code": 0,
            "data": { "biz_data": {
                "normal_wallets": [ { "currency": "CNY", "balance": "120.5" } ],
                "bonus_wallets": [ { "currency": "CNY", "balance": "19.5" } ]
            } }
        }))]);
        let refreshed = quota_refresh_with(&json!({ "accountId": account_id }), &wallet_fake).unwrap();
        assert_eq!(refreshed["refreshed"], 1, "refreshed={refreshed}");
        let quota = upstream_accounts::get_record(&account_id).unwrap().quota.unwrap();
        assert_eq!(quota.source.as_deref(), Some("dsh"));
        assert_eq!(quota.balance, Some(140.0));
        let requests = wallet_fake.take_requests();
        assert!(requests[0].url.ends_with("/api/v0/users/get_user_summary"));
        assert!(requests[0]
            .headers
            .iter()
            .any(|(key, value)| key == "x-dsh-auth-token" && value == "dsh-token-1"));

        // 单账号服务：switch_app 明确拒绝（switch_unsupported）。
        let err = switch_app_probe(&json!({ "agentId": "dsh", "accountId": account_id }), &|_| false).unwrap_err();
        assert!(err.contains("switch_unsupported"), "err={err}");
    }

    #[test]
    fn workbuddy_collect_requires_closed_switch_and_quota() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());
        let previous_cfg = std::env::var_os("WORKBUDDY_CONFIG_DIR");
        let cfg = dir.path().join("wb-config");
        std::fs::create_dir_all(&cfg).unwrap();
        std::env::set_var("WORKBUDDY_CONFIG_DIR", &cfg);

        let auth_path = cfg
            .join("auth")
            .join(crate::modules::region::region_spec(crate::modules::region::Region::Cn).auth_filename);
        std::fs::create_dir_all(auth_path.parent().unwrap()).unwrap();
        std::fs::write(
            &auth_path,
            json!({
                "account": { "uid": "u-wb-1", "nickname": "wb-user", "email": "wb@example.com" },
                "auth": {
                    "accessToken": "wb-at-1",
                    "refreshToken": "wb-rt-1",
                    "tokenType": "Bearer",
                    "domain": "www.codebuddy.cn",
                    "expiresAt": 1_791_912_333_558i64
                },
                "domain": "www.codebuddy.cn"
            })
            .to_string(),
        )
        .unwrap();

        let result = (|| -> Result<(), String> {
            // 快照收录流：start("snapshot") → 前端直接 collect。
            let fake = FakeTransport::new(vec![]);
            let started = login_start_with(&json!({ "agentId": "workbuddy", "method": "snapshot" }), &fake)?;
            assert_eq!(started["kind"], "snapshot");
            let collected = collect_with(&json!({ "agentId": "workbuddy" }))?;
            let account_id = collected["accountId"].as_str().unwrap().to_string();
            let record = upstream_accounts::get_record(&account_id).unwrap();
            assert_eq!(record.agent_id, "workbuddy");
            assert_eq!(record.credential_kind.as_deref(), Some("snapshot"));
            assert_eq!(record.secret_kind.as_deref(), Some("workbuddy-snapshot"));
            assert_eq!(record.identity.as_ref().and_then(|i| i.login.as_deref()), Some("wb-user"));
            assert!(record.in_use);
            let _ = login_cancel_with(&json!({ "flowId": started["flowId"] }));

            // 需关客户端：WorkBuddy.exe 运行中 → appRunning:true，不写盘不改在用。
            let switched = switch_app_probe(&json!({ "agentId": "workbuddy", "accountId": account_id }), &|image| {
                image == "WorkBuddy.exe"
            })?;
            assert_eq!(switched["ok"], false, "switched={switched}");
            assert_eq!(switched["appRunning"], true);
            // 进程已退出 → 写回本机认证文件并标记在用。
            let switched = switch_app_probe(&json!({ "agentId": "workbuddy", "accountId": account_id }), &|_| false)?;
            assert_eq!(switched["ok"], true, "switched={switched}");
            assert_eq!(switched["requiresRestart"], true);
            assert_eq!(switched["appRunning"], false);
            assert!(upstream_accounts::get_record(&account_id).unwrap().in_use);

            // 额度：个人号资源汇总。
            let quota_fake = FakeTransport::new(vec![ok(json!({
                "code": 0,
                "data": {
                    "SubscriptionPackageName": "体验版",
                    "Packages": [
                        { "CycleTotalCapacity": 1000.0, "CycleRemainCapacity": 600.0, "CycleUsedCapacity": 400.0 }
                    ]
                }
            }))]);
            let refreshed = quota_refresh_with(&json!({ "accountId": account_id }), &quota_fake)?;
            assert_eq!(refreshed["refreshed"], 1, "refreshed={refreshed}");
            let quota = upstream_accounts::get_record(&account_id).unwrap().quota.unwrap();
            assert_eq!(quota.source.as_deref(), Some("workbuddy"));
            assert_eq!(quota.credits.as_ref().and_then(|c| c.remaining), Some(600.0));
            Ok(())
        })();
        match previous_cfg {
            Some(value) => std::env::set_var("WORKBUDDY_CONFIG_DIR", value),
            None => std::env::remove_var("WORKBUDDY_CONFIG_DIR"),
        }
        result.unwrap();
    }

    #[test]
    fn codebuddy_collect_requires_closed_switch_and_quota() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());
        let auth_dir = codebuddy::auth_dir_for(dir.path(), None, None);
        assert_eq!(codebuddy::auth_dir(), auth_dir);
        std::fs::create_dir_all(&auth_dir).unwrap();
        std::fs::write(
            auth_dir.join("Tencent-Cloud.coding-copilot.info"),
            json!({
                "account": { "uid": "u-cb-1", "nickname": "cb-user" },
                "auth": {
                    "accessToken": "cb-at-1",
                    "refreshToken": "cb-rt-1",
                    "domain": "www.codebuddy.cn"
                }
            })
            .to_string(),
        )
        .unwrap();

        let result = (|| -> Result<(), String> {
            // CLI 登录流：start("cli") → submit("") 读本机凭据入库。
            let fake = FakeTransport::new(vec![]);
            let started = login_start_with(&json!({ "agentId": "codebuddy", "method": "cli" }), &fake)?;
            assert_eq!(started["kind"], "cli");
            let flow_id = started["flowId"].as_str().unwrap().to_string();
            let submitted = login_submit_with(&json!({ "flowId": flow_id, "codeOrUrl": "" }), &fake)?;
            assert_eq!(submitted["status"], "done", "submitted={submitted}");
            let account_id = submitted["accountId"].as_str().unwrap().to_string();

            let record = upstream_accounts::get_record(&account_id).unwrap();
            assert_eq!(record.agent_id, "codebuddy");
            assert_eq!(record.secret_kind.as_deref(), Some("codebuddy-snapshot"));
            assert_eq!(record.identity.as_ref().and_then(|i| i.edition.as_deref()), Some("www.codebuddy.cn"));
            assert_eq!(record.identity.as_ref().and_then(|i| i.login.as_deref()), Some("cb-user"));

            // 需关客户端：CodeBuddy.exe 运行中 → appRunning:true，且不改在用标记。
            let in_use_before = upstream_accounts::get_record(&account_id).unwrap().in_use;
            let running = switch_app_probe(&json!({ "agentId": "codebuddy", "accountId": account_id }), &|image| {
                image == "CodeBuddy.exe"
            })?;
            assert_eq!(running["ok"], false, "running={running}");
            assert_eq!(running["appRunning"], true);
            assert_eq!(running["requiresRestart"], false);
            assert_eq!(
                upstream_accounts::get_record(&account_id).unwrap().in_use,
                in_use_before,
                "运行中不得改在用标记"
            );
            // 退出后写回凭据文件（realm 域名保留在白名单内）。
            let switched = switch_app_probe(&json!({ "agentId": "codebuddy", "accountId": account_id }), &|_| false)?;
            assert_eq!(switched["ok"], true, "switched={switched}");
            assert_eq!(switched["requiresRestart"], true);
            assert!(upstream_accounts::get_record(&account_id).unwrap().in_use);

            // 额度：个人号资源汇总 → {domain} 白名单站点。
            let quota_fake = FakeTransport::new(vec![ok(json!({
                "code": 0,
                "data": {
                    "SubscriptionPackageName": "Pro",
                    "Packages": [
                        { "CycleTotalCapacity": 500.0, "CycleRemainCapacity": 320.0, "CycleUsedCapacity": 180.0 }
                    ]
                }
            }))]);
            let refreshed = quota_refresh_with(&json!({ "accountId": account_id }), &quota_fake)?;
            assert_eq!(refreshed["refreshed"], 1, "refreshed={refreshed}");
            let quota = upstream_accounts::get_record(&account_id).unwrap().quota.unwrap();
            assert_eq!(quota.source.as_deref(), Some("codebuddy"));
            assert_eq!(quota.plan.as_deref(), Some("Pro"));
            let requests = quota_fake.take_requests();
            assert_eq!(requests[0].url, "https://www.codebuddy.cn/billing/meter/get-user-resource-summary");
            assert!(requests[0].headers.iter().any(|(key, value)| key == "X-User-Id" && value == "u-cb-1"));
            Ok(())
        })();
        result.unwrap();
    }

    /// relogin 覆盖：10 家全部离线可验证（codex / copilot / grokbuild / claude / kimi / dsh / agy /
    /// workbuddy / codebuddy / qoder）。qoder 的 browser 流只本地生成 PKCE 与 machine_id
    /// （`qoder::oauth::login_start_for` 不联网），在隔离 home 下可直接跑。
    #[test]
    fn relogin_wires_offline_services_with_expected_flows() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());

        let add = |agent_id: &str| -> String {
            let scope = default_scope(agent_id).expect("default scope");
            let saved = upstream_accounts::add_authorized(AuthorizedAccountInput {
                agent_id,
                scope: &scope,
                name: &format!("{agent_id}-relogin"),
                credential_kind: "oauth",
                secret_kind: "test",
                credential: "old-token",
                refresh_credential: None,
                secret_envelope: Some("{}"),
                identity: None,
                quota: None,
                expires_at: None,
                native_slot: Some("none"),
                relogin_account_id: None,
            })
            .unwrap();
            saved["id"].as_str().unwrap().to_string()
        };
        let empty = FakeTransport::new(vec![]);

        // claude / agy / codebuddy：CLI 登录流（不联网）。
        for agent in ["claude", "agy", "codebuddy"] {
            let id = add(agent);
            let flow = relogin_with(&json!({ "accountId": id }), &empty).unwrap();
            assert_eq!(flow["kind"], "cli", "{agent}: {flow}");
            assert!(flow["flowId"].as_str().is_some());
        }
        // codex：粘贴回调流（本地生成 PKCE，不联网）。
        let codex_id = add("codex");
        let flow = relogin_with(&json!({ "accountId": codex_id }), &empty).unwrap();
        assert_eq!(flow["kind"], "paste", "codex: {flow}");
        // copilot：设备码流。
        let copilot_id = add("copilot");
        let copilot_fake = FakeTransport::new(vec![ok(json!({
            "device_code": "gh-d",
            "user_code": "GH-1",
            "verification_uri": "https://github.com/login/device",
            "expires_in": 900,
            "interval": 5
        }))]);
        let flow = relogin_with(&json!({ "accountId": copilot_id }), &copilot_fake).unwrap();
        assert_eq!(flow["kind"], "device", "copilot: {flow}");
        assert_eq!(flow["userCode"], "GH-1");
        // grokbuild：OIDC discovery + 设备码流。
        let grok_id = add("grokbuild");
        let grok_fake = FakeTransport::new(vec![
            ok(json!({
                "device_authorization_endpoint": "https://auth.x.ai/device",
                "token_endpoint": "https://auth.x.ai/token"
            })),
            ok(json!({
                "device_code": "xai-d",
                "user_code": "XAI-1",
                "verification_uri_complete": "https://auth.x.ai/verify?code=XAI-1",
                "expires_in": 600,
                "interval": 5
            })),
        ]);
        let flow = relogin_with(&json!({ "accountId": grok_id }), &grok_fake).unwrap();
        assert_eq!(flow["kind"], "device", "grokbuild: {flow}");
        assert_eq!(flow["userCode"], "XAI-1");
        // kimi：设备码流。
        let kimi_id = add("kimi");
        let kimi_fake = FakeTransport::new(vec![ok(json!({
            "device_code": "kimi-d",
            "user_code": "KIMI-9",
            "verification_uri_complete": "https://auth.kimi.com/verify?user_code=KIMI-9",
            "expires_in": 600,
            "interval": 5
        }))]);
        let flow = relogin_with(&json!({ "accountId": kimi_id }), &kimi_fake).unwrap();
        assert_eq!(flow["kind"], "device", "kimi: {flow}");
        assert_eq!(flow["userCode"], "KIMI-9");
        // dsh：browser 授权页流。
        let dsh_id = add("dsh");
        let dsh_fake = FakeTransport::new(vec![ok(json!({
            "code": 0,
            "data": { "biz_data": {
                "authorize_url": "https://platform.deepseek.com/dsh/authorize?authorize_id=a-2",
                "authorize_id": "a-2",
                "expires_in": 600
            } }
        }))]);
        let flow = relogin_with(&json!({ "accountId": dsh_id }), &dsh_fake).unwrap();
        assert_eq!(flow["kind"], "browser", "dsh: {flow}");
        assert!(flow["url"].as_str().unwrap().contains("/dsh/authorize"));
        // workbuddy：快照收录（无本机登录时报明确错误；有登录时原地刷新并返回已完成的 snapshot 流）。
        let wb_id = add("workbuddy");
        let err = relogin_with(&json!({ "accountId": wb_id }), &empty).unwrap_err();
        assert!(err.contains("未检测到本机 workbuddy 登录"), "err={err}");
        let previous_cfg = std::env::var_os("WORKBUDDY_CONFIG_DIR");
        let cfg = dir.path().join("wb-relogin");
        std::fs::create_dir_all(cfg.join("auth")).unwrap();
        std::env::set_var("WORKBUDDY_CONFIG_DIR", &cfg);
        std::fs::create_dir_all(cfg.join("auth")).unwrap();
        // 按 auth_file 的落点规则写文件：<配置根>/auth/<cn 文件名>。
        let target = cfg.join("auth").join(
            crate::modules::region::region_spec(crate::modules::region::Region::Cn).auth_filename,
        );
        std::fs::write(
            &target,
            json!({
                "account": { "uid": "u-wb-9", "nickname": "wb-relogin-user" },
                "auth": { "accessToken": "wb-at-9", "refreshToken": "wb-rt-9", "domain": "www.codebuddy.cn" },
                "domain": "www.codebuddy.cn"
            })
            .to_string(),
        )
        .unwrap();
        let ok_flow = relogin_with(&json!({ "accountId": wb_id }), &empty);
        match previous_cfg {
            Some(value) => std::env::set_var("WORKBUDDY_CONFIG_DIR", value),
            None => std::env::remove_var("WORKBUDDY_CONFIG_DIR"),
        }
        let flow = ok_flow.unwrap();
        assert_eq!(flow["kind"], "snapshot", "workbuddy: {flow}");
        let polled = login_poll_with(&json!({ "flowId": flow["flowId"] }), &empty).unwrap();
        assert_eq!(polled["status"], "done", "polled={polled}");
        assert_eq!(polled["accountId"], wb_id.as_str(), "relogin 原地刷新同一行");
        assert_eq!(upstream_accounts::get_record(&wb_id).unwrap().credential, "wb-at-9");
        // qoder：browser 授权页流（本地生成 PKCE / machine_id，不联网）。
        let qoder_id = add("qoder");
        let flow = relogin_with(&json!({ "accountId": qoder_id }), &empty).unwrap();
        assert_eq!(flow["kind"], "browser", "qoder: {flow}");
        let qoder_url = flow["url"].as_str().expect("qoder 授权页 url");
        assert!(
            qoder_url.contains("selectAccounts") && qoder_url.contains("challenge_method=S256"),
            "qoder 授权页应带 PKCE: {qoder_url}"
        );
        let _ = login_cancel_with(&json!({ "flowId": flow["flowId"] }));
    }

    // ── 缺口闭合：grokbuild 额度（gRPC-web 账单）+ agy 任意账号额度 ──

    fn pb_varint(mut value: u64) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let byte = (value & 0x7F) as u8;
            value >>= 7;
            if value == 0 {
                out.push(byte);
                break;
            }
            out.push(byte | 0x80);
        }
        out
    }

    fn pb_field_varint(number: u64, value: u64) -> Vec<u8> {
        let mut out = pb_varint(number << 3);
        out.extend(pb_varint(value));
        out
    }

    fn pb_field_float(number: u64, value: f32) -> Vec<u8> {
        let mut out = pb_varint((number << 3) | 5);
        out.extend(value.to_bits().to_le_bytes());
        out
    }

    fn pb_field_message(number: u64, payload: &[u8]) -> Vec<u8> {
        let mut out = pb_varint((number << 3) | 2);
        out.extend(pb_varint(payload.len() as u64));
        out.extend(payload);
        out
    }

    fn pb_grpc_frame(flags: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![flags];
        out.extend((payload.len() as u32).to_be_bytes());
        out.extend(payload);
        out
    }

    /// grokbuild 额度：不再「无公开端点的跳过」，走 grok.com gRPC-web 账单端点 +
    /// Grok CLI 设置端点套餐名；失败保留旧缓存、写 lastError。
    #[test]
    fn quota_refresh_grokbuild_parses_grpc_web_billing_and_keeps_old_cache() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());

        let scope = default_scope("grokbuild").expect("default scope");
        let saved = upstream_accounts::add_authorized(AuthorizedAccountInput {
            agent_id: "grokbuild",
            scope: &scope,
            name: "grok-user",
            credential_kind: "oauth",
            secret_kind: "xai-oauth",
            credential: "xai-at-1",
            refresh_credential: Some("xai-rt-1"),
            secret_envelope: Some("{\"kind\":\"xai-oauth\"}"),
            identity: None,
            quota: None,
            expires_at: None,
            native_slot: None,
            relogin_account_id: None,
        })
        .expect("add");
        let account_id = saved["id"].as_str().unwrap().to_string();

        let now_secs = chrono::Utc::now().timestamp();
        let reset_ts = (now_secs + 30 * 86_400) as u64;
        let inner = [
            pb_field_float(1, 33.0),
            pb_field_message(5, &pb_field_varint(1, reset_ts)),
        ]
        .concat();
        let mut body = pb_grpc_frame(0, &pb_field_message(1, &inner));
        body.extend(pb_grpc_frame(0x80, b"grpc-status: 0\r\n"));

        let fake = FakeTransport::new(vec![
            Ok(HttpResponse {
                status: 200,
                body: json!({}),
                raw_bytes: Some(body),
                ..Default::default()
            }),
            Ok(HttpResponse::ok(json!({ "subscription_tier_display": "SuperGrok" }))),
        ]);
        let result = quota_refresh_with(&json!({ "agentId": "grokbuild" }), &fake).unwrap();
        assert_eq!(result["refreshed"], 1, "{result}");
        assert_eq!(result["skipped"], 0);
        let quota = upstream_accounts::get_record(&account_id)
            .unwrap()
            .quota
            .expect("quota");
        assert_eq!(quota.plan.as_deref(), Some("SuperGrok"));
        assert_eq!(quota.source.as_deref(), Some("grokbuild"));
        assert_eq!(quota.windows.len(), 1);
        assert_eq!(quota.windows[0].id, "monthly");
        assert_eq!(quota.windows[0].used, Some(33.0));
        assert_eq!(quota.windows[0].limit, Some(100.0));
        assert_eq!(quota.windows[0].reset_at, Some(reset_ts as i64 * 1000));
        let requests = fake.take_requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].url, xai::GROK_BILLING_URL);
        assert!(requests[0]
            .headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer xai-at-1"));
        assert!(requests[0].raw_body.is_some(), "gRPC-web 空帧体");
        assert_eq!(requests[1].url, xai::GROK_SETTINGS_URL);

        // 失败分支：401 → Err 落库为 lastError，旧缓存保留，refreshed=0。
        let failing = FakeTransport::new(vec![Ok(HttpResponse {
            status: 401,
            body: json!({}),
            ..Default::default()
        })]);
        let result = quota_refresh_with(&json!({ "accountId": account_id }), &failing).unwrap();
        assert_eq!(result["refreshed"], 0, "{result}");
        let quota = upstream_accounts::get_record(&account_id)
            .unwrap()
            .quota
            .unwrap();
        assert!(
            quota
                .last_error
                .as_deref()
                .unwrap_or("")
                .contains("Grok"),
            "last_error={:?}",
            quota.last_error
        );
        assert_eq!(quota.windows.len(), 1, "失败时保留上次成功的额度窗口");
        assert_eq!(quota.windows[0].used, Some(33.0));
    }

    /// agy 额度：不再限制「仅钥匙串当前账号」——信封里收录的整条凭据（含
    /// refresh_token）可给任意 agy 账号刷新；本测试完全不读系统钥匙串。
    #[test]
    fn quota_refresh_agy_uses_envelope_for_non_current_account() {
        let _home = home_lock();
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = HomeOverrideGuard::set(dir.path());

        let credential = json!({
            "token": {
                "access_token": "agy-at-1",
                "refresh_token": "agy-rt-1",
                "expiry": chrono::Utc::now().timestamp_millis() + 3_600_000,
            },
            "id_token_email": "alice@example.com",
        });
        let envelope = json!({ "kind": "agy-keychain", "credential": credential });
        let envelope_text = serde_json::to_string(&envelope).unwrap();
        let scope = default_scope("agy").expect("default scope");
        let saved = upstream_accounts::add_authorized(AuthorizedAccountInput {
            agent_id: "agy",
            scope: &scope,
            name: "alice@example.com",
            credential_kind: "oauth",
            secret_kind: "agy-keychain",
            credential: "agy-at-1",
            refresh_credential: Some("agy-rt-1"),
            secret_envelope: Some(&envelope_text),
            identity: Some(AccountIdentity {
                login: Some("alice@example.com".to_string()),
                plan: None,
                org: None,
                edition: None,
            }),
            quota: None,
            expires_at: None,
            native_slot: Some("keychain"),
            relogin_account_id: None,
        })
        .expect("add");
        let account_id = saved["id"].as_str().unwrap().to_string();

        let fake = FakeTransport::new(vec![
            ok(json!({
                "cloudaicompanionProject": "proj-1",
                "currentTier": "Pro",
            })),
            ok(json!({
                "buckets": [{
                    "modelId": "gemini-2.5-pro",
                    "remainingFraction": 0.4,
                    "resetTime": "2026-12-27T00:00:00+08:00",
                }]
            })),
        ]);
        let result = quota_refresh_with(&json!({ "agentId": "agy" }), &fake).unwrap();
        assert_eq!(result["refreshed"], 1, "{result}");
        assert_eq!(result["skipped"], 0);
        let quota = upstream_accounts::get_record(&account_id)
            .unwrap()
            .quota
            .expect("quota");
        assert_eq!(quota.plan.as_deref(), Some("Pro"));
        assert_eq!(quota.source.as_deref(), Some("agy"));
        assert_eq!(quota.windows.len(), 1);
        assert_eq!(quota.windows[0].id, "pro");
        assert_eq!(quota.windows[0].used, Some(60.0));
        assert_eq!(fake.take_requests().len(), 2, "loadCodeAssist + retrieveUserQuota");
    }
}
