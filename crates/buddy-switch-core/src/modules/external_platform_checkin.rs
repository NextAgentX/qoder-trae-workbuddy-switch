//! 小浣熊 / Loomy 每日积分签到（纯 HTTP，无需浏览器）。
//!
//! - **小浣熊**：两步领取——先 `GET /api/web/office/v3/setting_info` 激活当日
//!   Web 会话并读取 `daily_point_claim`，再 `POST /api/web/desktop/v1/login/points/grant`
//!   领取当日积分；`data.granted=true` 表示本次领到，`false` 表示今日已领过（幂等）。
//!   接口与头字段对齐 `AIcivilization/dsh-checkin-all` 的 `xiaohuanxiong.js`。
//! - **Loomy**：签到即客户端每次登录都会调的 `POST /api/v1/points/first-login`；
//!   服务端每天只发放一次，响应里的 `alreadyProcessed` 区分「今日首次刷新」与重复调用。
//!
//! 豆包的浏览器签到状态机仍在 `external_doubao_checkin.rs`；本模块负责
//! 小浣熊 / Loomy 的 HTTP 领取、签到场次记录与排程，并作为统一分发入口
//! （`snapshot` / `checkin` / `set_schedule`）兼容三个平台。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Client, Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::config::{atomic_write, ensure_private_dir, now_ms, store_dir};
use super::cst;
use super::external_credits;
use super::external_doubao_checkin::{
    STATUS_AUTH, STATUS_CLAIMED, STATUS_DONE, STATUS_ERROR, STATUS_FAILED, STATUS_INELIGIBLE,
};

const RECORD_LIMIT: usize = 60;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const DEFAULT_SCHEDULE_TIME: &str = "09:30";

const RACCOON_HOST: &str = "https://xiaohuanxiong.com";
const RACCOON_SETTING_URL: &str = "https://xiaohuanxiong.com/api/web/office/v3/setting_info";
const RACCOON_HEARTBEAT_URL: &str =
    "https://xiaohuanxiong.com/api/web/auth/v1/devices_current_heartbeat";
const RACCOON_GRANT_URL: &str = "https://xiaohuanxiong.com/api/web/desktop/v1/login/points/grant";
const RACCOON_REFRESH_URL: &str = "https://xiaohuanxiong.com/api/web/auth/v1/refresh";
const RACCOON_CLIENT_VERSION: &str = "v1.3.3";
const RACCOON_DESKTOP_PLATFORM: &str = "desktop-windows";

const LOOMY_FIRST_LOGIN_URL: &str = "https://loomyad.xunfei.cn/api/v1/points/first-login";

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// 单账号当天的签到尝试（字段与豆包签到保持同一前端契约）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Attempt {
    pub day: String,
    pub status: String,
    pub at: i64,
    pub claimed_today: bool,
    pub rechecks: u32,
    pub source: String,
    pub message: String,
    pub reward: Option<i64>,
    pub continuous_days: Option<i64>,
}

impl Default for Attempt {
    fn default() -> Self {
        Self {
            day: String::new(),
            status: String::new(),
            at: 0,
            claimed_today: false,
            rechecks: 0,
            source: String::new(),
            message: String::new(),
            reward: None,
            continuous_days: None,
        }
    }
}

impl Attempt {
    fn checked_in(&self) -> bool {
        matches!(self.status.as_str(), STATUS_CLAIMED | STATUS_DONE)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub account_id: String,
    pub account_name: String,
    pub at: i64,
    pub day: String,
    pub source: String,
    pub status: String,
    pub message: String,
    pub reward: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Store {
    scheduler_enabled: bool,
    scheduler_time: String,
    last_run_at: Option<i64>,
    attempts: BTreeMap<String, Attempt>,
    records: Vec<Record>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            scheduler_enabled: false,
            scheduler_time: DEFAULT_SCHEDULE_TIME.to_string(),
            last_run_at: None,
            attempts: BTreeMap::new(),
            records: Vec::new(),
        }
    }
}

fn provider_label(provider: &str) -> &'static str {
    match provider {
        "raccoon" => "小浣熊",
        "loomy" => "Loomy",
        "doubao" => "豆包",
        _ => "外部平台",
    }
}

fn normalize_provider(provider: &str) -> Result<&'static str, String> {
    match provider.trim().to_ascii_lowercase().as_str() {
        "doubao" => Ok("doubao"),
        "raccoon" => Ok("raccoon"),
        "loomy" => Ok("loomy"),
        _ => Err("该平台暂不支持每日签到".to_string()),
    }
}

fn file_name(provider: &str) -> Result<&'static str, String> {
    match provider {
        "raccoon" => Ok("external_raccoon_checkin.json"),
        "loomy" => Ok("external_loomy_checkin.json"),
        _ => Err("该平台暂不支持每日签到".to_string()),
    }
}

