//! 豆包每日签到（对齐 `magpie-doubao-egg` 的签到状态机）。
//!
//! ## 为什么不能只发 HTTP
//!
//! 豆包活动页的领取接口带 `a_bogus` 签名，纯 HTTP 复现不了（参考实现早期也走过
//! 「协议直领」，最终整体切到浏览器路径）。本模块的做法与参考实现一致：
//!
//! 1. 拉起本机 **Chrome / Edge**（`--headless=new` + 独立临时 profile）：
//!    不污染用户的浏览器数据，也不需要额外安装 Playwright / Chromium；
//! 2. 走 CDP（WebSocket）注入该账号的 Cookie，打开 `/pc/agent-explore`；
//! 3. 在页面里**真实点击** `data-reward-code="daily_signin"` 的签到卡片，
//!    由页面自身的 SDK 生成签名，因此签名永远与官方前端一致；
//! 4. 从页面里读回执（`claim_result` / 奖励额度 / 连登天数）并落盘。
//!
//! ## 状态机（与参考实现逐条对齐）
//!
//! ```text
//! submitting ──► claimed ──► done（复查确认）
//!      │             │
//!      │             └─► pending ──（3 分钟后复查）──► done / pending
//!      │                                    └─（复查 2 次仍未确认）──► abnormal
//!      ├─► inactive（活动页没有签到卡片）
//!      ├─► ineligible（接口明确「无资格 / 未开始」）
//!      ├─► auth（登录失效 / 需人工验证 710022004）
//!      ├─► unavailable（本机没有 Chrome / Edge）
//!      └─► failed / error
//! ```
//!
//! **幂等**：点击前先把 `claimedToday` 落盘（reserve），进程半路死掉也不会在
//! 同一天重复点击；复查只读不点。
//!
//! ## 与 `checkin.rs` 的关系
//!
//! `checkin.rs` 是 WorkBuddy 自家签到（另一套协议、另一份账号库），两者**不共享**
//! 状态与文案；本模块只服务「外部积分来源 → 豆包」，因此独立成文件而不是往
//! `checkin.rs` 里塞分支。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

use super::config::{atomic_write, ensure_private_dir, now_ms, store_dir};
use super::cst;
use super::external_credits;

const FILE_NAME: &str = "external_doubao_checkin.json";
const PROVIDER: &str = "doubao";
const ACTIVITY_URL: &str = "https://www.doubao.com/pc/agent-explore";
const LAUNCH_URL: &str = "https://www.doubao.com/alice/user/launch";
const DETAIL_URL: &str = "https://www.doubao.com/alice/ug/campaign/v3/detail/";
const LIST_URL: &str = "https://www.doubao.com/alice/ug/campaign/list/";

/// 点击后等页面回执的最长时间。
const CLAIM_TIMEOUT: Duration = Duration::from_secs(20);
/// 页面加载（含活动卡片渲染）的最长时间。
const READY_TIMEOUT: Duration = Duration::from_secs(25);
/// 浏览器整体超时：再长就说明页面卡死或网络不可达，直接放弃并给出可重试状态。
const BROWSER_TIMEOUT: Duration = Duration::from_secs(120);
/// 点击后复查的等待：太短会读到「还没结算」的旧状态，太长会让用户以为没签到。
const RECHECK_DELAY_MS: i64 = 3 * 60 * 1000;
/// 最多自动复查几次；超过就标 `abnormal`（参考实现同款阈值）。
const RECHECK_LIMIT: u32 = 2;
/// 后台调度的心跳：与参考实现一致（25 秒），足够在目标时刻分钟级触发。
const TICK_INTERVAL: Duration = Duration::from_secs(25);
/// 记录保留条数。
const RECORD_LIMIT: usize = 60;

// 状态常量（落盘 / 前后端共用字符串）。
pub const STATUS_SUBMITTING: &str = "submitting";
pub const STATUS_CLAIMED: &str = "claimed";
pub const STATUS_DONE: &str = "done";
pub const STATUS_PENDING: &str = "pending";
pub const STATUS_ABNORMAL: &str = "abnormal";
pub const STATUS_INACTIVE: &str = "inactive";
pub const STATUS_INELIGIBLE: &str = "ineligible";
pub const STATUS_FAILED: &str = "failed";
pub const STATUS_AUTH: &str = "auth";
pub const STATUS_UNAVAILABLE: &str = "unavailable";
pub const STATUS_ERROR: &str = "error";

/// 单账号当天的签到尝试。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Attempt {
    pub day: String,
    pub status: String,
    pub at: i64,
    /// 点击前先落盘（reserve）：同一天不会重复点击。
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
    /// `HH:MM`（CST）。非法值在读取时回落到默认值。
    scheduler_time: String,
    last_run_at: Option<i64>,
    attempts: BTreeMap<String, Attempt>,
    records: Vec<Record>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            scheduler_enabled: false,
            scheduler_time: default_schedule_time(),
            last_run_at: None,
            attempts: BTreeMap::new(),
            records: Vec::new(),
        }
    }
}

fn default_schedule_time() -> String {
    "09:30".to_string()
}

fn file_path() -> PathBuf {
    store_dir().join(FILE_NAME)
}

fn store_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: OnceLock<std::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
}

fn lock_store() -> std::sync::MutexGuard<'static, ()> {
    store_lock()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn load_store() -> Result<Store, String> {
    let path = file_path();
    if !path.exists() {
        return Ok(Store::default());
    }
    let text =
        std::fs::read_to_string(&path).map_err(|error| format!("读取豆包签到记录失败：{error}"))?;
    let mut store: Store =
        serde_json::from_str(&text).map_err(|error| format!("解析豆包签到记录失败：{error}"))?;
    if parse_hm(&store.scheduler_time).is_none() {
        store.scheduler_time = default_schedule_time();
    }
    Ok(store)
}

