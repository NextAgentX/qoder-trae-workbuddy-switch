//! 小浣熊 / Loomy 每日积分签到（纯 HTTP，无需浏览器）。
//!
//! - **小浣熊**：两步领取——先 `GET /api/web/office/v3/setting_info` 激活当日
//!   Web 会话并读取 `daily_point_claim`，再 `POST /api/web/desktop/v1/login/points/grant`
//!   领取当日积分；`data.granted=true` 表示本次领到，`false` 表示今日已领过（幂等）。
//!   接口与头字段对齐 `AIcivilization/dsh-checkin-all` 的 `xiaohuanxiong.js`。
//! - **Loomy**：签到为官方「每日积分签到」（客户端首页「立即领取」按钮），
//!   状态读取 `GET https://loomy.xunfei.cn/api/workspace/auth/points-summary`，
//!   领取调用 `POST https://loomy.xunfei.cn/api/workspace/points/daily-check-in`
//!   （请求体 `{"businessDate":"YYYY-MM-DD"}`）。注意：模型网关下的 `points/first-login`
//!   是首登/基础额度刷新接口，**不是**每日签到，绝不可混用。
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
const DEFAULT_JITTER_MAX_MINUTES: u32 = 30;
const MAX_JITTER_MAX_MINUTES: u32 = 240;
fn default_jitter_max_minutes() -> u32 {
    DEFAULT_JITTER_MAX_MINUTES
}

const RACCOON_HOST: &str = "https://xiaohuanxiong.com";
const RACCOON_SETTING_URL: &str = "https://xiaohuanxiong.com/api/web/office/v3/setting_info";
const RACCOON_HEARTBEAT_URL: &str =
    "https://xiaohuanxiong.com/api/web/auth/v1/devices_current_heartbeat";
const RACCOON_GRANT_URL: &str = "https://xiaohuanxiong.com/api/web/desktop/v1/login/points/grant";
const RACCOON_REFRESH_URL: &str = "https://xiaohuanxiong.com/api/web/auth/v1/refresh";
const RACCOON_CLIENT_VERSION: &str = "v1.3.3";
const RACCOON_DESKTOP_PLATFORM: &str = "desktop-windows";

const LOOMY_SUMMARY_URL: &str = "https://loomy.xunfei.cn/api/workspace/auth/points-summary";
const LOOMY_DAILY_CHECKIN_URL: &str = "https://loomy.xunfei.cn/api/workspace/points/daily-check-in";
/// 官方防风控：两次实际发起 Loomy 领取之间至少间隔 6 分钟。
/// 测试可通过设置环境变量 `BUDDY_SWITCH_LOOMY_GAP_MS` 缩短（生产不设）。
const LOOMY_DEFAULT_GAP_MS: i64 = 6 * 60 * 1000;
/// 两次状态对账请求之间的最小间隔，避免 tick 高频请求官方接口。
const LOOMY_RECONCILE_INTERVAL_MS: i64 = 60_000;
/// 排队错峰状态复用前端已识别的 `pending` 值。
const STATUS_QUEUED: &str = "pending";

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
    /// Loomy 定时签到的随机延迟上限（分钟）：到固定时间点抽 [0, jitter_max_minutes]。
    #[serde(default = "default_jitter_max_minutes")]
    jitter_max_minutes: u32,
    last_run_at: Option<i64>,
    attempts: BTreeMap<String, Attempt>,
    records: Vec<Record>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            scheduler_enabled: false,
            scheduler_time: DEFAULT_SCHEDULE_TIME.to_string(),
            jitter_max_minutes: default_jitter_max_minutes(),
            last_run_at: None,
            attempts: BTreeMap::new(),
            records: Vec::new(),
        }
    }
}

fn rand_range_inclusive(min: u32, max: u32) -> u32 {
    use rand_core::RngCore as _;
    if max <= min {
        return min;
    }
    let span = max - min + 1;
    min + (rand_core::OsRng.next_u32() % span)
}