fn file_path(provider: &str) -> Result<PathBuf, String> {
    Ok(store_dir().join(file_name(provider)?))
}

fn parse_hm(value: &str) -> Option<(u32, u32)> {
    let (hour, minute) = value.trim().split_once(':')?;
    let hour: u32 = hour.parse().ok()?;
    let minute: u32 = minute.parse().ok()?;
    (hour < 24 && minute < 60).then_some((hour, minute))
}

fn scheduled_today_ms(time: &str, now: i64) -> Option<i64> {
    let (hour, minute) = parse_hm(time)?;
    let date = cst::cst_date(now);
    let at = cst::cst_hm_ms(date, hour, minute)?;
    (at <= now).then_some(at)
}

fn next_fire_ms(time: &str, now: i64) -> Option<i64> {
    let (hour, minute) = parse_hm(time)?;
    let today = cst::cst_date(now);
    let mut at = cst::cst_hm_ms(today, hour, minute)?;
    if at <= now {
        let tomorrow = today.succ_opt()?;
        at = cst::cst_hm_ms(tomorrow, hour, minute)?;
    }
    Some(at)
}

fn store_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn lock_store() -> std::sync::MutexGuard<'static, ()> {
    store_lock()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn load_store(provider: &str) -> Result<Store, String> {
    let path = file_path(provider)?;
    if !path.exists() {
        return Ok(Store::default());
    }
    let label = provider_label(provider);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("读取{label}签到记录失败：{error}"))?;
    let mut store: Store =
        serde_json::from_str(&text).map_err(|error| format!("解析{label}签到记录失败：{error}"))?;
    if parse_hm(&store.scheduler_time).is_none() {
        store.scheduler_time = DEFAULT_SCHEDULE_TIME.to_string();
    }
    Ok(store)
}

fn save_store(provider: &str, store: &mut Store) -> Result<(), String> {
    if store.records.len() > RECORD_LIMIT {
        let overflow = store.records.len() - RECORD_LIMIT;
        store.records.drain(0..overflow);
    }
    let cutoff = cst::cst_date_str(now_ms() - 14 * 24 * 60 * 60 * 1000);
    store.attempts.retain(|_, attempt| attempt.day >= cutoff);
    ensure_private_dir(&store_dir()).map_err(|error| format!("创建签到数据目录失败：{error}"))?;
    let label = provider_label(provider);
    let text = serde_json::to_string_pretty(store)
        .map_err(|error| format!("序列化{label}签到记录失败：{error}"))?;
    atomic_write(&file_path(provider)?, &text)
        .map_err(|error| format!("保存{label}签到记录失败：{error}"))
}

fn record(store: &mut Store, account_id: &str, name: &str, attempt: &Attempt) {
    store.records.push(Record {
        account_id: account_id.to_string(),
        account_name: name.to_string(),
        at: attempt.at,
        day: attempt.day.clone(),
        source: attempt.source.clone(),
        status: attempt.status.clone(),
        message: attempt.message.clone(),
        reward: attempt.reward,
    });
}

fn update_attempt(
    provider: &str,
    account_id: &str,
    name: &str,
    mutate: impl FnOnce(&mut Attempt),
) -> Result<Attempt, String> {
    let _guard = lock_store();
    let mut store = load_store(provider)?;
    let today = cst::cst_date_str(now_ms());
    let mut attempt = store.attempts.remove(account_id).unwrap_or_default();
    if attempt.day != today {
        attempt = Attempt {
            day: today,
            ..Default::default()
        };
    }
    mutate(&mut attempt);
    store
        .attempts
        .insert(account_id.to_string(), attempt.clone());
    record(&mut store, account_id, name, &attempt);
    save_store(provider, &mut store)?;
    Ok(attempt)
}

fn attempt_json(account_id: &str, name: &str, attempt: &Attempt) -> Value {
    json!({
        "id": account_id,
        "name": name,
        "status": attempt.status,
        "at": attempt.at,
        "source": attempt.source,
        "claimedToday": attempt.claimed_today,
        "rechecks": attempt.rechecks,
        "reward": attempt.reward,
        "continuousDays": attempt.continuous_days,
        "message": attempt.message,
        "checkedInToday": attempt.checked_in(),
    })
}

// ---------------------------------------------------------------------------
// 统一分发入口（豆包 → 浏览器状态机；小浣熊 / Loomy → HTTP 领取）
// ---------------------------------------------------------------------------

/// 签到面板快照（所有已支持平台共用同一形状）。
pub fn snapshot(provider: &str) -> Result<Value, String> {
    let provider = normalize_provider(provider)?;
    if provider == "doubao" {
        return super::external_doubao_checkin::snapshot();
    }
    http_snapshot(provider)
}