fn save_store(store: &mut Store) -> Result<(), String> {
    if store.records.len() > RECORD_LIMIT {
        let overflow = store.records.len() - RECORD_LIMIT;
        store.records.drain(0..overflow);
    }
    // attempts 只保留最近 14 天，避免账号删了还永久留着记录。
    let cutoff = cst::cst_date_str(now_ms() - 14 * 24 * 60 * 60 * 1000);
    store.attempts.retain(|_, attempt| attempt.day >= cutoff);
    ensure_private_dir(&store_dir()).map_err(|error| format!("创建签到数据目录失败：{error}"))?;
    let text = serde_json::to_string_pretty(store)
        .map_err(|error| format!("序列化豆包签到记录失败：{error}"))?;
    atomic_write(&file_path(), &text).map_err(|error| format!("保存豆包签到记录失败：{error}"))
}

fn parse_hm(value: &str) -> Option<(u32, u32)> {
    let (hour, minute) = value.trim().split_once(':')?;
    let hour: u32 = hour.parse().ok()?;
    let minute: u32 = minute.parse().ok()?;
    (hour < 24 && minute < 60).then_some((hour, minute))
}

/// 今天（CST）的计划时刻；时刻已过则返回 `None`。
fn scheduled_today_ms(time: &str, now: i64) -> Option<i64> {
    let (hour, minute) = parse_hm(time)?;
    let date = cst::cst_date(now);
    let at = cst::cst_hm_ms(date, hour, minute)?;
    (at <= now).then_some(at)
}

/// 下一次计划时刻（供 UI 展示）。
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

// ---------------------------------------------------------------------------
// 浏览器发现
// ---------------------------------------------------------------------------

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// 本机可用的 Chrome / Edge（用于 CDP 无头签到）。
///
/// 优先级：`BUDDY_SWITCH_BROWSER` 显式指定 > Edge > Chrome。
/// Windows 必带 Edge，macOS / Linux 缺失时返回 `None`（签到状态 `unavailable`，
/// 不静默降级成 HTTP —— 那条路没有签名，必然失败）。
pub fn browser_executable() -> Option<PathBuf> {
    if let Some(custom) = env_path("BUDDY_SWITCH_BROWSER") {
        if custom.is_file() {
            return Some(custom);
        }
    }
    #[cfg(windows)]
    {
        let program_files = env_path("ProgramFiles");
        let program_files_x86 = env_path("ProgramFiles(x86)");
        let local_app_data = env_path("LocalAppData");
        let mut candidates = Vec::new();
        for root in [program_files_x86, program_files].into_iter().flatten() {
            candidates.push(root.join("Microsoft/Edge/Application/msedge.exe"));
            candidates.push(root.join("Google/Chrome/Application/chrome.exe"));
        }
        if let Some(root) = local_app_data {
            candidates.push(root.join("Microsoft/Edge/Application/msedge.exe"));
            candidates.push(root.join("Google/Chrome/Application/chrome.exe"));
        }
        return candidates.into_iter().find(|path| path.is_file());
    }
    #[cfg(target_os = "macos")]
    {
        let candidates = [
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
        ];
        return candidates
            .into_iter()
            .map(PathBuf::from)
            .find(|path| path.is_file());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for candidate in [
            "/usr/bin/microsoft-edge",
            "/usr/bin/google-chrome",
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
        ] {
            let path = PathBuf::from(candidate);
            if path.is_file() {
                return Some(path);
            }
        }
        return find_in_path(&[
            "google-chrome",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
        ]);
    }
    #[allow(unreachable_code)]
    None
}

fn browser_available() -> bool {
    browser_executable().is_some()
}

/// 排程面板用：本机是否具备浏览器签到条件。
pub fn browser_ready() -> bool {
    browser_available()
}

// ---------------------------------------------------------------------------
// 公开接口
// ---------------------------------------------------------------------------