/// Fisher-Yates 洗牌（仅用于每日 Loomy 账号随机执行顺序）。
fn shuffled_strings(mut items: Vec<String>) -> Vec<String> {
    use rand_core::RngCore as _;
    for i in (1..items.len()).rev() {
        let j = (rand_core::OsRng.next_u32() as usize) % (i + 1);
        items.swap(i, j);
    }
    items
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
pub fn set_schedule(
    provider: &str,
    enabled: bool,
    time: Option<&str>,
    jitter_max_minutes: Option<u32>,
) -> Result<Value, String> {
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
    if let Some(jm) = jitter_max_minutes {
        if jm > MAX_JITTER_MAX_MINUTES {
            return Err(format!(
                "随机延迟上限不能超过 {MAX_JITTER_MAX_MINUTES} 分钟"
            ));
        }
        store.jitter_max_minutes = jm;
    }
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
            "jitterMaxMinutes": store.jitter_max_minutes,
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

#[derive(Debug, Clone)]
struct LoomyQueuedItem {
    account_id: String,
    name: String,
    source: String,
    due_at_ms: i64,
}

#[derive(Default, Debug, Clone)]
struct DailyTriggerPlan {
    day: String,
    base_at_ms: i64,
    trigger_at_ms: i64,
    fired: bool,
}

#[derive(Default)]
struct LoomyQueueState {
    daily_trigger: Option<DailyTriggerPlan>,
    /// 上次实际向官方发起领取的时刻（只有真正 POST 领取才推进它）。
    last_claim_started_ms: i64,
    last_reconcile_ms: i64,
    queue: Vec<LoomyQueuedItem>,
    worker_running: bool,
}

/// 生成一次随机错峰间隔：6 分钟基础间隔 + 0~3 分钟随机抖动（即 6~9 分钟随机，保底 6 分钟）。
fn sample_loomy_gap_ms() -> i64 {
    let base = if std::env::var("BUDDY_SWITCH_LOOMY_GAP_MS").is_ok() {
        loomy_gap_ms()
    } else {
        6 * 60 * 1000
    };
    base.saturating_add((rand_range_inclusive(0, 180) as i64) * 1000)
}

/// 错峰排程纯函数：给定本次随机间隔 `gap_ms`，计算下一个槽位的执行时刻。
fn next_loomy_due_ms(last_claim_ms: i64, queue_max_due_ms: i64, now_ms: i64, gap_ms: i64) -> i64 {
    if queue_max_due_ms > 0 {
        queue_max_due_ms.saturating_add(gap_ms).max(now_ms)
    } else {
        last_claim_ms.saturating_add(gap_ms).max(now_ms)
    }
}

fn loomy_gap_ms() -> i64 {
    std::env::var("BUDDY_SWITCH_LOOMY_GAP_MS")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|v| *v >= 0)
        .unwrap_or(LOOMY_DEFAULT_GAP_MS)
}

fn loomy_queue_state() -> &'static std::sync::Mutex<LoomyQueueState> {
    static STATE: OnceLock<std::sync::Mutex<LoomyQueueState>> = OnceLock::new();
    STATE.get_or_init(|| std::sync::Mutex::new(LoomyQueueState::default()))
}

fn lock_loomy_queue() -> std::sync::MutexGuard<'static, LoomyQueueState> {
    loomy_queue_state()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn spawn_loomy_worker() {
    tokio::spawn(async move {
        loop {
            let wait_ms = {
                let state = lock_loomy_queue();
                match state.queue.first() {
                    Some(first) => (first.due_at_ms - now_ms()).max(0) as u64,
                    None => 0,
                }
            };
            if wait_ms > 0 {
                tokio::time::sleep(Duration::from_millis(wait_ms.min(5_000))).await;
                continue;
            }
            let item = {
                let mut state = lock_loomy_queue();
                if state.queue.is_empty() {
                    state.worker_running = false;
                    None
                } else {
                    Some(state.queue.remove(0))
                }
            };
            let Some(item) = item else { break };
            let result = run_loomy_claim_direct(&item.account_id, &item.name, &item.source).await;
            if let Ok(value) = &result {
                if value.get("status").and_then(Value::as_str) == Some("queued") {
                    // 极端情况下再次被判定需排队，重新放回队列。
                    if let Some(due) = value.get("nextDueAtMs").and_then(Value::as_i64) {
                        let mut st = lock_loomy_queue();
                        st.queue.push(LoomyQueuedItem {
                            account_id: item.account_id.clone(),
                            name: item.name.clone(),
                            source: item.source.clone(),
                            due_at_ms: due,
                        });
                        st.queue.sort_by_key(|i| i.due_at_ms);
                    }
                }
            }
        }
    });
}