/// 执行单账号签到。
pub async fn checkin(provider: &str, account_id: &str, source: &str) -> Result<Value, String> {
    let provider = normalize_provider(provider)?;
    if provider == "doubao" {
        return super::external_doubao_checkin::checkin(account_id, source).await;
    }
    http_checkin(provider, account_id, source).await
}

/// 保存排程（每个平台各自一份，互不影响）。
pub fn set_schedule(provider: &str, enabled: bool, time: Option<&str>) -> Result<Value, String> {
    let provider = normalize_provider(provider)?;
    if provider == "doubao" {
        return super::external_doubao_checkin::set_schedule(enabled, time);
    }
    let _guard = lock_store();
    let mut store = load_store(provider)?;
    let time = time.unwrap_or(&store.scheduler_time).trim().to_string();
    if parse_hm(&time).is_none() {
        return Err("签到时间格式应为 HH:MM（00:00–23:59）".into());
    }
    store.scheduler_enabled = enabled;
    store.scheduler_time = time;
    save_store(provider, &mut store)?;
    drop(_guard);
    http_snapshot(provider)
}

fn http_snapshot(provider: &str) -> Result<Value, String> {
    let store = load_store(provider)?;
    let now = now_ms();
    let today = cst::cst_date_str(now);
    let accounts = external_credits::gateway_accounts(provider)?;
    let rows = accounts
        .iter()
        .map(|account| {
            let attempt = store
                .attempts
                .get(&account.id)
                .filter(|attempt| attempt.day == today);
            json!({
                "id": account.id,
                "name": account.name,
                "enabled": account.enabled,
                "state": if account.state.is_empty() { "ready" } else { account.state.as_str() },
                "autoCheckin": account.auto_checkin,
                "checkedInToday": attempt.is_some_and(Attempt::checked_in),
                "attempt": attempt,
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "provider": provider,
        "today": today,
        "now": now,
        // HTTP 平台不需要本机浏览器；保持字段存在，前端可复用同一面板。
        "browser": { "available": true, "path": null },
        "scheduler": {
            "enabled": store.scheduler_enabled,
            "time": store.scheduler_time,
            "nextAt": if store.scheduler_enabled { next_fire_ms(&store.scheduler_time, now) } else { None },
            "lastRunAt": store.last_run_at,
        },
        "accounts": rows,
        "records": store.records.iter().rev().take(20).collect::<Vec<_>>(),
    }))
}

// ---------------------------------------------------------------------------
// 通用 HTTP 签到流程
// ---------------------------------------------------------------------------

struct ClaimOutcome {
    status: &'static str,
    message: String,
    reward: Option<i64>,
}

impl ClaimOutcome {
    fn auth(message: impl Into<String>) -> Self {
        Self {
            status: STATUS_AUTH,
            message: message.into(),
            reward: None,
        }
    }

    fn failed(message: impl Into<String>) -> Self {
        Self {
            status: STATUS_FAILED,
            message: message.into(),
            reward: None,
        }
    }

    fn error(message: impl Into<String>) -> Self {
        Self {
            status: STATUS_ERROR,
            message: message.into(),
            reward: None,
        }
    }

    fn checked_in(&self) -> bool {
        matches!(self.status, STATUS_CLAIMED | STATUS_DONE)
    }
}

fn http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("创建外部平台签到客户端失败：{error}"))
}

async fn http_checkin(provider: &str, account_id: &str, source: &str) -> Result<Value, String> {
    let label = provider_label(provider);
    let account = external_credits::gateway_accounts(provider)?
        .into_iter()
        .find(|account| account.id == account_id)
        .ok_or_else(|| format!("{label}账号不存在"))?;
    if !account.enabled {
        return Err("该账号已停用，启用后才能签到".into());
    }
    let today = cst::cst_date_str(now_ms());
    let existing = load_store(provider)?
        .attempts
        .get(account_id)
        .filter(|attempt| attempt.day == today)
        .cloned();
    if let Some(attempt) = &existing {
        if attempt.checked_in() {
            return Ok(attempt_json(account_id, &account.name, attempt));
        }
    }

    let client = http_client()?;
    let outcome = match provider {
        "raccoon" => raccoon_checkin(&client, &account).await,
        "loomy" => loomy_checkin(&client, &account).await,
        _ => ClaimOutcome::error("该平台暂不支持每日签到"),
    };

    let attempt = update_attempt(provider, account_id, &account.name, |attempt| {
        attempt.status = outcome.status.into();
        attempt.at = now_ms();
        attempt.source = source.into();
        attempt.claimed_today = outcome.checked_in();
        attempt.rechecks = 0;
        attempt.message = outcome.message.clone();
        attempt.reward = outcome.reward;
        attempt.continuous_days = None;
    })?;
    if attempt.status == STATUS_AUTH {
        let _ = external_credits::mark_account_failure(
            provider,
            account_id,
            "needs_login",
            Some(401),
            None,
            &attempt.message,
        );
    } else if attempt.checked_in() {
        let _ = external_credits::mark_account_success(provider, account_id);
        // 签到成功后立即刷新该账号的余额写回账号库，避免卡片上的「剩余积分 / 每日剩余」
        // 继续显示签到前的旧值（此前只写签到记录、不更新余额字段）。
        if let Err(error) = external_credits::refresh_account_balance(provider, account_id).await {
            super::runtime_log::warn(
                "external-checkin",
                format!("签到后刷新 {provider} 账号余额失败（不影响签到结果）：{error}"),
            );
        }
    }
    Ok(attempt_json(account_id, &account.name, &attempt))
}