/// 签到面板快照：账号 + 今日状态 + 排程 + 浏览器可用性。
pub fn snapshot() -> Result<Value, String> {
    let store = load_store()?;
    let now = now_ms();
    let today = cst::cst_date_str(now);
    let accounts = external_credits::gateway_accounts(PROVIDER)?;
    let browser = browser_executable();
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
        "provider": PROVIDER,
        "today": today,
        "now": now,
        "browser": {
            "available": browser.is_some(),
            "path": browser.as_ref().map(|path| path.to_string_lossy().to_string()),
        },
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

/// 保存排程（`enabled` + `HH:MM`）。
pub fn set_schedule(enabled: bool, time: Option<&str>) -> Result<Value, String> {
    let _guard = lock_store();
    let mut store = load_store()?;
    let time = time.unwrap_or(&store.scheduler_time).trim().to_string();
    if parse_hm(&time).is_none() {
        return Err("签到时间格式应为 HH:MM（00:00–23:59）".into());
    }
    store.scheduler_enabled = enabled;
    store.scheduler_time = time;
    save_store(&mut store)?;
    drop(_guard);
    snapshot()
}

fn cookie_has_session(cookie: &str) -> bool {
    cookie.split(';').any(|pair| {
        let Some((name, value)) = pair.split_once('=') else {
            return false;
        };
        let name = name.trim();
        let value = value.trim();
        !value.is_empty() && (name == "sessionid" || name == "sessionid_ss")
    })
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
    account_id: &str,
    name: &str,
    mutate: impl FnOnce(&mut Attempt),
) -> Result<Attempt, String> {
    let _guard = lock_store();
    let mut store = load_store()?;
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
    save_store(&mut store)?;
    Ok(attempt)
}

/// 单个账号签到。
///
/// `source`：
/// - `manual`（用户点「签到」）—— 当天已成功则直接回放结果；
/// - `manualRetry`（用户点「手动重试」）—— 允许绕过 reserve 重新点一次；
/// - `recheck`（后台复查）—— **只读**，不点浏览器；
/// - `schedule`（定时任务）。
pub async fn checkin(account_id: &str, source: &str) -> Result<Value, String> {
    let account = external_credits::gateway_accounts(PROVIDER)?
        .into_iter()
        .find(|account| account.id == account_id)
        .ok_or("豆包账号不存在")?;
    if !account.enabled {
        return Err("该账号已停用，启用后才能签到".into());
    }
    if !cookie_has_session(&account.credential) {
        let attempt = update_attempt(account_id, &account.name, |attempt| {
            attempt.status = STATUS_AUTH.into();
            attempt.at = now_ms();
            attempt.source = source.into();
            attempt.message = "Cookie 里没有 sessionid，请重新登录豆包".into();
        })?;
        return Ok(attempt_json(account_id, &account.name, &attempt));
    }
    let today = cst::cst_date_str(now_ms());
    let existing = load_store()?
        .attempts
        .get(account_id)
        .filter(|attempt| attempt.day == today)
        .cloned();

    // 当天已确认成功：除了「针对未确认结果的手动重试」以外都直接回放。
    if let Some(attempt) = &existing {
        if attempt.checked_in() {
            return Ok(attempt_json(account_id, &account.name, attempt));
        }
    }

    if source == "recheck" {
        return recheck(account_id, &account.name, existing).await;
    }

    // 已 reserve 但还没确认（pending / submitting）时，用户再点「签到」按复查处理，不重复点击。
    // 明确失败/无活动（inactive / failed / ineligible / unavailable）不应继续卡在复查：
    // 保留 claimed_today=true 会让同一天的后续手动签到永远走只读 recheck，无法重新打开活动页。
    if let Some(attempt) = &existing {
        let still_pending = matches!(attempt.status.as_str(), STATUS_SUBMITTING | STATUS_PENDING);
        if attempt.claimed_today && still_pending && source != "manualRetry" {
            return recheck(account_id, &account.name, existing).await;
        }
    }

    // 先用协议读一眼今日状态：已签到就不用开浏览器（便宜且无副作用）。
    let client = http_client()?;
    match query_daily_task(&client, &account.credential).await {
        Ok(QueryOutcome::Checked) => {
            let attempt = update_attempt(account_id, &account.name, |attempt| {
                attempt.status = STATUS_DONE.into();
                attempt.at = now_ms();
                attempt.source = source.into();
                attempt.claimed_today = true;
                attempt.message = "今日已签到".into();
            })?;
            return Ok(attempt_json(account_id, &account.name, &attempt));
        }
        Ok(QueryOutcome::Auth(message)) => {
            let attempt = update_attempt(account_id, &account.name, |attempt| {
                attempt.status = STATUS_AUTH.into();
                attempt.at = now_ms();
                attempt.source = source.into();
                attempt.message = message;
            })?;
            mark_auth_state(account_id, &attempt.message);
            return Ok(attempt_json(account_id, &account.name, &attempt));
        }
        // 协议侧说「没有任务」不代表活动页没有卡片（可能走了不同分组），继续浏览器。
        Ok(QueryOutcome::Unchecked | QueryOutcome::NoTask) | Err(_) => {}
    }

    // reserve：先落盘再点，进程半路崩溃也不会同一天重复点击。
    let reserved = update_attempt(account_id, &account.name, |attempt| {
        attempt.status = STATUS_SUBMITTING.into();
        attempt.at = now_ms();
        attempt.source = source.into();
        attempt.claimed_today = true;
        attempt.rechecks = 0;
        attempt.message = "正在打开活动页签到".into();
    })?;
    let _ = reserved;

    let outcome =
        match tokio::time::timeout(BROWSER_TIMEOUT, browser_checkin(&account.credential)).await {
            Ok(outcome) => outcome,
            Err(_) => BrowserOutcome::failed("浏览器签到超时（页面未响应），可稍后手动重试"),
        };
    apply_outcome(account_id, &account.name, source, outcome)
}

fn apply_outcome(
    account_id: &str,
    name: &str,
    source: &str,
    outcome: BrowserOutcome,
) -> Result<Value, String> {
    let attempt = update_attempt(account_id, name, |attempt| {
        attempt.status = outcome.status.clone();
        attempt.at = now_ms();
        attempt.source = source.into();
        attempt.claimed_today = matches!(
            outcome.status.as_str(),
            STATUS_CLAIMED | STATUS_DONE | STATUS_PENDING
        );
        attempt.message = outcome.message.clone();
        if outcome.reward.is_some() {
            attempt.reward = outcome.reward;
        }
        if outcome.continuous_days.is_some() {
            attempt.continuous_days = outcome.continuous_days;
        }
    })?;
    if attempt.status == STATUS_AUTH {
        mark_auth_state(account_id, &attempt.message);
    }
    if matches!(attempt.status.as_str(), STATUS_CLAIMED | STATUS_DONE) {
        let _ = external_credits::mark_account_success(PROVIDER, account_id);
    }
    Ok(attempt_json(account_id, name, &attempt))
}

fn mark_auth_state(account_id: &str, message: &str) {
    let state = if message.contains("人工验证") || message.contains("710022004") {
        "needs_verification"
    } else {
        "needs_login"
    };
    let code = if state == "needs_verification" {
        710022004
    } else {
        710012001
    };
    let _ = external_credits::mark_account_failure(
        PROVIDER,
        account_id,
        state,
        Some(code),
        None,
        message,
    );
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

/// 只读复查：协议读今日是否已签到；确认不了就按次数升级 `pending → abnormal`。
async fn recheck(account_id: &str, name: &str, existing: Option<Attempt>) -> Result<Value, String> {
    let account = external_credits::gateway_accounts(PROVIDER)?
        .into_iter()
        .find(|account| account.id == account_id)
        .ok_or("豆包账号不存在")?;
    let client = http_client()?;
    let outcome = query_daily_task(&client, &account.credential).await;
    let mut attempt = existing.unwrap_or_else(|| Attempt {
        day: cst::cst_date_str(now_ms()),
        status: STATUS_PENDING.into(),
        at: now_ms(),
        claimed_today: true,
        ..Default::default()
    });
    attempt.source = "recheck".into();
    attempt.at = now_ms();
    match outcome {
        Ok(QueryOutcome::Checked) => {
            attempt.status = STATUS_DONE.into();
            attempt.message = "复查确认：今日已签到".into();
        }
        Ok(QueryOutcome::Unchecked) | Ok(QueryOutcome::NoTask) | Err(_) => {
            attempt.rechecks = attempt.rechecks.saturating_add(1);
            if attempt.rechecks >= RECHECK_LIMIT {
                attempt.status = STATUS_ABNORMAL.into();
                attempt.message = "点击后上游仍显示未签到，请手动重试或到活动页确认".into();
            } else {
                attempt.status = STATUS_PENDING.into();
                attempt.message = "已点击签到，等待上游结算（3 分钟后自动复查）".into();
            }
        }
        Ok(QueryOutcome::Auth(message)) => {
            attempt.status = STATUS_AUTH.into();
            attempt.message = message;
        }
    }
    let saved = update_attempt(account_id, name, |target| *target = attempt.clone())?;
    if saved.status == STATUS_AUTH {
        mark_auth_state(account_id, &saved.message);
    }
    if saved.checked_in() {
        let _ = external_credits::mark_account_success(PROVIDER, account_id);
    }
    Ok(attempt_json(account_id, name, &saved))
}

// ---------------------------------------------------------------------------
// 协议侧「今日是否已签到」
// ---------------------------------------------------------------------------

enum QueryOutcome {
    Checked,
    Unchecked,
    NoTask,
    Auth(String),
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("创建豆包签到客户端失败：{error}"))
}

fn doubao_url(base: &str) -> Result<reqwest::Url, String> {
    let mut url =
        reqwest::Url::parse(base).map_err(|error| format!("豆包接口地址无效：{error}"))?;
    for (name, value) in [
        ("aid", "497858"),
        ("real_aid", "497858"),
        ("device_platform", "web"),
        ("doubao_device_platform", "web"),
        ("pkg_type", "release_version"),
        ("pc_version", "2.36.15"),
        ("doubao_pc_version", "2.36.15"),
        ("samantha_web", "1"),
        ("web_platform", "desktop"),
        ("use-olympus-account", "1"),
        ("language", "zh"),
        ("region", "CN"),
        ("sys_region", "CN"),
    ] {
        url.query_pairs_mut().append_pair(name, value);
    }
    Ok(url)
}

fn cookie_request(
    client: &reqwest::Client,
    url: reqwest::Url,
    cookie: &str,
) -> reqwest::RequestBuilder {
    client
        .post(url)
        .header(reqwest::header::COOKIE, cookie)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header(reqwest::header::ACCEPT, "application/json, text/plain, */*")
        .header(reqwest::header::REFERER, ACTIVITY_URL)
        .header(reqwest::header::ORIGIN, "https://www.doubao.com")
        .header(
            reqwest::header::USER_AGENT,
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) DoubaoDesktop/2.36.15 Chrome/147.0.7727.149 Safari/537.36",
        )
}