fn format_hm_ms(ms: i64) -> String {
    cst::cst_datetime(ms).format("%H:%M").to_string()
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

    // Loomy 走独立错峰与官方状态核验逻辑。
    if provider == "loomy" {
        return loomy_checkin_scheduled(&account, source).await;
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
    persist_loomy_like_attempt_status(provider, account_id, &attempt).await;
    Ok(attempt_json(account_id, &account.name, &attempt))
}

async fn persist_loomy_like_attempt_status(provider: &str, account_id: &str, attempt: &Attempt) {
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
        if let Err(error) = external_credits::refresh_account_balance(provider, account_id).await {
            super::runtime_log::warn(
                "external-checkin",
                format!("签到后刷新 {provider} 账号余额失败（不影响签到结果）：{error}"),
            );
        }
    }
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
    if provider == "loomy" {
        reconcile_loomy_statuses(false).await;
    }
    if provider == "loomy" {
        // 纯内存每日触发计划（不落盘）：到达设定固定时间 T 的那一刻，抽一次随机分钟 Δ ∈ [0, jitter_max_minutes]，
        // 在 T + Δ 才真正执行签到；随机抽取结果只在内存中保留，重启后不补跑旧计划（可手动点签到补领）。
        let trigger_ready = evaluate_loomy_daily_trigger(
            store.scheduler_enabled,
            &store.scheduler_time,
            store.jitter_max_minutes,
            &today,
            now,
        );
        if trigger_ready {
            // 当天参与自动签到的候选池做一次随机排序（洗牌后逐个错峰入队）。
            let mut candidates: Vec<String> = accounts
                .iter()
                .filter(|a| a.enabled && a.auto_checkin)
                .map(|a| a.id.clone())
                .collect();
            candidates = shuffled_strings(candidates);
            let by_id: std::collections::HashMap<&str, &external_credits::GatewayAccount> =
                accounts.iter().map(|a| (a.id.as_str(), a)).collect();
            for acc_id in candidates {
                if let Some(acc) = by_id.get(acc_id.as_str()) {
                    let already_done = store
                        .attempts
                        .get(&acc.id)
                        .filter(|attempt| attempt.day == today)
                        .is_some_and(Attempt::checked_in);
                    if !already_done {
                        let _ = loomy_checkin_scheduled(acc, "schedule").await;
                    }
                }
            }
        }
    } else {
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
    }
    {
        let _guard = lock_store();
        let mut store = load_store(provider)?;
        store.last_run_at = Some(now);
        save_store(provider, &mut store)?;
    }
    Ok(())
}

/// 计算「固定时间点 + 随机偏移分钟」后的触发时刻。
fn compute_loomy_trigger_at(
    scheduler_time: &str,
    jitter_max_minutes: u32,
    offset_minutes: u32,
    today: &str,
) -> Option<i64> {
    let (hour, minute) = parse_hm(scheduler_time)?;
    let day = chrono::NaiveDate::parse_from_str(today, "%Y-%m-%d").ok()?;
    let base = cst::cst_hm_ms(day, hour, minute)?;
    Some(base.saturating_add((offset_minutes.min(jitter_max_minutes) as i64) * 60_000))
}