/// 一轮 HTTP 平台调度：到点的自动签到（每个账号每天只自动尝试一次）。
pub async fn tick(provider: &str) -> Result<(), String> {
    let provider = normalize_provider(provider)?;
    if provider == "doubao" {
        return Ok(());
    }
    let _guard = tick_lock().try_lock();
    let Ok(_guard) = _guard else {
        return Ok(());
    };
    let accounts = external_credits::gateway_accounts(provider)?;
    if accounts.is_empty() {
        return Ok(());
    }
    let store = load_store(provider)?;
    let now = now_ms();
    let today = cst::cst_date_str(now);
    let due = store.scheduler_enabled && scheduled_today_ms(&store.scheduler_time, now).is_some();
    for account in accounts {
        if !account.enabled {
            continue;
        }
        let attempt = store
            .attempts
            .get(&account.id)
            .filter(|attempt| attempt.day == today);
        if account.auto_checkin && due && attempt.is_none() {
            let _ = http_checkin(provider, &account.id, "schedule").await;
        }
    }
    {
        let _guard = lock_store();
        let mut store = load_store(provider)?;
        store.last_run_at = Some(now);
        save_store(provider, &mut store)?;
    }
    Ok(())
}

fn tick_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

// ---------------------------------------------------------------------------
// 小浣熊（商汤）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct RaccoonClaim {
    enabled: bool,
    claimed: bool,
    points: i64,
}

fn parse_raccoon_claim(body: &Value) -> Option<RaccoonClaim> {
    let data = body
        .get("data")
        .filter(|value| value.is_object())
        .unwrap_or(body);
    let raw = data.get("daily_point_claim")?;
    if !raw.is_object() {
        return None;
    }
    let enabled = raw.get("enabled") != Some(&Value::Bool(false));
    let status = raw
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let points = as_i64_value(raw.get("points")).unwrap_or(0);
    Some(RaccoonClaim {
        enabled,
        claimed: enabled && status == "claimed",
        points,
    })
}