async fn query_daily_task(client: &reqwest::Client, cookie: &str) -> Result<QueryOutcome, String> {
    let launch = cookie_request(client, doubao_url(LAUNCH_URL)?, cookie)
        .json(&json!({}))
        .send()
        .await
        .map_err(|error| format!("豆包签到状态查询失败：{error}"))?;
    if matches!(
        launch.status(),
        reqwest::StatusCode::UNAUTHORIZED
            | reqwest::StatusCode::FORBIDDEN
            | reqwest::StatusCode::FOUND
    ) {
        return Ok(QueryOutcome::Auth(
            "豆包登录已失效，请重新登录后再签到".into(),
        ));
    }
    let launch_body: Value = launch
        .json()
        .await
        .map_err(|_| "豆包签到状态响应不是 JSON".to_string())?;
    if let Err(message) = check_business_code(&launch_body) {
        return if is_auth_message(&message) {
            Ok(QueryOutcome::Auth(message))
        } else {
            Err(message)
        };
    }
    let group = launch_body
        .pointer("/data/ug_campaign_info/campaign_group_code")
        .and_then(Value::as_str)
        .unwrap_or("pc_incentive_task_mvp_v3")
        .to_string();
    let (url, payload) = if group.contains("pc_incentive") {
        (
            doubao_url(DETAIL_URL)?,
            json!({"campaign_group_code": group}),
        )
    } else {
        (doubao_url(LIST_URL)?, json!({"campaign_group_code": group}))
    };
    let detail = cookie_request(client, url, cookie)
        .json(&payload)
        .send()
        .await
        .map_err(|error| format!("豆包签到任务查询失败：{error}"))?;
    if matches!(
        detail.status(),
        reqwest::StatusCode::UNAUTHORIZED
            | reqwest::StatusCode::FORBIDDEN
            | reqwest::StatusCode::FOUND
    ) {
        return Ok(QueryOutcome::Auth(
            "豆包登录已失效，请重新登录后再签到".into(),
        ));
    }
    let body: Value = detail
        .json()
        .await
        .map_err(|_| "豆包签到任务响应不是 JSON".to_string())?;
    if let Err(message) = check_business_code(&body) {
        return if is_auth_message(&message) {
            Ok(QueryOutcome::Auth(message))
        } else {
            Err(message)
        };
    }
    let mut tasks = Vec::new();
    collect_daily_tasks(&body, &mut tasks);
    match tasks.as_slice() {
        [true] => Ok(QueryOutcome::Checked),
        [false] => Ok(QueryOutcome::Unchecked),
        _ => Ok(QueryOutcome::NoTask),
    }
}

fn check_business_code(body: &Value) -> Result<(), String> {
    let code = body.get("code").and_then(Value::as_i64).unwrap_or(0);
    match code {
        0 => Ok(()),
        710012001 => Err("豆包登录已失效，请重新登录后再签到".into()),
        710022004 => Err("豆包账号需要人工验证（710022004），请先到官网完成验证".into()),
        other => Err(format!("豆包签到接口返回异常（code {other}）")),
    }
}