/// 评估今天的内存触发计划：只在 `now` 首次跨过设定时间 T 时抽取随机偏移并记住执行时刻；
/// 若服务启动时今日 T 早已过去（未在内存中抽过签），不补跑（由用户手动签到补领）。
fn evaluate_loomy_daily_trigger(
    enabled: bool,
    scheduler_time: &str,
    jitter_max_minutes: u32,
    today: &str,
    now: i64,
) -> bool {
    let mut state = lock_loomy_queue();
    let base_at = match compute_loomy_trigger_at(scheduler_time, jitter_max_minutes, 0, today) {
        Some(v) => v,
        None => return false,
    };

    let need_new_plan = match &state.daily_trigger {
        Some(plan) if plan.day == today && plan.base_at_ms == base_at => false,
        _ => true,
    };
    if need_new_plan {
        if !enabled {
            state.daily_trigger = None;
            return false;
        }
        if now > base_at.saturating_add(2 * 60 * 1000) {
            state.daily_trigger = Some(DailyTriggerPlan {
                day: today.to_string(),
                base_at_ms: base_at,
                trigger_at_ms: now,
                fired: true,
            });
            return false;
        }
        let offset = if jitter_max_minutes == 0 {
            0
        } else {
            rand_range_inclusive(0, jitter_max_minutes)
        };
        let trigger_at = base_at.saturating_add((offset as i64) * 60_000);
        super::runtime_log::info(
            "external-checkin",
            format!(
                "Loomy 定时签到随机延迟：固定时间 {scheduler_time}，本次随机偏移 {offset} 分钟，预计 {} 开始",
                format_hm_ms(trigger_at)
            ),
        );
        state.daily_trigger = Some(DailyTriggerPlan {
            day: today.to_string(),
            base_at_ms: base_at,
            trigger_at_ms: trigger_at,
            fired: false,
        });
    }

    if !enabled {
        return false;
    }
    if let Some(plan) = state.daily_trigger.as_mut() {
        if !plan.fired && now >= plan.trigger_at_ms {
            plan.fired = true;
            return true;
        }
    }
    false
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

/// 官方 `points-summary` 解析结果（Loomy 客户端左下角「永久 / 今日签到剩余」同源）。
#[derive(Debug, Clone)]
struct LoomySummary {
    permanent: f64,
    daily: f64,
    checkin_status: String,
    business_date: String,
}

fn parse_loomy_summary_body(
    body: &Value,
    http_status: StatusCode,
) -> Result<LoomySummary, ClaimOutcome> {
    if matches!(
        http_status,
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
    ) {
        return Err(ClaimOutcome::auth("Loomy 登录态已失效，请重新添加 session"));
    }
    if body.get("code").and_then(Value::as_str) == Some("020002")
        || body.get("code").and_then(Value::as_str) == Some("100002")
    {
        return Err(ClaimOutcome::auth("Loomy 登录态已失效，请重新添加 session"));
    }
    if body.get("success").and_then(Value::as_bool) != Some(true) {
        let msg = body
            .get("error")
            .or_else(|| body.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        return Err(ClaimOutcome::failed(if msg.is_empty() {
            format!("查询 Loomy 签到状态失败（HTTP {}）", http_status.as_u16())
        } else {
            format!("查询 Loomy 签到状态失败：{msg}")
        }));
    }
    let data = body.get("data").unwrap_or(&body);
    let dc = data.get("dailyCheckIn").unwrap_or(&Value::Null);
    let permanent = data.get("permanent").and_then(as_f64_value).unwrap_or(0.0);
    let daily = data.get("daily").and_then(as_f64_value).unwrap_or(0.0);
    let checkin_status = dc
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let business_date = dc
        .get("businessDate")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok(LoomySummary {
        permanent,
        daily,
        checkin_status,
        business_date,
    })
}

fn loomy_workspace_headers(token: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(token) {
        // 官方 GT 封装明确删除 Authorization，只保留 token 头。
        headers.insert("token", value);
    }
    headers.insert(header::ACCEPT, HeaderValue::from_static("application/json"));
    headers.insert(
        header::ORIGIN,
        HeaderValue::from_static("https://loomy.xunfei.cn"),
    );
    headers
}

async fn fetch_loomy_summary(client: &Client, token: &str) -> Result<LoomySummary, ClaimOutcome> {
    let response = client
        .get(LOOMY_SUMMARY_URL)
        .headers(loomy_workspace_headers(token))
        .send()
        .await
        .map_err(|error| ClaimOutcome::error(format!("Loomy 状态请求失败：{error}")))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| ClaimOutcome::error(format!("读取响应失败：{error}")))?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    parse_loomy_summary_body(&body, status)
}

/// 官方领取结果。
enum LoomyClaimResult {
    Claimed { amount: i64 },
    AlreadyClaimed,
    NeedVerification { message: String },
    Auth(String),
    Retryable(String),
}

async fn post_loomy_daily_checkin(
    client: &Client,
    token: &str,
    business_date: &str,
) -> LoomyClaimResult {
    let mut headers = loomy_workspace_headers(token);
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    let response = client
        .post(LOOMY_DAILY_CHECKIN_URL)
        .headers(headers)
        .json(&json!({"businessDate": business_date}))
        .send()
        .await;
    let response = match response {
        Ok(r) => r,
        Err(e) => return LoomyClaimResult::Retryable(format!("网络请求失败：{e}")),
    };
    let status = response.status();
    let text = match response.text().await {
        Ok(t) => t,
        Err(e) => return LoomyClaimResult::Retryable(format!("读取响应失败：{e}")),
    };
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let code = body.get("code").and_then(Value::as_str).unwrap_or("");

    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
        || matches!(code, "020002" | "100002")
    {
        return LoomyClaimResult::Auth("Loomy 登录态已失效，请重新添加 session".to_string());
    }

    let body_msg = body
        .get("error")
        .or_else(|| body.get("message"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("")
        .to_string();

    // 重复领取类冲突按幂等已领处理，再回查 summary 确认。
    // ★ 必须先于下面的 409 验证分支判断：否则任何 HTTP 409 都会先被当成滑块验证，
    //   把其实已签到的账号误标成 needs_verification。
    if status == StatusCode::CONFLICT
        && !code.contains("VERIFICATION")
        && (code.contains("ALREADY") || body_msg.contains("已"))
    {
        return LoomyClaimResult::AlreadyClaimed;
    }

    // 409 安全验证（滑块验证码）或需要人机验证：如实标为需人工验证，绝不伪报成功。
    if status == StatusCode::CONFLICT || code.contains("VERIFICATION") {
        let msg = if body_msg.is_empty() {
            "请完成安全验证后领取奖励".to_string()
        } else {
            body_msg.clone()
        };
        if code == "DAILY_CHECK_IN_DATE_CHANGED" {
            return LoomyClaimResult::Retryable(msg);
        }
        return LoomyClaimResult::NeedVerification {
            message: format!("{msg}（请到 Loomy 客户端点「立即领取」完成滑块验证）"),
        };
    }

    if code == "DAILY_CHECK_IN_DATE_CHANGED" || code == "DAILY_CHECK_IN_INACTIVE" {
        let msg = body
            .get("error")
            .or_else(|| body.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("签到日期已变更，请稍后重试")
            .to_string();
        return LoomyClaimResult::Retryable(msg);
    }

    if status.is_success() && body.get("success").and_then(Value::as_bool) == Some(true) {
        let dc = body.pointer("/data/dailyCheckIn").unwrap_or(&Value::Null);
        let dc_status = dc
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("claimed");
        let bd = dc
            .get("businessDate")
            .and_then(Value::as_str)
            .unwrap_or(business_date)
            .to_string();
        if dc_status == "claimed" {
            let amount = dc.get("amount").and_then(as_f64_value).unwrap_or(0.0) as i64;
            let _ = bd;
            return LoomyClaimResult::Claimed { amount };
        }
        return LoomyClaimResult::Retryable(format!("签到响应状态异常（{dc_status}）"));
    }

    let msg = if body_msg.is_empty() {
        "签到请求失败".to_string()
    } else {
        body_msg
    };
    LoomyClaimResult::Retryable(format!("{msg}（HTTP {}）", status.as_u16()))
}

/// Loomy 单账号签到入口（带 6 分钟错峰队列）。
/// Loomy 单账号签到入口。
/// - 手动触发（`manual` / `manualRetry`）：立即领取，不排队、不等 6 分钟间隔（方便补签）。
/// - 定时/批量（`schedule`）：按 6~9 分钟随机错峰队列执行；已在官方签到的直接同步状态。
async fn loomy_checkin_scheduled(
    account: &external_credits::GatewayAccount,
    source: &str,
) -> Result<Value, String> {
    let now = now_ms();
    let client = http_client()?;
    let is_manual = source != "schedule";

    let summary = match fetch_loomy_summary(&client, &account.credential).await {
        Ok(s) => s,
        Err(outcome) => {
            let attempt = update_attempt("loomy", &account.id, &account.name, |a| {
                a.status = outcome.status.to_string();
                a.at = now;
                a.source = source.to_string();
                a.claimed_today = false;
                a.message = outcome.message.clone();
                a.reward = None;
            })?;
            persist_loomy_like_attempt_status("loomy", &account.id, &attempt).await;
            return Ok(attempt_json(&account.id, &account.name, &attempt));
        }
    };

    if summary.checkin_status == "claimed" {
        let attempt = update_attempt("loomy", &account.id, &account.name, |a| {
            a.status = STATUS_CLAIMED.to_string();
            a.at = now;
            a.source = source.to_string();
            a.claimed_today = true;
            a.rechecks = 0;
            a.message = format!(
                "今日已签到（永久 {} 积分，今日签到剩余 {} 积分）",
                format_points(summary.permanent),
                format_points(summary.daily)
            );
            a.reward = None;
        })?;
        persist_loomy_like_attempt_status("loomy", &account.id, &attempt).await;
        return Ok(attempt_json(&account.id, &account.name, &attempt));
    }

    // 手动签到：立即执行领取（不走 6 分钟错峰队列），方便补签。
    if is_manual {
        // 若此前在队列里排着呢，先把队列项移除，避免 worker 到点又重复领一次。
        {
            let mut state = lock_loomy_queue();
            state.queue.retain(|item| item.account_id != account.id);
        }
        return run_loomy_claim_direct(&account.id, &account.name, source).await;
    }

    // 定时/自动：检查错峰队列间隔（6~9 分钟随机）。
    let already_in_queue = {
        let state = lock_loomy_queue();
        state.queue.iter().any(|item| item.account_id == account.id)
    };
    if already_in_queue {
        let existing_attempt = load_store("loomy")?
            .attempts
            .get(&account.id)
            .cloned()
            .unwrap_or_default();
        return Ok(attempt_json(&account.id, &account.name, &existing_attempt));
    }

    let next_due = {
        let state = lock_loomy_queue();
        let queue_max = state
            .queue
            .iter()
            .map(|item| item.due_at_ms)
            .max()
            .unwrap_or(0);
        next_loomy_due_ms(
            state.last_claim_started_ms,
            queue_max,
            now,
            sample_loomy_gap_ms(),
        )
    };
    // 若队列为空且距上次实际领取已超过最小间隔（6 分钟）或从未领过，可立即执行；
    // 否则按计算出的随机间隔排入队列。
    let can_run_now = {
        let state = lock_loomy_queue();
        state.queue.is_empty()
            && (state.last_claim_started_ms == 0
                || now - state.last_claim_started_ms >= loomy_gap_ms())
    };
    let due_at = if can_run_now {
        now
    } else {
        enqueue_loomy_claim_at(&account.id, &account.name, source, next_due)
    };

    if due_at <= now {
        return run_loomy_claim_direct(&account.id, &account.name, source).await;
    }
    let attempt = update_attempt("loomy", &account.id, &account.name, |a| {
        a.status = STATUS_QUEUED.to_string();
        a.at = now;
        a.source = source.to_string();
        a.claimed_today = false;
        a.message = format!(
            "已加入错峰签到队列（间隔 6~9 分钟随机抖动），预计 {} 领取",
            format_hm_ms(due_at)
        );
        a.reward = None;
    })?;
    Ok(attempt_json(&account.id, &account.name, &attempt))
}

/// 按指定的目标执行时刻入队（worker 按 `due_at_ms` 触发）。
fn enqueue_loomy_claim_at(account_id: &str, name: &str, source: &str, due_at: i64) -> i64 {
    let mut state = lock_loomy_queue();
    if let Some(existing) = state
        .queue
        .iter_mut()
        .find(|item| item.account_id == account_id)
    {
        existing.due_at_ms = due_at;
    } else {
        state.queue.push(LoomyQueuedItem {
            account_id: account_id.to_string(),
            name: name.to_string(),
            source: source.to_string(),
            due_at_ms: due_at,
        });
    }
    state.queue.sort_by_key(|item| item.due_at_ms);
    let should_spawn = !state.worker_running;
    if should_spawn {
        state.worker_running = true;
    }
    drop(state);
    if should_spawn {
        spawn_loomy_worker();
    }
    due_at
}

/// 立即向官方发起一次领取（内部调用前必须已完成错峰节流）。
async fn run_loomy_claim_direct(
    account_id: &str,
    name: &str,
    source: &str,
) -> Result<Value, String> {
    let account = external_credits::gateway_accounts("loomy")?
        .into_iter()
        .find(|a| a.id == account_id && a.enabled)
        .ok_or_else(|| "Loomy 账号不存在或已停用".to_string())?;

    let client = http_client()?;
    let summary = match fetch_loomy_summary(&client, &account.credential).await {
        Ok(s) => s,
        Err(outcome) => {
            let attempt = update_attempt("loomy", account_id, name, |a| {
                a.status = outcome.status.to_string();
                a.at = now_ms();
                a.source = source.to_string();
                a.claimed_today = false;
                a.message = outcome.message.clone();
                a.reward = None;
            })?;
            return Ok(attempt_json(account_id, name, &attempt));
        }
    };
    if summary.checkin_status == "claimed" {
        let attempt = update_attempt("loomy", account_id, name, |a| {
            a.status = STATUS_CLAIMED.to_string();
            a.at = now_ms();
            a.source = source.to_string();
            a.claimed_today = true;
            a.message = format!(
                "今日已签到（今日签到剩余 {} 积分）",
                format_points(summary.daily)
            );
            a.reward = None;
        })?;
        persist_loomy_like_attempt_status("loomy", account_id, &attempt).await;
        return Ok(attempt_json(account_id, name, &attempt));
    }

    let today = if summary.business_date.is_empty() {
        cst::cst_date_str(now_ms())
    } else {
        summary.business_date.clone()
    };
    // 标记本次实际领取开始时间，作为后续 6 分钟间隔的起点。
    {
        let mut state = lock_loomy_queue();
        state.last_claim_started_ms = now_ms();
    }

    let mut claim = post_loomy_daily_checkin(&client, &account.credential, &today).await;
    if matches!(&claim, LoomyClaimResult::Retryable(msg) if msg.contains("DATE_CHANGED")) {
        // 日期跨天变更：重查 summary 拿新业务日期再试一次。
        if let Ok(s2) = fetch_loomy_summary(&client, &account.credential).await {
            if s2.checkin_status != "claimed" && !s2.business_date.is_empty() {
                claim =
                    post_loomy_daily_checkin(&client, &account.credential, &s2.business_date).await;
            }
        }
    }

    let now = now_ms();
    let outcome = match claim {
        LoomyClaimResult::Claimed { amount } => {
            // 回查一次 summary 拿真实 daily，确保与客户端一致；失败也不把领取成功抹掉。
            let after = fetch_loomy_summary(&client, &account.credential).await.ok();
            let daily_now = after.as_ref().map(|s| s.daily).unwrap_or(amount as f64);
            let perm_now = after
                .as_ref()
                .map(|s| s.permanent)
                .unwrap_or(summary.permanent);
            ClaimOutcome {
                status: STATUS_CLAIMED,
                message: format!(
                    "签到成功，领取 {} 积分（永久 {} 积分，今日签到剩余 {} 积分）",
                    amount,
                    format_points(perm_now),
                    format_points(daily_now)
                ),
                reward: Some(amount.max(0)),
            }
        }
        LoomyClaimResult::AlreadyClaimed => {
            if let Ok(s2) = fetch_loomy_summary(&client, &account.credential).await {
                if s2.checkin_status == "claimed" {
                    ClaimOutcome {
                        status: STATUS_CLAIMED,
                        message: format!(
                            "今日已签到（今日签到剩余 {} 积分）",
                            format_points(s2.daily)
                        ),
                        reward: None,
                    }
                } else {
                    ClaimOutcome::failed("重复领取但官方状态仍未确认，请稍后重试".to_string())
                }
            } else {
                ClaimOutcome::failed("重复领取状态核验失败".to_string())
            }
        }
        LoomyClaimResult::NeedVerification { message } => ClaimOutcome {
            // 用 failed 状态让前端明确显示未签到，并在账号库里写入 needs_verification 徽标提示人工处理。
            status: STATUS_FAILED,
            message,
            reward: None,
        },
        LoomyClaimResult::Auth(msg) => ClaimOutcome::auth(msg),
        LoomyClaimResult::Retryable(msg) => ClaimOutcome::failed(format!("签到未成功：{msg}")),
    };

    let attempt = update_attempt("loomy", account_id, name, |a| {
        a.status = outcome.status.to_string();
        a.at = now;
        a.source = source.to_string();
        a.claimed_today = outcome.checked_in();
        a.rechecks = 0;
        a.message = outcome.message.clone();
        a.reward = outcome.reward;
        a.continuous_days = None;
    })?;
    if outcome.status == STATUS_FAILED && outcome.message.contains("安全验证") {
        let _ = external_credits::mark_account_failure(
            "loomy",
            account_id,
            "needs_verification",
            Some(409),
            None,
            &outcome.message,
        );
    }
    persist_loomy_like_attempt_status("loomy", account_id, &attempt).await;
    Ok(attempt_json(account_id, name, &attempt))
}

/// 定时对账：以官方 `points-summary` 的 `dailyCheckIn.status` 为准纠正本地签到标记。
/// 本地标已签但官方未签 → 改为 `available`（未签到）；官方已签但本地未标 → 同步为已签。
async fn reconcile_loomy_statuses(force: bool) {
    {
        let mut st = lock_loomy_queue();
        if !force && now_ms() - st.last_reconcile_ms < LOOMY_RECONCILE_INTERVAL_MS {
            return;
        }
        st.last_reconcile_ms = now_ms();
    }
    let accounts = match external_credits::gateway_accounts("loomy") {
        Ok(list) => list,
        Err(_) => return,
    };
    let today = cst::cst_date_str(now_ms());
    let client = match http_client() {
        Ok(c) => c,
        Err(_) => return,
    };
    for account in accounts.into_iter().filter(|a| a.enabled) {
        // 已在排队中的账号，保持排队状态不被未签覆盖文案（除非官方已签）。
        let local_attempt = load_store("loomy")
            .ok()
            .and_then(|st| st.attempts.get(&account.id).cloned())
            .filter(|a| a.day == today);
        let local_says_done = local_attempt.as_ref().is_some_and(Attempt::checked_in);

        let Ok(summary) = fetch_loomy_summary(&client, &account.credential).await else {
            continue;
        };
        if summary.checkin_status == "claimed"
            && local_attempt
                .as_ref()
                .is_some_and(|a| a.status == STATUS_DONE && a.message.contains("含每日额度剩余"))
        {
            let _ = update_attempt("loomy", &account.id, &account.name, |a| {
                a.status = STATUS_CLAIMED.to_string();
                a.claimed_today = true;
                a.message = format!(
                    "今日已签到（永久 {} 积分，今日签到剩余 {} 积分）",
                    format_points(summary.permanent),
                    format_points(summary.daily)
                );
            });
        } else if summary.checkin_status == "claimed" && !local_says_done {
            let _ = update_attempt("loomy", &account.id, &account.name, |a| {
                a.status = STATUS_CLAIMED.to_string();
                a.at = now_ms();
                a.claimed_today = true;
                a.message = format!(
                    "今日已签到（永久 {} 积分，今日签到剩余 {} 积分）",
                    format_points(summary.permanent),
                    format_points(summary.daily)
                );
            });
        } else if summary.checkin_status == "available" {
            if local_says_done
                || local_attempt
                    .as_ref()
                    .is_some_and(|a| matches!(a.status.as_str(), STATUS_CLAIMED | STATUS_DONE))
            {
                let _ = update_attempt("loomy", &account.id, &account.name, |a| {
                    a.status = STATUS_FAILED.to_string();
                    a.claimed_today = false;
                    a.message = "官方核验今日尚未签到（已纠正本地误标状态），可手动点签到立即领取或等待定时错峰".to_string();
                    a.reward = None;
                });
            }
        }
    }
    let _ = force;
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

    /// 官方 `points-summary` 真实返回结构（2026-12-29 实测）：未签到 daily=0、claimed daily=2000。
    #[test]
    fn loomy_summary_parses_official_claim_status() {
        let available = parse_loomy_summary_body(
            &json!({
                "success": true,
                "data": {
                    "permanent": 4598,
                    "daily": 0,
                    "dailyCheckIn": {
                        "status": "available",
                        "amount": 2000,
                        "businessDate": "2026-12-29",
                        "resetsAt": "2026-12-29T16:00:00.000Z"
                    }
                }
            }),
            StatusCode::OK,
        )
        .unwrap_or_else(|e| panic!("解析失败: {}", e.message));
        assert_eq!(available.permanent, 4598.0);
        assert_eq!(available.daily, 0.0);
        assert_eq!(available.checkin_status, "available");
        assert_eq!(available.business_date, "2026-12-29");

        let claimed = parse_loomy_summary_body(
            &json!({
                "success": true,
                "data": {
                    "permanent": 4598,
                    "daily": 2000,
                    "dailyCheckIn": {
                        "status": "claimed",
                        "amount": 2000,
                        "businessDate": "2026-12-29"
                    }
                }
            }),
            StatusCode::OK,
        )
        .unwrap_or_else(|e| panic!("解析失败: {}", e.message));
        assert_eq!(claimed.checkin_status, "claimed");
        assert_eq!(claimed.daily, 2000.0);
    }

    #[test]
    fn loomy_summary_marks_auth_codes_and_http_401() {
        let auth_code = parse_loomy_summary_body(&json!({"code": "020002"}), StatusCode::OK);
        assert!(matches!(auth_code, Err(ClaimOutcome { status, .. }) if status == STATUS_AUTH));
        let http_401 = parse_loomy_summary_body(&json!({}), StatusCode::UNAUTHORIZED);
        assert!(matches!(http_401, Err(ClaimOutcome { status, .. }) if status == STATUS_AUTH));
    }

    #[test]
    fn loomy_next_due_enforces_six_minute_stagger() {
        let gap = 6 * 60 * 1000;
        let now = 10_000_000i64;
        // 上次 0 点刚领过：下一次不能早于 00:06
        let d1 = next_loomy_due_ms(now - gap, 0, now, gap);
        assert_eq!(d1, now, "正好间隔满 6 分钟时可立即领取");
        let d1_soon = next_loomy_due_ms(now - 1000, 0, now, gap);
        assert_eq!(
            d1_soon,
            now + gap - 1000,
            "距离上次不足 6 分钟须顺延剩余时间"
        );

        // 队列已排到 00:06，00:12，第三个账号须排在最晚时刻之后再隔 6 分钟
        // 队尾已有排到 now + gap 的号 ⇒ 下一个排在 now + 2*gap
        let d2 = next_loomy_due_ms(now - gap, now + gap, now, gap);
        assert_eq!(d2, now + 2 * gap);
        // 依次入队排成 [now+gap, now+2gap, now+3gap]，相邻间隔恰好为 gap
        let q0 = now + gap;
        let q1 = next_loomy_due_ms(0, q0, now, gap);
        let q2 = next_loomy_due_ms(0, q1, now, gap);
        assert_eq!(q1 - q0, gap);
        assert_eq!(q2 - q1, gap);
    }

    #[test]
    fn loomy_random_trigger_offset_and_jitter_stay_in_bounds() {
        let base = compute_loomy_trigger_at("09:30", 30, 0, "2026-12-30").unwrap();
        // 0 分钟偏移等于设定时间
        assert_eq!(
            compute_loomy_trigger_at("09:30", 30, 0, "2026-12-30").unwrap(),
            base
        );
        // 上限 30 分钟时传入 999 会被夹到 30
        assert_eq!(
            compute_loomy_trigger_at("09:30", 30, 999, "2026-12-30").unwrap(),
            base + 30 * 60_000
        );
        // 跨午夜也能正确顺延（23:50 + 30 分钟 = 次日 00:20）
        let late_base = compute_loomy_trigger_at("23:50", 30, 0, "2026-12-30").unwrap();
        let late_off = compute_loomy_trigger_at("23:50", 30, 30, "2026-12-30").unwrap();
        assert_eq!(late_off - late_base, 30 * 60_000);

        // 抖动间隔最小 6 分钟、最大不超过 9 分钟（抽样 50 次验证范围）
        for _ in 0..50 {
            let g = sample_loomy_gap_ms();
            assert!(
                g >= 6 * 60 * 1000 && g <= 9 * 60 * 1000,
                "抖动间隔越界: {g}"
            );
        }

        // 洗牌保留全部元素且不丢不重
        let items: Vec<String> = (0..20).map(|i| format!("acc-{i}")).collect();
        let shuffled = shuffled_strings(items.clone());
        assert_eq!(shuffled.len(), items.len());
        let mut sorted = shuffled.clone();
        sorted.sort();
        let mut sorted_orig = items.clone();
        sorted_orig.sort();
        assert_eq!(sorted, sorted_orig);
    }

    #[test]
    fn schedule_time_validation_matches_doubao() {
        assert_eq!(parse_hm("09:30"), Some((9, 30)));
        assert_eq!(parse_hm("24:00"), None);
        assert_eq!(parse_hm("9:30"), Some((9, 30)));
        assert_eq!(parse_hm("0930"), None);
    }
}