fn as_f64_value(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn as_i64_value(value: Option<&Value>) -> Option<i64> {
    value
        .and_then(as_f64_value)
        .filter(|value| value.is_finite())
        .map(|value| value.round() as i64)
}

fn value_code(body: &Value) -> String {
    match body.get("code") {
        Some(Value::Number(number)) => number
            .as_i64()
            .map(|value| value.to_string())
            .or_else(|| number.as_f64().map(|value| value.to_string()))
            .unwrap_or_default(),
        Some(Value::String(text)) => text.trim().to_string(),
        _ => String::new(),
    }
}

fn api_message(body: &Value) -> String {
    body.get("message")
        .or_else(|| body.get("msg"))
        .or_else(|| body.get("detail"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or("")
        .to_string()
}

fn raccoon_token_from_credential(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return String::new();
    }
    let trimmed = raw
        .split_once(':')
        .filter(|(name, _)| name.trim().eq_ignore_ascii_case("cookie"))
        .map(|(_, value)| value.trim())
        .unwrap_or(raw);
    if trimmed.contains('=') {
        for part in trimmed.split(';') {
            let Some((key, value)) = part.trim().split_once('=') else {
                continue;
            };
            let key = key.trim();
            if key.eq_ignore_ascii_case("xhx_token")
                || key.to_ascii_lowercase().ends_with("raccoon_token")
            {
                let value = value.trim();
                if !value.is_empty() {
                    return value.to_string();
                }
            }
        }
    }
    raw.strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
        .unwrap_or(raw)
        .trim()
        .to_string()
}

fn raccoon_device_id(account_id: &str) -> String {
    let digest = Sha256::digest(format!("buddy-switch:raccoon-device:{account_id}").as_bytes());
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

struct RaccoonReply {
    status: Option<StatusCode>,
    body: Option<Value>,
    network_error: Option<String>,
}

impl RaccoonReply {
    fn unauthorized(&self) -> bool {
        if matches!(
            self.status,
            Some(StatusCode::UNAUTHORIZED) | Some(StatusCode::FORBIDDEN)
        ) {
            return true;
        }
        if let Some(body) = &self.body {
            let code = value_code(body);
            if code == "200001" || code == "200003" {
                return true;
            }
            if api_message(body)
                .to_ascii_lowercase()
                .contains("authorization")
            {
                return true;
            }
        }
        false
    }

    fn ok_envelope(&self) -> bool {
        self.network_error.is_none()
            && self.status.is_some_and(|status| status.is_success())
            && self.body.as_ref().is_some_and(|body| {
                let code = value_code(body);
                code == "0" || code == "200"
            })
    }

    fn message(&self) -> String {
        let from_body = self.body.as_ref().map(api_message).unwrap_or_default();
        if !from_body.is_empty() {
            return from_body;
        }
        if let Some(error) = &self.network_error {
            return error.clone();
        }
        self.status
            .map(|status| format!("HTTP {}", status.as_u16()))
            .unwrap_or_else(|| "未知错误".to_string())
    }
}

async fn raccoon_request(
    client: &Client,
    method: Method,
    url: &str,
    token: &str,
    device_id: &str,
    platform: &str,
    body: Option<Value>,
) -> RaccoonReply {
    let mut headers = HeaderMap::new();
    let pairs = [
        (header::ACCEPT.as_str(), "application/json"),
        ("accept-language", "zh-CN,zh;q=0.9"),
        (header::ORIGIN.as_str(), RACCOON_HOST),
        (
            header::REFERER.as_str(),
            "https://xiaohuanxiong.com/work/home",
        ),
        (header::USER_AGENT.as_str(), BROWSER_UA),
        ("x-client-platform", platform),
        ("x-client-version", RACCOON_CLIENT_VERSION),
        ("x-client-device-id", device_id),
        ("x-raccoon-language", "zh"),
    ];
    for (name, value) in pairs {
        if let Ok(value) = HeaderValue::from_str(value) {
            headers.insert(name, value);
        }
    }
    if let Ok(value) = HeaderValue::from_str(&format!("Bearer {token}")) {
        headers.insert(header::AUTHORIZATION, value);
    }
    if let Ok(value) = HeaderValue::from_str(&format!("xhx_token={token}")) {
        headers.insert(header::COOKIE, value);
    }
    let mut request = client.request(method, url).headers(headers);
    if let Some(body) = body {
        request = request.json(&body);
    }
    match request.send().await {
        Ok(response) => {
            let status = response.status();
            let text = match response.text().await {
                Ok(text) => text,
                Err(error) => {
                    return RaccoonReply {
                        status: Some(status),
                        body: None,
                        network_error: Some(error.to_string()),
                    };
                }
            };
            let body = serde_json::from_str::<Value>(&text).ok();
            RaccoonReply {
                status: Some(status),
                body,
                network_error: None,
            }
        }
        Err(error) => RaccoonReply {
            status: None,
            body: None,
            network_error: Some(error.to_string()),
        },
    }
}

async fn raccoon_claim_once(client: &Client, token: &str, device_id: &str) -> ClaimOutcome {
    let setting = raccoon_request(
        client,
        Method::GET,
        RACCOON_SETTING_URL,
        token,
        device_id,
        "web",
        None,
    )
    .await;
    if setting.unauthorized() {
        return ClaimOutcome::auth("小浣熊登录态已失效，请重新添加 xhx_token 或 Cookie");
    }
    let mut claim: Option<RaccoonClaim> = None;
    if setting.ok_envelope() {
        if let Some(body) = &setting.body {
            claim = parse_raccoon_claim(body);
        }
        if let Some(claim) = &claim {
            if !claim.enabled {
                return ClaimOutcome {
                    status: STATUS_INELIGIBLE,
                    message: "该账号暂无每日积分领取资格".to_string(),
                    reward: None,
                };
            }
            if claim.claimed {
                let reward = (claim.points > 0).then_some(claim.points);
                return ClaimOutcome {
                    status: STATUS_DONE,
                    message: match reward {
                        Some(points) => format!("今日已领取每日积分（+{points} 积分）"),
                        None => "今日已领取每日积分".to_string(),
                    },
                    reward,
                };
            }
        }
    }

    // 登录心跳：顺手把当日额度有效期延长到 7 天，失败不阻断领取。
    let _ = raccoon_request(
        client,
        Method::POST,
        RACCOON_HEARTBEAT_URL,
        token,
        device_id,
        "web",
        Some(json!({})),
    )
    .await;

    let grant = raccoon_request(
        client,
        Method::POST,
        RACCOON_GRANT_URL,
        token,
        device_id,
        RACCOON_DESKTOP_PLATFORM,
        Some(json!({})),
    )
    .await;
    if grant.unauthorized() {
        return ClaimOutcome::auth("小浣熊登录态已失效，请重新添加 xhx_token 或 Cookie");
    }
    if let Some(error) = &grant.network_error {
        return ClaimOutcome::error(format!("小浣熊接口请求失败：{error}"));
    }
    if !grant.ok_envelope() {
        let message = grant.message();
        return ClaimOutcome::failed(format!("小浣熊每日积分领取失败：{message}"));
    }
    let data = grant
        .body
        .as_ref()
        .and_then(|body| body.get("data"))
        .filter(|value| value.is_object());
    let Some(data) = data else {
        return ClaimOutcome::failed("小浣熊签到响应缺少 data 字段");
    };
    let granted = data.get("granted").and_then(Value::as_bool);
    let claim_points = claim.as_ref().map(|claim| claim.points).unwrap_or(0);
    let popup_points = data
        .get("popup")
        .and_then(|popup| as_i64_value(popup.get("points")))
        .or_else(|| as_i64_value(data.get("points")))
        .unwrap_or(0);
    let points = if popup_points > 0 {
        popup_points
    } else {
        claim_points
    };
    match granted {
        Some(true) => ClaimOutcome {
            status: STATUS_CLAIMED,
            message: if points > 0 {
                format!("签到成功，获得 {points} 积分")
            } else {
                "签到成功".to_string()
            },
            reward: (points > 0).then_some(points),
        },
        Some(false) => ClaimOutcome {
            status: STATUS_DONE,
            message: match claim_points {
                0 => "今日已领取每日积分".to_string(),
                points => format!("今日已领取每日积分（+{points} 积分）"),
            },
            reward: (claim_points > 0).then_some(claim_points),
        },
        None => ClaimOutcome::failed("小浣熊签到响应缺少 granted 字段"),
    }
}

async fn refresh_raccoon_token(
    client: &Client,
    refresh_token: &str,
) -> Result<(String, String), String> {
    let response = client
        .post(RACCOON_REFRESH_URL)
        .header(header::CONTENT_TYPE, "application/json")
        .json(&json!({ "refresh_token": refresh_token }))
        .send()
        .await
        .map_err(|error| format!("请求失败：{error}"))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| format!("读取响应失败：{error}"))?;
    let payload: Value =
        serde_json::from_str(&text).map_err(|_| format!("HTTP {}", status.as_u16()))?;
    let data = payload.get("data").unwrap_or(&payload);
    let access = data
        .get("access_token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if !status.is_success() || access.is_empty() {
        let message = api_message(&payload);
        return Err(if message.is_empty() {
            format!("响应缺少 access_token（HTTP {}）", status.as_u16())
        } else {
            message
        });
    }
    let next_refresh = data
        .get("refresh_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(refresh_token)
        .to_string();
    Ok((access, next_refresh))
}

async fn raccoon_checkin(
    client: &Client,
    account: &external_credits::GatewayAccount,
) -> ClaimOutcome {
    let mut token = raccoon_token_from_credential(&account.credential);
    let refresh = account.refresh_credential.trim().to_string();
    if token.is_empty() {
        return ClaimOutcome::auth("小浣熊缺少登录凭据，请重新添加 xhx_token 或 Cookie");
    }
    let device_id = raccoon_device_id(&account.id);
    let outcome = raccoon_claim_once(client, &token, &device_id).await;
    if outcome.status != STATUS_AUTH || refresh.is_empty() {
        return outcome;
    }
    match refresh_raccoon_token(client, &refresh).await {
        Ok((access, next_refresh)) => {
            let _ = external_credits::update_account_credentials(
                "raccoon",
                &account.id,
                &access,
                Some(&next_refresh),
            );
            token = access;
            raccoon_claim_once(client, &token, &device_id).await
        }
        Err(error) => ClaimOutcome::auth(format!(
            "小浣熊登录已失效，且换取新凭据失败（{error}），请重新添加 xhx_token 或 Cookie"
        )),
    }
}

// ---------------------------------------------------------------------------
// Loomy（讯飞）
// ---------------------------------------------------------------------------

fn format_points(value: f64) -> String {
    if (value.fract()).abs() < 1e-9 {
        format!("{}", value.round() as i64)
    } else {
        format!("{value:.2}")
    }
}

fn parse_loomy_outcome(body: &Value) -> ClaimOutcome {
    let code = value_code(body);
    if matches!(code.as_str(), "020002" | "100002") {
        return ClaimOutcome::auth("Loomy 登录态已失效，请重新添加 session");
    }
    if !matches!(code.as_str(), "000000" | "0") {
        let message = api_message(body);
        return ClaimOutcome::failed(if message.is_empty() {
            format!("Loomy 接口返回异常（code {code}）")
        } else {
            format!("Loomy 签到失败：{message}")
        });
    }
    let data = body
        .pointer("/data/data")
        .filter(|value| value.is_object())
        .or_else(|| body.get("data").filter(|value| value.is_object()))
        .unwrap_or(body);
    let already = data.get("alreadyProcessed").and_then(Value::as_bool);
    let quota = data.get("dailyQuota").and_then(as_f64_value);
    let consumed = data.get("dailyConsumed").and_then(as_f64_value);
    let daily_balance = data.get("dailyBalance").and_then(as_f64_value);
    // 剩余积分口径：优先取上游 total 字段 `currentBalance`（永久 + 每日），
    // 兼容未返回该字段的旧响应回落 `balance` / `dailyBalance`。
    // 之前只取 `dailyBalance`，有永久积分的账号签到后「剩余积分」会少算全部永久积分。
    let balance = data
        .get("currentBalance")
        .and_then(as_f64_value)
        .or_else(|| data.get("balance").and_then(as_f64_value))
        .or(daily_balance);
    if already.is_none() && quota.is_none() && consumed.is_none() && daily_balance.is_none() {
        return ClaimOutcome::failed("Loomy 签到响应缺少每日额度字段");
    }
    // 明细后缀：明确区分「总可用剩余」与「每日免费额度剩余」，不再混为一谈。
    let quota_detail = match (daily_balance, quota) {
        (Some(daily), Some(quota)) => {
            format!(
                "，含每日额度剩余 {} / {} 积分",
                format_points(daily),
                format_points(quota)
            )
        }
        (Some(daily), None) => format!("，含每日额度剩余 {} 积分", format_points(daily)),
        _ => String::new(),
    };
    if already == Some(true) {
        let message = match balance {
            Some(balance) => {
                format!(
                    "今日已刷新，剩余 {} 积分{quota_detail}",
                    format_points(balance)
                )
            }
            None => format!("今日已刷新{quota_detail}"),
        };
        return ClaimOutcome {
            status: STATUS_DONE,
            message,
            reward: None,
        };
    }
    let gain = match (quota, consumed) {
        (Some(quota), Some(consumed)) => Some((quota - consumed).max(0.0).round() as i64),
        _ => None,
    };
    let reward = gain.filter(|points| *points > 0);
    ClaimOutcome {
        status: STATUS_CLAIMED,
        message: match (reward, balance) {
            (Some(points), Some(balance)) => format!(
                "签到成功，获得 {points} 积分（剩余 {} 积分{quota_detail}）",
                format_points(balance)
            ),
            (Some(points), None) => format!("签到成功，获得 {points} 积分"),
            (None, Some(balance)) => {
                format!(
                    "签到成功（剩余 {} 积分{quota_detail}）",
                    format_points(balance)
                )
            }
            (None, None) => "签到成功".to_string(),
        },
        reward,
    }
}

async fn loomy_checkin(
    client: &Client,
    account: &external_credits::GatewayAccount,
) -> ClaimOutcome {
    let credential = account.credential.trim();
    if credential.is_empty() {
        return ClaimOutcome::auth("Loomy 缺少登录凭据，请重新添加 session");
    }
    let response = match client
        .post(LOOMY_FIRST_LOGIN_URL)
        .header(header::ACCEPT, "application/json")
        .header("token", credential)
        .header(header::AUTHORIZATION, format!("Bearer {credential}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body("{}")
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => return ClaimOutcome::error(format!("Loomy 接口请求失败：{error}")),
    };
    let status = response.status();
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return ClaimOutcome::auth("Loomy 登录态已失效，请重新添加 session");
    }
    let text = match response.text().await {
        Ok(text) => text,
        Err(error) => return ClaimOutcome::error(format!("读取 Loomy 响应失败：{error}")),
    };
    let body: Value = match serde_json::from_str(&text) {
        Ok(body) => body,
        Err(_) => {
            return ClaimOutcome::failed(format!(
                "Loomy 签到响应不是 JSON（HTTP {}）",
                status.as_u16()
            ))
        }
    };
    if !status.is_success() {
        let message = api_message(&body);
        if !message.is_empty() {
            return ClaimOutcome::failed(format!("Loomy 签到失败：{message}"));
        }
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return ClaimOutcome::auth("Loomy 登录态已失效，请重新添加 session");
        }
    }
    parse_loomy_outcome(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raccoon_claim_parses_enabled_and_points() {
        let claimed = parse_raccoon_claim(&json!({
            "code": 0,
            "data": { "daily_point_claim": { "enabled": true, "status": "claimed", "points": 300 } }
        }))
        .unwrap();
        assert!(claimed.enabled);
        assert!(claimed.claimed);
        assert_eq!(claimed.points, 300);

        let pending = parse_raccoon_claim(&json!({
            "code": 0,
            "data": { "daily_point_claim": { "status": "pending", "points": "300" } }
        }))
        .unwrap();
        assert!(!pending.claimed);
        assert_eq!(pending.points, 300);

        let disabled = parse_raccoon_claim(&json!({
            "data": { "daily_point_claim": { "enabled": false, "status": "claimed" } }
        }))
        .unwrap();
        assert!(!disabled.enabled);
        assert!(!disabled.claimed);
    }

    #[test]
    fn raccoon_token_accepts_cookie_and_bearer() {
        assert_eq!(
            raccoon_token_from_credential("Cookie: foo=1; xhx_token=abc; raccoon_refresh_token=r"),
            "abc"
        );
        assert_eq!(
            raccoon_token_from_credential("legacy_raccoon_token=old"),
            "old"
        );
        assert_eq!(
            raccoon_token_from_credential("Bearer raw-token"),
            "raw-token"
        );
        assert_eq!(raccoon_token_from_credential("plain"), "plain");
    }

    #[test]
    fn raccoon_device_id_is_stable_uuid_shape() {
        let first = raccoon_device_id("acc-1");
        let second = raccoon_device_id("acc-1");
        assert_eq!(first, second);
        assert_eq!(first.len(), 36);
        assert_eq!(first.as_bytes()[8], b'-');
        assert_ne!(first, raccoon_device_id("acc-2"));
    }

    #[test]
    fn loomy_outcome_distinguishes_first_and_repeat_refresh() {
        let claimed = parse_loomy_outcome(&json!({
            "code": "000000",
            "data": { "data": { "alreadyProcessed": false, "dailyQuota": 100, "dailyConsumed": 0, "dailyBalance": 100, "currentBalance": 100 } }
        }));
        assert_eq!(claimed.status, STATUS_CLAIMED);
        assert_eq!(claimed.reward, Some(100));
        assert!(claimed.message.contains("100"));

        let repeated = parse_loomy_outcome(&json!({
            "code": "000000",
            "data": { "alreadyProcessed": true, "dailyQuota": 100, "dailyConsumed": 40, "dailyBalance": 60, "currentBalance": 60 }
        }));
        assert_eq!(repeated.status, STATUS_DONE);
        assert_eq!(repeated.reward, None);
        assert!(repeated.message.contains("60"));
    }

    /// 回归：账号有永久积分时，「剩余积分」必须显示总余额 currentBalance（永久+每日），
    /// 而不是只显示每日免费额度 dailyBalance，并单独标注每日额度明细。
    #[test]
    fn loomy_outcome_prefers_current_balance_over_daily_quota() {
        // 取自 2026-12-28 实测上游真实返回结构
        let body = json!({
            "code": "000000",
            "data": {
                "alreadyProcessed": true,
                "currentBalance": 10542,
                "permanentBalance": 5542,
                "dailyBalance": 5000,
                "dailyQuota": 5000,
                "dailyConsumed": 0
            }
        });
        let outcome = parse_loomy_outcome(&body);
        assert_eq!(outcome.status, STATUS_DONE);
        assert!(
            outcome.message.contains("剩余 10542 积分"),
            "应显示总可用余额: {}",
            outcome.message
        );
        assert!(
            outcome.message.contains("每日额度剩余 5000 / 5000 积分"),
            "应单独标注每日额度: {}",
            outcome.message
        );

        // 首次领取：奖励仍是每日额度增量，但剩余显示总余额
        let mut first_body = body.clone();
        first_body["data"]["alreadyProcessed"] = json!(false);
        first_body["data"]["dailyQuota"] = json!(2000);
        first_body["data"]["dailyBalance"] = json!(2000);
        first_body["data"]["currentBalance"] = json!(6621);
        let first = parse_loomy_outcome(&first_body);
        assert_eq!(first.reward, Some(2000));
        assert!(
            first.message.contains("剩余 6621 积分"),
            "首次领取也要显示总余额: {}",
            first.message
        );

        // 兼容旧响应（无 currentBalance）：回落 dailyBalance，不报错
        let legacy = parse_loomy_outcome(&json!({
            "code": "000000",
            "data": { "alreadyProcessed": true, "dailyQuota": 5000, "dailyConsumed": 0, "dailyBalance": 5000 }
        }));
        assert!(legacy.message.contains("剩余 5000 积分"));
    }

    #[test]
    fn loomy_outcome_marks_auth_codes() {
        let auth = parse_loomy_outcome(&json!({ "code": "020002", "message": "token expired" }));
        assert_eq!(auth.status, STATUS_AUTH);

        let failed = parse_loomy_outcome(&json!({ "code": "999999", "message": "busy" }));
        assert_eq!(failed.status, STATUS_FAILED);
        assert!(failed.message.contains("busy"));
    }

    #[test]
    fn schedule_time_validation_matches_doubao() {
        assert_eq!(parse_hm("09:30"), Some((9, 30)));
        assert_eq!(parse_hm("24:00"), None);
        assert_eq!(parse_hm("9:30"), Some((9, 30)));
        assert_eq!(parse_hm("0930"), None);
    }
}