fn is_auth_message(message: &str) -> bool {
    message.contains("登录已失效") || message.contains("人工验证")
}

fn collect_daily_tasks(value: &Value, out: &mut Vec<bool>) {
    match value {
        Value::Object(map) => {
            if let Some(checked) = map
                .get("daily_checkin")
                .and_then(Value::as_object)
                .and_then(|check| check.get("checked_in_today"))
                .and_then(Value::as_bool)
            {
                out.push(checked);
            }
            for child in map.values() {
                collect_daily_tasks(child, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_daily_tasks(item, out);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// 浏览器签到（CDP）
// ---------------------------------------------------------------------------

struct BrowserOutcome {
    status: String,
    message: String,
    reward: Option<i64>,
    continuous_days: Option<i64>,
}

impl BrowserOutcome {
    fn new(status: &str, message: impl Into<String>) -> Self {
        Self {
            status: status.to_string(),
            message: message.into(),
            reward: None,
            continuous_days: None,
        }
    }

    fn failed(message: impl Into<String>) -> Self {
        Self::new(STATUS_FAILED, message)
    }
}

struct BrowserGuard {
    _child: tokio::process::Child,
    profile: PathBuf,
}

impl Drop for BrowserGuard {
    fn drop(&mut self) {
        let _ = self._child.start_kill();
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}

fn free_port() -> Result<u16, String> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|error| format!("分配调试端口失败：{error}"))?;
    listener
        .local_addr()
        .map(|addr| addr.port())
        .map_err(|error| format!("读取调试端口失败：{error}"))
}

async fn launch_browser() -> Result<(BrowserGuard, u16), String> {
    let Some(executable) = browser_executable() else {
        return Err("本机未找到 Chrome / Edge，无法执行浏览器签到".into());
    };
    let port = free_port()?;
    let profile = std::env::temp_dir().join(format!(
        "buddy-switch-doubao-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&profile)
        .map_err(|error| format!("创建临时浏览器目录失败：{error}"))?;
    let profile_arg = format!("--user-data-dir={}", profile.display());
    let remote_arg = format!("--remote-debugging-port={port}");
    let child = tokio::process::Command::new(&executable)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-background-networking",
            "--disable-sync",
            "--disable-default-apps",
            "--mute-audio",
            "--hide-scrollbars",
            "--window-size=1440,900",
            "--lang=zh-CN",
            &remote_arg,
            &profile_arg,
            "about:blank",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| format!("启动浏览器失败：{error}"))?;
    let guard = BrowserGuard {
        _child: child,
        profile,
    };
    Ok((guard, port))
}

async fn wait_devtools(port: u16) -> Result<String, String> {
    let client = http_client()?;
    let url = format!("http://127.0.0.1:{port}/json/version");
    for _ in 0..60 {
        if let Ok(response) = client.get(&url).send().await {
            if let Ok(body) = response.json::<Value>().await {
                if let Some(ws) = body.get("webSocketDebuggerUrl").and_then(Value::as_str) {
                    return Ok(ws.to_string());
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Err("浏览器调试端口没有就绪（可能被安全软件拦截）".into())
}

struct Cdp {
    ws: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    next_id: u64,
}

impl Cdp {
    async fn connect(url: &str) -> Result<Self, String> {
        let (ws, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|error| format!("连接浏览器调试端口失败：{error}"))?;
        Ok(Self { ws, next_id: 0 })
    }

    async fn command(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let mut payload = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            payload["sessionId"] = json!(session);
        }
        self.ws
            .send(Message::Text(payload.to_string().into()))
            .await
            .map_err(|error| format!("CDP {method} 发送失败：{error}"))?;
        loop {
            let message = tokio::time::timeout(Duration::from_secs(30), self.ws.next())
                .await
                .map_err(|_| format!("CDP {method} 超时"))?
                .ok_or_else(|| "浏览器调试连接已关闭".to_string())?
                .map_err(|error| format!("CDP 读取失败：{error}"))?;
            match message {
                Message::Text(text) => {
                    let value: Value = serde_json::from_str(text.as_ref())
                        .map_err(|error| format!("CDP 报文解析失败：{error}"))?;
                    if value.get("id").and_then(Value::as_u64) == Some(id) {
                        if let Some(error) = value.get("error") {
                            return Err(format!("CDP {method} 失败：{error}"));
                        }
                        return Ok(value.get("result").cloned().unwrap_or(Value::Null));
                    }
                }
                Message::Ping(data) => {
                    let _ = self.ws.send(Message::Pong(data)).await;
                }
                Message::Close(_) => return Err("浏览器调试连接被关闭".into()),
                _ => {}
            }
        }
    }

    async fn eval(&mut self, session: &str, expression: &str) -> Result<Value, String> {
        let result = self
            .command(
                Some(session),
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                    "awaitPromise": true,
                }),
            )
            .await?;
        Ok(result
            .pointer("/result/value")
            .cloned()
            .unwrap_or(Value::Null))
    }
}

const HOOK_SCRIPT: &str = r#"(() => {
  if (window.__buddyCheckinHooked) return true;
  window.__buddyCheckinHooked = true;
  window.__buddyCheckins = [];
  const record = (url, text) => {
    try { window.__buddyCheckins.push({url: String(url), body: String(text).slice(0, 4000)}); } catch (e) {}
  };
  const want = (url) => String(url).includes('/ug/campaign') || String(url).includes('landing/checkin');
  const originalFetch = window.fetch;
  if (originalFetch) {
    window.fetch = async function (...args) {
      const response = await originalFetch.apply(this, args);
      try {
        const input = args[0];
        const url = (input && input.url) || input;
        if (want(url)) {
          response.clone().text().then((text) => record(url, text)).catch(() => {});
        }
      } catch (e) {}
      return response;
    };
  }
  const originalOpen = XMLHttpRequest.prototype.open;
  const originalSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function (method, url, ...rest) {
    this.__buddyUrl = url;
    return originalOpen.call(this, method, url, ...rest);
  };
  XMLHttpRequest.prototype.send = function (...args) {
    this.addEventListener('load', () => {
      try {
        if (want(this.__buddyUrl)) record(this.__buddyUrl, this.responseText);
      } catch (e) {}
    });
    return originalSend.apply(this, args);
  };
  return true;
})()"#;

const CARD_SCRIPT: &str = r#"(() => {
  const roots = [document];
  for (let i = 0; i < roots.length; i++) {
    const root = roots[i];
    for (const element of root.querySelectorAll('*')) {
      if (element.shadowRoot) roots.push(element.shadowRoot);
    }
  }
  for (const root of roots) {
    const card = root.querySelector('[data-reward-code="daily_signin"]');
    if (!card) continue;
    if (card.getAttribute('data-checked') === 'true') return {state: 'checked'};
    const button = card.querySelector('[data-testid="reward-card-checkin-btn"],button');
    (button || card).click();
    return {state: 'clicked'};
  }
  const text = document.body ? document.body.innerText : '';
  if (text.includes('已签到') || text.includes('签到成功') || text.includes('已领取')) {
    return {state: 'checked'};
  }
  return {state: 'not-found', text: text.slice(0, 600)};
})()"#;

async fn browser_checkin(cookie: &str) -> BrowserOutcome {
    match browser_checkin_inner(cookie).await {
        Ok(outcome) => outcome,
        Err(message) => {
            if message.contains("未找到 Chrome / Edge") {
                BrowserOutcome::new(STATUS_UNAVAILABLE, message)
            } else {
                BrowserOutcome::failed(message)
            }
        }
    }
}

async fn browser_checkin_inner(cookie: &str) -> Result<BrowserOutcome, String> {
    let (_guard, port) = launch_browser().await?;
    let ws_url = wait_devtools(port).await?;
    let mut cdp = Cdp::connect(&ws_url).await?;

    let target = cdp
        .command(None, "Target.createTarget", json!({"url": "about:blank"}))
        .await?;
    let target_id = target
        .get("targetId")
        .and_then(Value::as_str)
        .ok_or("浏览器没有返回调试目标")?
        .to_string();
    let attached = cdp
        .command(
            None,
            "Target.attachToTarget",
            json!({"targetId": target_id, "flatten": true}),
        )
        .await?;
    let session = attached
        .get("sessionId")
        .and_then(Value::as_str)
        .ok_or("浏览器拒绝挂载调试会话")?
        .to_string();

    cdp.command(Some(&session), "Page.enable", json!({}))
        .await?;
    cdp.command(Some(&session), "Runtime.enable", json!({}))
        .await?;
    cdp.command(Some(&session), "Network.enable", json!({}))
        .await?;
    cdp.command(
        Some(&session),
        "Network.setUserAgentOverride",
        json!({
            "userAgent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36",
            "acceptLanguage": "zh-CN,zh;q=0.9",
            "platform": "Win32",
        }),
    )
    .await?;

    for (name, value) in parse_cookie_pairs(cookie) {
        let _ = cdp
            .command(
                Some(&session),
                "Network.setCookie",
                json!({
                    "name": name,
                    "value": value,
                    "domain": ".doubao.com",
                    "path": "/",
                    "secure": true,
                }),
            )
            .await;
    }

    cdp.command(
        Some(&session),
        "Page.navigate",
        json!({"url": ACTIVITY_URL}),
    )
    .await?;

    // 等页面加载完（readyState=complete），再等卡片渲染。
    let mut ready = false;
    for _ in 0..READY_TIMEOUT.as_secs() {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let state = cdp
            .eval(&session, "document.readyState")
            .await
            .unwrap_or(Value::Null);
        if state.as_str() == Some("complete") {
            ready = true;
            break;
        }
    }
    if !ready {
        return Ok(BrowserOutcome::failed(
            "活动页加载超时，请检查网络或稍后重试",
        ));
    }
    tokio::time::sleep(Duration::from_secs(2)).await;

    let page = cdp
        .eval(
            &session,
            "({url: location.href, text: (document.body ? document.body.innerText : '').slice(0, 1500)})",
        )
        .await
        .unwrap_or(Value::Null);
    let url = page.get("url").and_then(Value::as_str).unwrap_or("");
    let text = page.get("text").and_then(Value::as_str).unwrap_or("");
    if url.contains("/login") || text.contains("扫码登录") || text.contains("验证码登录") {
        return Ok(BrowserOutcome::new(
            STATUS_AUTH,
            "豆包登录已失效，请重新登录后再签到",
        ));
    }

    let _ = cdp.eval(&session, HOOK_SCRIPT).await;

    // 等签到卡片出现（活动页是异步渲染的，最多 READY_TIMEOUT 秒）。
    let mut clicked = false;
    let mut card_text = String::new();
    for _ in 0..READY_TIMEOUT.as_secs() {
        let state = cdp.eval(&session, CARD_SCRIPT).await.unwrap_or(Value::Null);
        match state.get("state").and_then(Value::as_str) {
            Some("checked") => return Ok(BrowserOutcome::new(STATUS_DONE, "活动页显示今日已签到")),
            Some("clicked") => {
                clicked = true;
                break;
            }
            _ => {
                card_text = state
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
    if !clicked {
        if card_text.contains("暂无活动") || card_text.contains("活动已结束") {
            return Ok(BrowserOutcome::new(
                STATUS_INACTIVE,
                "活动页没有可用的签到任务",
            ));
        }
        if card_text.contains("登录") {
            return Ok(BrowserOutcome::new(
                STATUS_AUTH,
                "豆包登录已失效，请重新登录后再签到",
            ));
        }
        return Ok(BrowserOutcome::new(
            STATUS_INACTIVE,
            "活动页没有找到签到卡片（可能活动已下线）",
        ));
    }

    // 点击后：优先读页面 hook 到的回执，其次读卡片的 checked 状态。
    let deadline = tokio::time::Instant::now() + CLAIM_TIMEOUT;
    let mut last_message = String::from("已点击签到，等待上游回执");
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let captured = cdp
            .eval(&session, "window.__buddyCheckins || []")
            .await
            .unwrap_or(Value::Null);
        if let Some(rows) = captured.as_array() {
            for row in rows {
                let body = row.get("body").and_then(Value::as_str).unwrap_or("");
                if let Ok(value) = serde_json::from_str::<Value>(body) {
                    if let Some(outcome) = outcome_from_payload(&value) {
                        return Ok(outcome);
                    }
                }
            }
        }
        let state = cdp.eval(&session, CARD_SCRIPT).await.unwrap_or(Value::Null);
        match state.get("state").and_then(Value::as_str) {
            Some("checked") => {
                return Ok(BrowserOutcome::new(
                    STATUS_CLAIMED,
                    "签到成功（活动页已显示已签到）",
                ))
            }
            _ => {
                last_message = state
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
                    .map(|text| {
                        if text.contains("请先登录") || text.contains("登录后") {
                            "豆包登录已失效，请重新登录后再签到".to_string()
                        } else {
                            "已点击签到，等待上游回执".to_string()
                        }
                    })
                    .unwrap_or(last_message);
            }
        }
    }
    let _ = _guard;
    if last_message.contains("登录") {
        return Ok(BrowserOutcome::new(STATUS_AUTH, last_message));
    }
    Ok(BrowserOutcome::new(STATUS_PENDING, last_message))
}

fn parse_cookie_pairs(cookie: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for part in cookie.split(';') {
        let Some((name, value)) = part.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let value = value.trim();
        if name.is_empty() || name.starts_with("__Host-") || name.starts_with("__Secure-") {
            continue;
        }
        pairs.push((name.to_string(), value.to_string()));
    }
    pairs
}

fn outcome_from_payload(value: &Value) -> Option<BrowserOutcome> {
    // `data.claim_result` 有三种形状：数字、`{claim_result: n}`、以及不存在。
    // 参考实现只认第一种，但活动页不同版本都出现过，这里统一归一化。
    let claim_result = value.pointer("/data/claim_result").and_then(|data| {
        data.as_i64()
            .or_else(|| data.get("claim_result").and_then(Value::as_i64))
    });
    if let Some(result) = claim_result {
        let reward = find_number(value, "reward_amount");
        let continuous = find_number(value, "continuous_days");
        return Some(match result {
            1 => BrowserOutcome {
                status: STATUS_CLAIMED.into(),
                message: "签到成功".into(),
                reward,
                continuous_days: continuous,
            },
            2 => BrowserOutcome {
                status: STATUS_DONE.into(),
                message: "今日已签到".into(),
                reward,
                continuous_days: continuous,
            },
            3 => BrowserOutcome::new(STATUS_INELIGIBLE, "本次签到没有资格或活动未开始"),
            _ => BrowserOutcome::failed("签到领取失败，可稍后重试"),
        });
    }
    let code = value.get("code").and_then(Value::as_i64).unwrap_or(0);
    let message = value
        .get("message")
        .or_else(|| value.get("msg"))
        .and_then(Value::as_str)
        .unwrap_or("");
    match code {
        0 if value.get("data").is_some() => Some(BrowserOutcome {
            status: STATUS_CLAIMED.into(),
            message: "签到成功".into(),
            reward: find_number(value, "reward_amount"),
            continuous_days: find_number(value, "continuous_days"),
        }),
        710022004 => Some(BrowserOutcome::new(
            STATUS_AUTH,
            "豆包账号需要人工验证（710022004），请先到官网完成验证",
        )),
        710012001 => Some(BrowserOutcome::new(
            STATUS_AUTH,
            "豆包登录已失效，请重新登录后再签到",
        )),
        _ if message.contains("已签到") || message.contains("已领取") => {
            Some(BrowserOutcome::new(STATUS_DONE, "今日已签到"))
        }
        _ if message.contains("无资格") || message.contains("未开始") => {
            Some(BrowserOutcome::new(STATUS_INELIGIBLE, message.to_string()))
        }
        _ => None,
    }
}

fn find_number(value: &Value, key: &str) -> Option<i64> {
    match value {
        Value::Object(map) => {
            if let Some(number) = map.get(key) {
                if let Some(number) = number.as_i64() {
                    return Some(number);
                }
                if let Some(number) = number.as_str().and_then(|text| text.parse().ok()) {
                    return Some(number);
                }
            }
            map.values().find_map(|child| find_number(child, key))
        }
        Value::Array(items) => items.iter().find_map(|child| find_number(child, key)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// 定时调度（两宿主共用）
// ---------------------------------------------------------------------------

fn tick_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

static SCHEDULER_STARTED: AtomicBool = AtomicBool::new(false);

/// 启动签到调度循环（幂等）。桌面端与 server 都在启动时调用。
///
/// 为什么不做进 core 的 `background::TASKS`：那张表是「产品线 × 任务种类」，
/// 外部积分平台（豆包等）不是 `Product`；硬塞一个产品会污染 scope 体系。
/// 但「登记即执行」的教训仍然成立，故这里用**两宿主都调用**的显式入口 +
/// core 侧源码护栏测试（`both_hosts_start_external_checkin_scheduler`）守住。
pub fn ensure_scheduler() {
    if SCHEDULER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    tokio::spawn(async move {
        // 稍等 30 秒再首跑：避开应用启动时的账号库迁移 / 更新检查高峰。
        tokio::time::sleep(Duration::from_secs(30)).await;
        loop {
            let _ = tick().await;
            tokio::time::sleep(TICK_INTERVAL).await;
        }
    });
}

/// 一轮调度：到点的自动签到 + 待复查结果。
pub async fn tick() -> Result<(), String> {
    let _guard = tick_lock().try_lock();
    let Ok(_guard) = _guard else {
        return Ok(());
    };
    // 小浣熊 / Loomy 是纯 HTTP 签到，不依赖豆包账号，必须在豆包分支为空时也照常调度。
    let _ = super::external_platform_checkin::tick("raccoon").await;
    let _ = super::external_platform_checkin::tick("loomy").await;
    let accounts = external_credits::gateway_accounts(PROVIDER)?;
    if accounts.is_empty() {
        return Ok(());
    }
    let store = load_store()?;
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
            .filter(|attempt| attempt.day == today)
            .cloned();
        // 1) 点击后等待结算的复查（只读，不开浏览器）。
        if let Some(attempt) = &attempt {
            if attempt.claimed_today
                && matches!(attempt.status.as_str(), STATUS_SUBMITTING | STATUS_PENDING)
                && attempt.rechecks < RECHECK_LIMIT
                && now.saturating_sub(attempt.at) >= RECHECK_DELAY_MS
            {
                let _ = checkin(&account.id, "recheck").await;
                continue;
            }
        }
        // 2) 定时签到（用户必须显式打开该账号的自动签到）。
        //    每个自然日只自动尝试一次：失败/无资格不每 25 秒重开浏览器，
        //    需要重来时由用户点「手动重试」。
        let should_run = account.auto_checkin && due && attempt.is_none();
        if should_run {
            let _ = checkin(&account.id, "schedule").await;
            // 一个账号一个浏览器实例，串行跑，避免同时拉起多个无头浏览器。
        }
    }
    // 记录本次调度心跳。
    {
        let _guard = lock_store();
        let mut store = load_store()?;
        store.last_run_at = Some(now);
        save_store(&mut store)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, Timelike};

    #[test]
    fn schedule_time_accepts_only_valid_hh_mm() {
        assert_eq!(parse_hm("09:30"), Some((9, 30)));
        assert_eq!(parse_hm("23:59"), Some((23, 59)));
        assert_eq!(parse_hm("24:00"), None);
        assert_eq!(parse_hm("9:30"), Some((9, 30)));
        assert_eq!(parse_hm("0930"), None);
        assert_eq!(parse_hm("09:60"), None);
    }

    #[test]
    fn scheduled_today_is_none_before_the_time() {
        let now =
            cst::cst_hm_ms(chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap(), 8, 0).unwrap();
        assert!(scheduled_today_ms("09:30", now).is_none());
        assert!(scheduled_today_ms("07:30", now).is_some());
        assert_eq!(
            next_fire_ms("09:30", now),
            cst::cst_hm_ms(
                chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap(),
                9,
                30
            )
        );
    }

    #[test]
    fn daily_task_collection_counts_checked_flags() {
        let body = json!({"data":{"campaigns":[
            {"daily_checkin":{"checked_in_today":false}},
            {"daily_checkin":{"checked_in_today":true}}
        ]}});
        let mut tasks = Vec::new();
        collect_daily_tasks(&body, &mut tasks);
        assert_eq!(tasks, vec![false, true]);
    }

    #[test]
    fn claim_payload_maps_to_reference_state_machine() {
        let claimed = outcome_from_payload(
            &json!({"code":0,"data":{"claim_result":1,"reward_amount":120,"continuous_days":3}}),
        )
        .unwrap();
        assert_eq!(claimed.status, STATUS_CLAIMED);
        assert_eq!(claimed.reward, Some(120));
        assert_eq!(claimed.continuous_days, Some(3));

        let already = outcome_from_payload(&json!({"code":0,"data":{"claim_result":2}})).unwrap();
        assert_eq!(already.status, STATUS_DONE);

        let ineligible =
            outcome_from_payload(&json!({"code":0,"data":{"claim_result":3}})).unwrap();
        assert_eq!(ineligible.status, STATUS_INELIGIBLE);

        let verification =
            outcome_from_payload(&json!({"code":710022004,"message":"需要验证"})).unwrap();
        assert_eq!(verification.status, STATUS_AUTH);
        assert!(verification.message.contains("人工验证"));
    }

    #[test]
    fn cookie_session_detection_requires_sessionid() {
        assert!(cookie_has_session("foo=1; sessionid=abc"));
        assert!(cookie_has_session("sessionid_ss=abc; foo=1"));
        assert!(!cookie_has_session("foo=1; sessionid_ss="));
        assert!(!cookie_has_session("sessionid"));
    }

    #[test]
    fn cookie_pairs_skip_host_prefixed_names() {
        let pairs = parse_cookie_pairs("a=1; __Host-x=2; b=3=4");
        assert_eq!(
            pairs,
            vec![("a".into(), "1".into()), ("b".into(), "3=4".into())]
        );
    }

    /// 两宿主都要启动签到调度（否则「设置页开了自动签到但后台从不跑」）。
    #[test]
    fn both_hosts_start_external_checkin_scheduler() {
        for path in [
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../src-tauri/src/lib.rs"),
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../crates/buddy-switch-server/src/main.rs"
            ),
        ] {
            let source = std::fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("读不到 {path}: {error}"));
            assert!(
                source.contains("external_doubao_checkin::ensure_scheduler()"),
                "{path} 没有启动豆包签到调度 —— 设置页的「自动签到」会变成假控件"
            );
        }
    }

    /// `Datelike` / `Timelike` 被上面的 date/month 计算间接需要，留一个编译期锚点
    /// 以便日后重构时不会因为「未使用 import」而误解依赖关系。
    #[test]
    fn cst_date_round_trips() {
        let now =
            cst::cst_hm_ms(chrono::NaiveDate::from_ymd_opt(2026, 1, 2).unwrap(), 3, 4).unwrap();
        let date = cst::cst_date(now);
        assert_eq!(date.day(), 2);
        assert_eq!(cst::cst_datetime(now).hour(), 3);
    }
}
