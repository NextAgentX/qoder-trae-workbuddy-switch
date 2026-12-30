//! 用户主动添加的第三方积分来源（豆包、Loomy、商汤小浣熊）。
//!
//! 这些服务不是 WorkBuddy Switch 的可切换客户端平台；本模块只保管用户提供的会话，
//! 查询余额并把脱敏结果呈现在「用量 → 积分」。凭据文件沿用本仓 owner-only 原子写入。

use chrono::{DateTime, Utc};
use reqwest::{header, Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use super::config::{atomic_write, ensure_private_dir, store_dir};
use super::cst;

const FILE_NAME: &str = "external_credit_accounts.json";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const DOUBAO_DETAIL: &str = "https://www.doubao.com/alice/ug/campaign/v3/detail/";
/// 豆包凭据被拒（HTTP 401/403/302 或业务码 710012001）时的统一文案。
/// `is_credential_rejected` 靠其中「登录凭据已失效」子串识别，决定**不落库**。
const DOUBAO_CREDENTIAL_INVALID_MESSAGE: &str = "豆包登录凭据已失效，请重新添加 Cookie";
/// 旧版「从本机客户端导入」写死的账号名。**只有恰好等于它的账号**才会被上游用户名
/// 替换（见 [`is_doubao_placeholder_name`]）：用户自己改过的名字一律不动。
pub const DOUBAO_LOCAL_PLACEHOLDER: &str = "豆包（本机客户端）";
/// 旧版「网页登录」写死的账号名，回填口径同上。
pub const DOUBAO_WEB_PLACEHOLDER: &str = "豆包（网页登录）";
/// 豆包账号资料的 SSR 页面：会话有效时，首屏 HTML 内联的 `window._ROUTER_DATA`
/// 里带着当前登录账号的 `name` / `screen_name` / 脱敏手机号。
const DOUBAO_CHAT_URL: &str = "https://www.doubao.com/chat/";
/// 官方客户端积分详情使用的汇总接口（与客户端左下角「永久 / 今日签到剩余」同源）。
pub const LOOMY_POINTS_SUMMARY_URL: &str =
    "https://loomy.xunfei.cn/api/workspace/auth/points-summary";
const RACCOON_BALANCE: &str = "https://xiaohuanxiong.com/api/web/points/v1/balance";
const RACCOON_USER_INFO: &str = "https://xiaohuanxiong.com/api/web/auth/v1/user_info";
/// 早期本机导入未取到 JWT sub 时使用的占位名。
pub const RACCOON_LOCAL_PLACEHOLDER: &str = "小浣熊（本机客户端）";
const RACCOON_BILLS: &str = "https://xiaohuanxiong.com/api/web/points/v2/bills";
const RACCOON_REFRESH: &str = "https://xiaohuanxiong.com/api/web/auth/v1/refresh";
const RACCOON_BILL_MAX_PAGES: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DailyConsumption {
    day: String,
    #[serde(default)]
    consumed: Option<f64>,
    updated_at: i64,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Account {
    pub(crate) id: String,
    pub(crate) provider: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) credential: String,
    #[serde(default)]
    pub(crate) refresh_credential: String,
    #[serde(default)]
    pub(crate) remaining: Option<f64>,
    #[serde(default)]
    pub(crate) daily_remaining: Option<f64>,
    /// 小浣熊官方积分流水的当日消耗快照；跨日后不得作为今日值展示。
    #[serde(default)]
    daily_consumption: Option<DailyConsumption>,
    #[serde(default)]
    pub(crate) updated_at: Option<i64>,
    #[serde(default)]
    pub(crate) last_error: Option<String>,

    // ---- 账号治理（对齐 magpie-doubao-egg 的账号状态机） ----
    /// 是否参与网关选号 / 自动签到。旧数据没有该字段 ⇒ 默认 `true`，
    /// 不能因为升级把用户已有账号静默停用。
    #[serde(default = "default_enabled")]
    pub(crate) enabled: bool,
    /// `ready` / `needs_login` / `needs_verification` / `rate_limited`。
    /// 空串（旧数据）等价于 `ready`。
    #[serde(default)]
    pub(crate) state: String,
    /// 最近一次上游业务码（如 710022004 人工验证、710012001 登录失效）。
    #[serde(default)]
    pub(crate) upstream_code: Option<i64>,
    /// 最近一次失败时刻（毫秒）。`rate_limited` 用它做短冷却。
    #[serde(default)]
    pub(crate) failure_at: Option<i64>,
    /// 上游返回的 request id，便于用户带着它去找官方客服。
    #[serde(default)]
    pub(crate) last_request_id: Option<String>,
    /// 用户点过「我已人工验证」：允许账号**单次**试跑，成功后自动恢复 `ready`。
    #[serde(default)]
    pub(crate) verification_restored: bool,
    /// 该账号是否参与每日自动签到（默认关：签到会替用户去领东西，必须显式打开）。
    #[serde(default)]
    pub(crate) auto_checkin: bool,
    /// 软删除时刻（毫秒）。`None` = 活跃账号；`Some` = 在回收站里，
    /// 不参与列表 / 网关 / 刷新 / 导出，只能恢复或彻底删除。
    #[serde(default)]
    pub(crate) deleted_at: Option<i64>,
}

fn default_enabled() -> bool {
    true
}

/// 回收站保留 30 天（与 WorkBuddy 账号回收站同口径）。
const TRASH_RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// 清掉超过保留期的软删除账号。返回是否发生了删除（调用方决定是否写盘）。
fn purge_expired_trash(store: &mut Store) -> bool {
    let cutoff = Utc::now().timestamp_millis() - TRASH_RETENTION_MS;
    let before = store.accounts.len();
    store
        .accounts
        .retain(|account| account.deleted_at.is_none_or(|at| at >= cutoff));
    before != store.accounts.len()
}

impl Account {
    /// 状态归一化：旧数据的空串按 `ready` 处理。
    pub(crate) fn normalized_state(&self) -> &str {
        if self.state.is_empty() {
            "ready"
        } else {
            self.state.as_str()
        }
    }
}

/// 限流账号的短冷却：5 分钟。与「人工验证」不同，限流会自己恢复。
pub const RATE_LIMIT_COOLDOWN_MS: i64 = 5 * 60 * 1000;

/// 某个账号当前是否可被网关选中（供 gateway crate 使用）。
///
/// - 用户手动停用 ⇒ 永不选；
/// - 登录失效 / 待人工验证 ⇒ 选它只会再撞一次同一堵墙（且豆包会把整个账号
///   标成待验证），必须等用户处理；
/// - 限流 ⇒ 冷却 5 分钟，超时自动放行。
pub fn gateway_account_routable(account: &GatewayAccount, now_ms: i64) -> bool {
    if !account.enabled {
        return false;
    }
    match account.state.as_str() {
        "needs_login" => false,
        "needs_verification" => account.verification_restored,
        "rate_limited" => account
            .failure_at
            .is_none_or(|at| now_ms.saturating_sub(at) >= RATE_LIMIT_COOLDOWN_MS),
        _ => true,
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    accounts: Vec<Account>,
}

/// Gateway-only credential view. This type is deliberately not used in API
/// responses: credentials stay inside the local gateway process.
#[derive(Debug, Clone)]
pub struct GatewayAccount {
    pub id: String,
    pub provider: String,
    pub name: String,
    pub credential: String,
    pub refresh_credential: String,
    pub enabled: bool,
    pub state: String,
    pub failure_at: Option<i64>,
    pub verification_restored: bool,
    pub auto_checkin: bool,
}

/// Read credentials for one provider for the local gateway router.
///
/// This is separate from `list_accounts_for`, whose serialized response is
/// explicitly credential-free.
pub fn gateway_accounts(provider: &str) -> Result<Vec<GatewayAccount>, String> {
    provider_label(provider).ok_or("暂不支持该积分来源")?;
    let mut store = load_store()?;
    if purge_expired_trash(&mut store) {
        save_store(&store)?;
    }
    Ok(store
        .accounts
        .into_iter()
        .filter(|account| account.provider == provider)
        .filter(|account| account.deleted_at.is_none())
        .map(|account| {
            let state = account.normalized_state().to_string();
            GatewayAccount {
                id: account.id,
                provider: account.provider,
                name: account.name,
                credential: account.credential,
                refresh_credential: account.refresh_credential,
                enabled: account.enabled,
                state,
                failure_at: account.failure_at,
                verification_restored: account.verification_restored,
                auto_checkin: account.auto_checkin,
            }
        })
        .collect())
}

fn file_path() -> PathBuf {
    store_dir().join(FILE_NAME)
}

/// 串行化「读盘 → 改 → 写盘」。`refresh_provider` 会在两步之间 await 上游十几秒，
/// 期间页面仍可添加/删除账号；没有这把锁，后写的一方会静默覆盖前一方。
fn store_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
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
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("读取第三方积分账号失败：{error}"))?;
    serde_json::from_str(&text).map_err(|error| format!("解析第三方积分账号失败：{error}"))
}

fn save_store(store: &Store) -> Result<(), String> {
    ensure_private_dir(&store_dir()).map_err(|error| format!("创建积分数据目录失败：{error}"))?;
    let text = serde_json::to_string_pretty(store)
        .map_err(|error| format!("序列化第三方积分账号失败：{error}"))?;
    atomic_write(&file_path(), &text).map_err(|error| format!("保存第三方积分账号失败：{error}"))
}

fn provider_label(provider: &str) -> Option<&'static str> {
    match provider {
        "doubao" => Some("豆包"),
        "loomy" => Some("Loomy"),
        "raccoon" => Some("商汤小浣熊"),
        // MiniMax Code 网页版（feat/minimax-web）：凭据是 JSON blob
        // {"token","uuid","deviceId","userId"}（见 `add_account` 的 minimax 分支）。
        "minimax" => Some("MiniMax Code"),
        _ => None,
    }
}

fn raccoon_today() -> String {
    cst::cst_date_str(Utc::now().timestamp_millis())
}

/// 只暴露今天的官方消耗快照；失败与未采集都保持未知，不能回落为 0。
fn daily_consumption_snapshot(account: &Account) -> (Option<f64>, Option<i64>, Option<String>) {
    let today = raccoon_today();
    account
        .daily_consumption
        .as_ref()
        .filter(|snapshot| snapshot.day == today)
        .map(|snapshot| {
            (
                snapshot.consumed,
                Some(snapshot.updated_at),
                snapshot.error.clone(),
            )
        })
        .unwrap_or_default()
}

/// 返回不包含任何凭据的账号列表与最后一次余额快照。
pub fn list_accounts() -> Result<Value, String> {
    list_accounts_for(None)
}

pub fn list_accounts_for(provider: Option<&str>) -> Result<Value, String> {
    if let Some(provider) = provider {
        provider_label(provider).ok_or("暂不支持该积分来源")?;
    }
    let store = load_store()?;
    let mut store = store;
    if purge_expired_trash(&mut store) {
        save_store(&store)?;
    }
    Ok(json!({
        "accounts": store.accounts.iter()
            .filter(|account| provider.is_none_or(|provider| account.provider == provider))
            .filter(|account| account.deleted_at.is_none())
            .map(|account| {
                let (daily_consumed, daily_consumed_at, daily_consumed_error) =
                    daily_consumption_snapshot(account);
                json!({
                    "id": account.id,
                    "provider": account.provider,
                    "name": account.name,
                    "remaining": account.remaining,
                    "dailyRemaining": account.daily_remaining,
                    "dailyConsumed": daily_consumed,
                    "dailyConsumedAt": daily_consumed_at,
                    "dailyConsumedError": daily_consumed_error,
                    "unit": match account.provider.as_str() { "doubao" => "额度", _ => "积分" },
                    "updatedAt": account.updated_at,
                    "error": account.last_error,
                    "enabled": account.enabled,
                    "state": account.normalized_state(),
                    "upstreamCode": account.upstream_code,
                    "failureAt": account.failure_at,
                    "lastRequestId": account.last_request_id,
                    "verificationRestored": account.verification_restored,
                    "autoCheckin": account.auto_checkin,
                })
            }).collect::<Vec<_>>(),
    }))
}

/// 归一化并校验 MiniMax 网页凭据（四字段齐全、`userId` 为纯数字），返回规范 JSON blob。
///
/// 「粘贴/导入」与「登录收割」两条入库路径共用这一份校验：少一个字段或拿别名 id
/// 入库都会让网关稳定拿到坏凭据，必须在这里挡住。
fn normalize_minimax_credential(credential: &str) -> Result<String, String> {
    let value: serde_json::Value = serde_json::from_str(credential)
        .map_err(|_| "MiniMax 凭据应为 JSON（含 token / uuid / deviceId / userId）".to_string())?;
    let get = |key: &str| value[key].as_str().unwrap_or_default().trim().to_string();
    let blob = serde_json::json!({
        "token": get("token"),
        "uuid": get("uuid"),
        "deviceId": get("deviceId"),
        "userId": get("userId"),
    });
    let complete = ["token", "uuid", "deviceId", "userId"]
        .iter()
        .all(|key| !blob[key].as_str().unwrap_or_default().is_empty());
    if !complete {
        return Err("MiniMax 凭据字段不全：token / uuid / deviceId / userId 均必填".into());
    }
    let user_id = blob["userId"].as_str().unwrap_or_default();
    if user_id.is_empty() || !user_id.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(
            "MiniMax 凭据的 userId 应为纯数字（user_detail_agent.realUserID），不能填别名 id"
                .into(),
        );
    }
    Ok(blob.to_string())
}

/// 添加一条第三方账号。`credential` 是 Doubao Cookie、Loomy session 或小浣熊 token/Cookie；
/// 小浣熊可选提供旧版 refresh token。账号原文不会从查询接口返回。
pub fn add_account(
    provider: &str,
    name: &str,
    credential: &str,
    refresh_credential: Option<&str>,
) -> Result<Value, String> {
    let provider = provider.trim().to_ascii_lowercase();
    let label = provider_label(&provider).ok_or("暂不支持该积分来源")?;
    let credential = credential.trim();
    let mut credential = credential.to_string();
    let mut refresh_credential = refresh_credential.unwrap_or_default().trim().to_string();
    if provider == "doubao" {
        credential = strip_header_prefix(&credential, "cookie").to_string();
    }
    if provider == "raccoon" {
        /* 整段 Cookie 里两个键都可能出现，独立各取一次 —— 只取第一个命中会把
        `raccoon_refresh_token` 丢掉。 */
        let token =
            raccoon_cookie_pair(&credential, "xhx_token").map(|(_, value)| value.to_string());
        let refresh = raccoon_cookie_pair(&credential, "raccoon_refresh_token")
            .map(|(_, value)| value.to_string());
        if token.is_some() || refresh.is_some() {
            match token {
                Some(value) => credential = value,
                None => credential.clear(),
            }
            if refresh_credential.is_empty() {
                if let Some(value) = refresh {
                    refresh_credential = value;
                }
            }
        } else if let Some(token) = credential.strip_prefix("Bearer ") {
            credential = token.trim().to_string();
        }
    }
    if provider == "minimax" {
        // MiniMax：凭据必须是含 token/uuid/deviceId/userId 的 JSON——
        // 网关上游四个字段都要用，缺一不可（在这里验，不把半个凭据放进库）。
        credential = normalize_minimax_credential(&credential)?;
    }
    if credential.is_empty() && !(provider == "raccoon" && !refresh_credential.is_empty()) {
        return Err("凭据不能为空".into());
    }
    let _guard = lock_store();
    let mut store = load_store()?;

    /* 同一凭据曾在回收站里 ⇒ 直接恢复，不再插入一条新账号。
    否则「删除 → 重新添加」会在账号库留下两条同凭据记录（一条活跃、一条回收站）。 */
    if !credential.is_empty() {
        if let Some(existing) = store.accounts.iter_mut().find(|account| {
            account.provider == provider
                && account.credential == credential
                && account.deleted_at.is_some()
        }) {
            let id = existing.id.clone();
            existing.deleted_at = None;
            if !name.trim().is_empty() {
                existing.name = name.trim().to_string();
            }
            if !refresh_credential.is_empty() {
                existing.refresh_credential = refresh_credential;
            }
            save_store(&store)?;
            return Ok(json!({ "id": id, "restored": true }));
        }
    }

    let id = uuid::Uuid::new_v4().to_string();
    let account = Account {
        id: id.clone(),
        provider,
        name: if name.trim().is_empty() {
            label.to_string()
        } else {
            name.trim().to_string()
        },
        credential,
        refresh_credential,
        remaining: None,
        daily_remaining: None,
        daily_consumption: None,
        updated_at: None,
        last_error: None,
        enabled: true,
        state: String::new(),
        upstream_code: None,
        failure_at: None,
        last_request_id: None,
        verification_restored: false,
        auto_checkin: false,
        deleted_at: None,
    };
    store.accounts.push(account);
    save_store(&store)?;
    Ok(json!({ "id": id }))
}

pub fn remove_account(account_id: &str) -> Result<Value, String> {
    remove_account_for(account_id, None)
}

/// 导出用：返回**含凭据**的账号记录（`provider` / `name` / `credential` / `refreshCredential`）。
///
/// 这是「给自己 / 换机」的产物（与主平台的 `accounts_export` 同语义）。
/// 凭据形状由 [`super::external_accounts_backup`] 独占定义，导出与导入**共用**它，
/// 免得「导出用 A 的形状、导入认 B 的形状」这种漂移。
pub(crate) fn export_records(
    provider: Option<&str>,
    account_ids: &[String],
) -> Result<Vec<Value>, String> {
    let store = load_store()?;
    Ok(store
        .accounts
        .iter()
        .filter(|account| provider.is_none_or(|provider| account.provider == provider))
        .filter(|account| account.deleted_at.is_none())
        .filter(|account| account_ids.is_empty() || account_ids.iter().any(|id| id == &account.id))
        .map(super::external_accounts_backup::export_record)
        .collect())
}

/// 按「同 provider + 同凭据」 upsert 一条账号。
///
/// 返回 `true` = 新增**或从回收站恢复**，`false` = 命中既有活跃记录
/// （只更新名称，不重复添加）。
///
/// ## 为什么按凭据而不是按 id 去重
///
/// 导入文件里的 `id` 是**导出那台机器的本地 id**，换机后毫无意义；
/// 凭据才是账号真正的身份。用 id 去重会导致「换机导入 = 凭空多出 N 个副本」。
pub(crate) fn upsert_account(
    provider: &str,
    name: &str,
    credential: &str,
    refresh_credential: &str,
) -> Result<bool, String> {
    upsert_account_entry(provider, name, credential, refresh_credential).map(|(_, created)| created)
}

/// [`upsert_account`] 的详细形态：额外返回账号 id（调用方要拿它做后续操作）。
///
/// 从 `src-tauri` 的登录收割路径也要调用 ⇒ `pub`（跨 crate）。
pub fn upsert_account_entry(
    provider: &str,
    name: &str,
    credential: &str,
    refresh_credential: &str,
) -> Result<(String, bool), String> {
    let provider = provider.trim().to_ascii_lowercase();
    provider_label(&provider).ok_or("暂不支持该积分来源")?;
    let credential = credential.trim();
    if credential.is_empty() {
        return Err("凭据不能为空".into());
    }
    upsert_account_entry_inner(&provider, name, credential, refresh_credential, false)
        .map(|(id, created, _)| (id, created))
}

/// 小浣熊本机导入专用：资料可用时纠正旧占位名，但绝不覆盖用户自定义名称。
pub fn upsert_raccoon_import_entry(
    name: &str,
    credential: &str,
    refresh_credential: &str,
) -> Result<(String, bool, String), String> {
    upsert_account_entry_inner("raccoon", name, credential, refresh_credential, true)
}

fn upsert_account_entry_inner(
    provider: &str,
    name: &str,
    credential: &str,
    refresh_credential: &str,
    preserve_raccoon_custom_name: bool,
) -> Result<(String, bool, String), String> {
    let provider = provider.trim().to_ascii_lowercase();
    provider_label(&provider).ok_or("暂不支持该积分来源")?;
    let credential = credential.trim();
    if credential.is_empty() {
        return Err("凭据不能为空".into());
    }
    /* MiniMax：登录收割 / 备份导入也走同一份归一化与校验，否则会绕过
    `add_account` 的四字段 + 纯数字 userId 校验，把坏 blob 写进账号库。 */
    let credential = if provider == "minimax" {
        normalize_minimax_credential(credential)?
    } else {
        credential.to_string()
    };
    let _guard = lock_store();
    let mut store = load_store()?;
    if let Some(existing) = store
        .accounts
        .iter_mut()
        .find(|account| account.provider == provider && account.credential == credential)
    {
        // 命中既有账号：只更新名称（用户可能在新机器上改过名字）。
        // 凭据相同 ⇒ 不动余额快照，下一次刷新自然会覆盖。
        // 若该账号在回收站里，重新添加同一凭据视为「恢复」——否则用户会看到
        // 「添加成功但列表里没有」的鬼故事。
        let id = existing.id.clone();
        /* 回收站里的同凭据账号被重新添加 / 导入 ⇒ 视为**新导入**（恢复），
        否则备份往返测试与用户看到的「导入成功」计数会不一致。 */
        let restored = existing.deleted_at.is_some();
        let mut changed = false;
        if restored {
            existing.deleted_at = None;
            changed = true;
        }
        let trimmed = name.trim();
        if !trimmed.is_empty()
            && trimmed != existing.name
            && (!preserve_raccoon_custom_name
                || is_raccoon_placeholder_name(&existing.name, &credential))
        {
            existing.name = trimmed.to_string();
            changed = true;
        }
        let stored_name = existing.name.clone();
        if changed {
            save_store(&store)?;
        }
        return Ok((id, restored, stored_name));
    }
    let label = provider_label(&provider).unwrap_or_default();
    let id = uuid::Uuid::new_v4().to_string();
    store.accounts.push(Account {
        id: id.clone(),
        provider,
        name: if name.trim().is_empty() {
            label.to_string()
        } else {
            name.trim().to_string()
        },
        credential,
        refresh_credential: refresh_credential.trim().to_string(),
        remaining: None,
        daily_remaining: None,
        daily_consumption: None,
        updated_at: None,
        last_error: None,
        enabled: true,
        state: String::new(),
        upstream_code: None,
        failure_at: None,
        last_request_id: None,
        verification_restored: false,
        auto_checkin: false,
        deleted_at: None,
    });
    save_store(&store)?;
    let stored_name = store.accounts.last().expect("刚插入的账号").name.clone();
    Ok((id, true, stored_name))
}

/// 软删除：移入回收站，保留凭据与余额快照，等待用户恢复或彻底删除。
pub fn remove_account_for(account_id: &str, provider: Option<&str>) -> Result<Value, String> {
    if let Some(provider) = provider {
        provider_label(provider).ok_or("暂不支持该积分来源")?;
    }
    let _guard = lock_store();
    let mut store = load_store()?;
    let account = store
        .accounts
        .iter_mut()
        .find(|account| {
            account.id == account_id && provider.is_none_or(|provider| account.provider == provider)
        })
        .ok_or("第三方积分账号不存在")?;
    if account.deleted_at.is_some() {
        return Err("该账号已在回收站".into());
    }
    account.deleted_at = Some(Utc::now().timestamp_millis());
    save_store(&store)?;
    Ok(json!({ "ok": true, "trashed": true }))
}

/// 回收站列表：只返回可展示字段，**不返回凭据**。按删除时间倒序。
pub fn list_trash(provider: Option<&str>) -> Result<Value, String> {
    if let Some(provider) = provider {
        provider_label(provider).ok_or("暂不支持该积分来源")?;
    }
    let mut store = load_store()?;
    if purge_expired_trash(&mut store) {
        save_store(&store)?;
    }
    let mut rows: Vec<_> = store
        .accounts
        .iter()
        .filter(|account| account.deleted_at.is_some())
        .filter(|account| provider.is_none_or(|provider| account.provider == provider))
        .map(|account| {
            json!({
                "id": account.id,
                "provider": account.provider,
                "name": account.name,
                "remaining": account.remaining,
                "unit": match account.provider.as_str() { "doubao" => "额度", _ => "积分" },
                "deletedAt": account.deleted_at,
                "state": account.normalized_state(),
            })
        })
        .collect();
    rows.sort_by_key(|row| {
        std::cmp::Reverse(row.get("deletedAt").and_then(Value::as_i64).unwrap_or(0))
    });
    Ok(json!({ "accounts": rows }))
}

/// 从回收站恢复一个账号（凭据仍在，恢复后可直接刷新）。
pub fn restore_account(account_id: &str, provider: Option<&str>) -> Result<Value, String> {
    if let Some(provider) = provider {
        provider_label(provider).ok_or("暂不支持该积分来源")?;
    }
    let _guard = lock_store();
    let mut store = load_store()?;
    let account = store
        .accounts
        .iter_mut()
        .find(|account| {
            account.id == account_id && provider.is_none_or(|provider| account.provider == provider)
        })
        .ok_or("第三方积分账号不存在")?;
    if account.deleted_at.is_none() {
        return Err("该账号不在回收站".into());
    }
    account.deleted_at = None;
    save_store(&store)?;
    Ok(json!({ "ok": true }))
}

/// 彻底删除一个回收站账号（不可恢复）。
pub fn purge_account(account_id: &str, provider: Option<&str>) -> Result<Value, String> {
    if let Some(provider) = provider {
        provider_label(provider).ok_or("暂不支持该积分来源")?;
    }
    let _guard = lock_store();
    let mut store = load_store()?;
    let before = store.accounts.len();
    store.accounts.retain(|account| {
        !(account.id == account_id
            && account.deleted_at.is_some()
            && provider.is_none_or(|provider| account.provider == provider))
    });
    if before == store.accounts.len() {
        return Err("回收站里没有该账号".into());
    }
    save_store(&store)?;
    Ok(json!({ "ok": true }))
}

/// 清空回收站（按 provider 限定；`None` = 清空全部外部平台）。
pub fn clear_trash(provider: Option<&str>) -> Result<Value, String> {
    if let Some(provider) = provider {
        provider_label(provider).ok_or("暂不支持该积分来源")?;
    }
    let _guard = lock_store();
    let mut store = load_store()?;
    let before = store.accounts.len();
    store.accounts.retain(|account| {
        account.deleted_at.is_none()
            || provider.is_some_and(|provider| account.provider != provider)
    });
    let purged = before - store.accounts.len();
    save_store(&store)?;
    Ok(json!({ "ok": true, "purged": purged }))
}

/// 逐个刷新，单账号失败时保留其他来源结果，并显式携带错误而不伪造 0。
pub async fn refresh_all() -> Result<Value, String> {
    refresh_provider(None).await
}

/// 单账号余额刷新：只重读一个账号的余额并按 id 合并落盘，不影响其它账号，
/// 供签到成功后立即刷新「剩余积分 / 每日剩余」，避免卡片停留在签到前的旧值。
/// 刷新失败时不阻断签到结果，仅把错误记录到该账号的 `last_error`。
pub async fn refresh_account_balance(provider: &str, account_id: &str) -> Result<Value, String> {
    provider_label(provider).ok_or("暂不支持该积分来源")?;
    let target = {
        let store = load_store()?;
        store
            .accounts
            .into_iter()
            .find(|a| a.provider == provider && a.id == account_id && a.deleted_at.is_none())
            .ok_or_else(|| format!("未找到账号 {account_id}"))?
    };

    let client = Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("创建积分查询客户端失败：{error}"))?;

    let result: Result<Option<Balance>, String> = match provider {
        "loomy" => fetch_loomy(&client, &target).await.map(Some),
        "doubao" => fetch_doubao(&client, &target).await.map(Some),
        "raccoon" => {
            let mut copy = target.clone();
            fetch_raccoon(&client, &mut copy).await.map(Some)
        }
        _ => return Ok(json!({"ok": true, "skipped": true})),
    };

    let _guard = lock_store();
    let mut latest = load_store()?;
    if let Some(slot) = latest
        .accounts
        .iter_mut()
        .find(|a| a.provider == provider && a.id == account_id && a.deleted_at.is_none())
    {
        match result {
            Ok(Some(balance)) => {
                slot.remaining = Some(balance.remaining);
                slot.daily_remaining = balance.daily_remaining;
                slot.updated_at = Some(Utc::now().timestamp_millis());
                slot.last_error = None;
                if slot.state != "needs_verification" {
                    slot.state = "ready".to_string();
                    slot.upstream_code = None;
                    slot.failure_at = None;
                    slot.last_request_id = None;
                    slot.verification_restored = false;
                }
            }
            Ok(None) => {}
            Err(error) => {
                slot.last_error = Some(error);
            }
        }
        let out = json!({
            "ok": slot.last_error.is_none(),
            "remaining": slot.remaining,
            "dailyRemaining": slot.daily_remaining,
            "updatedAt": slot.updated_at,
            "error": slot.last_error,
        });
        save_store(&latest)?;
        Ok(out)
    } else {
        Ok(json!({"ok": false, "error": "账号已被删除"}))
    }
}

pub async fn refresh_provider(provider: Option<&str>) -> Result<Value, String> {
    if let Some(provider) = provider {
        provider_label(provider).ok_or("暂不支持该积分来源")?;
    }
    let mut store = load_store()?;
    if purge_expired_trash(&mut store) {
        save_store(&store)?;
    }
    let client = Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("创建积分查询客户端失败：{error}"))?;
    let mut rows = Vec::with_capacity(store.accounts.len());
    for account in &mut store.accounts {
        if account.deleted_at.is_some() {
            continue;
        }
        if provider.is_some_and(|provider| account.provider != provider) {
            continue;
        }
        // 存量账号（旧版导入）的显示名是写死的「豆包（本机客户端）/（网页登录）」。
        // 刷新时顺手读一次上游用户名回填：只改占位名，用户自定义的名字不动；
        // 读不到就保持原样（`fetch_doubao_username` 自己吞掉所有失败）。
        if account.provider == "doubao" && is_doubao_placeholder_name(&account.name) {
            if let Some(username) = fetch_doubao_username(&account.credential).await {
                account.name = username;
            }
        }
        let result: Result<Option<Balance>, String> = match account.provider.as_str() {
            "doubao" => fetch_doubao(&client, account).await.map(Some),
            "loomy" => fetch_loomy(&client, account).await.map(Some),
            "raccoon" => fetch_raccoon(&client, account).await.map(Some),
            /* MiniMax 网页版没有可查询的余额接口 ⇒ 不进余额刷新，保留既有快照。
            **不能**走通配 Err("未知积分来源")：登录/导入成功后的 `finishLogin` 以及
            页面自动刷新都会调这里，一旦写成 last_error，每个正常的 MiniMax 账号都会
            被标成「需关注 · 未知积分来源」。 */
            "minimax" => Ok(None),
            _ => Err("未知积分来源".to_string()),
        };
        match result {
            Ok(None) => {
                // 清掉旧版本刷新时误写的同一条告警，避免账号一直挂在「需关注」。
                if account.last_error.as_deref() == Some("未知积分来源") {
                    account.last_error = None;
                }
                let (daily_consumed, daily_consumed_at, daily_consumed_error) =
                    daily_consumption_snapshot(account);
                rows.push(json!({
                    "id": account.id,
                    "provider": account.provider,
                    "enabled": account.enabled,
                    "autoCheckin": account.auto_checkin,
                    "name": account.name,
                    "ok": true,
                    "skipped": true,
                    "remaining": account.remaining,
                    "dailyRemaining": account.daily_remaining,
                    "dailyConsumed": daily_consumed,
                    "dailyConsumedAt": daily_consumed_at,
                    "dailyConsumedError": daily_consumed_error,
                    "unit": match account.provider.as_str() { "doubao" => "额度", _ => "积分" },
                    "updatedAt": account.updated_at,
                    "state": account.normalized_state(),
                    "error": account.last_error,
                    "upstreamCode": account.upstream_code,
                    "failureAt": account.failure_at,
                    "lastRequestId": account.last_request_id,
                    "verificationRestored": account.verification_restored,
                }));
            }
            Ok(Some(balance)) => {
                account.remaining = Some(balance.remaining);
                account.daily_remaining = balance.daily_remaining;
                account.updated_at = Some(Utc::now().timestamp_millis());
                account.last_error = None;
                if account.provider == "raccoon" {
                    let day = raccoon_today();
                    let updated_at = Utc::now().timestamp_millis();
                    // 流水采集与余额解耦：官方消耗暂时不可读时，仍保留本次余额刷新成果。
                    account.daily_consumption = Some(
                        match fetch_raccoon_daily_consumed(&client, account, &day).await {
                            Ok(consumed) => DailyConsumption {
                                day,
                                consumed: Some(consumed),
                                updated_at,
                                error: None,
                            },
                            Err(error) => DailyConsumption {
                                day,
                                consumed: None,
                                updated_at,
                                error: Some(error),
                            },
                        },
                    );
                }
                // 余额能读出来 ⇒ 登录态是通的，可以解除 needs_login。
                // ⚠️ 但**不能**因此解除 needs_verification：豆包的人机验证只作用于
                // 聊天/领奖链路，余额接口照样能读（参考实现同样保留了这一区分）。
                // 直接清零会让一条仍被风控的账号重新进池，下一条聊天立刻再撞一次。
                if account.state != "needs_verification" {
                    account.state = "ready".to_string();
                    account.upstream_code = None;
                    account.failure_at = None;
                    account.last_request_id = None;
                    account.verification_restored = false;
                }
                let (daily_consumed, daily_consumed_at, daily_consumed_error) =
                    daily_consumption_snapshot(account);
                rows.push(json!({
                    "id": account.id,
                    "provider": account.provider,
                    "enabled": account.enabled,
                    "autoCheckin": account.auto_checkin,
                    "name": account.name,
                    "ok": true,
                    "remaining": balance.remaining,
                    "dailyRemaining": balance.daily_remaining,
                    "dailyConsumed": daily_consumed,
                    "dailyConsumedAt": daily_consumed_at,
                    "dailyConsumedError": daily_consumed_error,
                    "unit": balance.unit,
                    "updatedAt": account.updated_at,
                    "state": account.normalized_state(),
                    "error": account.last_error,
                    "upstreamCode": account.upstream_code,
                    "failureAt": account.failure_at,
                    "lastRequestId": account.last_request_id,
                    "verificationRestored": account.verification_restored,
                }));
            }
            Err(error) => {
                // 豆包凭据被判失效时同步账号状态：网关此后不再选它，用户能看到
                // 「重新登录」而不是一条只带错误文案的普通失败。
                if account.provider == "doubao" && is_credential_rejected(&error) {
                    account.state = "needs_login".to_string();
                    account.upstream_code = Some(710012001);
                    account.failure_at = Some(Utc::now().timestamp_millis());
                    account.verification_restored = false;
                }
                account.last_error = Some(error.clone());
                let (daily_consumed, daily_consumed_at, daily_consumed_error) =
                    daily_consumption_snapshot(account);
                rows.push(json!({
                    "id": account.id,
                    "provider": account.provider,
                    "enabled": account.enabled,
                    "autoCheckin": account.auto_checkin,
                    "name": account.name,
                    "ok": false,
                    "remaining": account.remaining,
                    "dailyRemaining": account.daily_remaining,
                    "dailyConsumed": daily_consumed,
                    "dailyConsumedAt": daily_consumed_at,
                    "dailyConsumedError": daily_consumed_error,
                    "updatedAt": account.updated_at,
                    "error": error,
                    "state": account.normalized_state(),
                    "upstreamCode": account.upstream_code,
                    "failureAt": account.failure_at,
                    "lastRequestId": account.last_request_id,
                    "verificationRestored": account.verification_restored,
                }));
            }
        }
    }
    /* 刷新期间要逐个 await 上游（每个账号最长 15 秒），期间用户可能已经添加或删除了账号。
    所以这里不写回本函数的快照，而是**重新读盘、只按 id 合并本轮的余额字段** ——
    否则一次刷新会静默撤销期间发生的增删。 */
    /* 锁只包「读盘 → 合并 → 写盘」这一小段：上游 await 若也持锁，一次刷新会把
    添加/删除请求卡住十几秒。 */
    let latest = {
        let _guard = lock_store();
        let mut latest = load_store()?;
        for account in &mut latest.accounts {
            if account.deleted_at.is_some() {
                continue;
            }
            if provider.is_some_and(|provider| account.provider != provider) {
                continue;
            }
            if let Some(refreshed) = store
                .accounts
                .iter()
                .find(|candidate| candidate.id == account.id)
            {
                account.remaining = refreshed.remaining;
                account.daily_remaining = refreshed.daily_remaining;
                account.daily_consumption = refreshed.daily_consumption.clone();
                account.updated_at = refreshed.updated_at;
                account.last_error = refreshed.last_error.clone();
                // 显示名同理：刷新时可能刚把占位名换成上游用户名。只在「盘上仍是占位名、
                // 本轮已拿到真名」时合并，免得把刷新期间用户/导入更新的名字盖回去。
                if (account.provider == "doubao"
                    && is_doubao_placeholder_name(&account.name)
                    && !is_doubao_placeholder_name(&refreshed.name))
                    || (account.provider == "raccoon"
                        && is_raccoon_placeholder_name(&account.name, &account.credential)
                        && !is_raccoon_placeholder_name(&refreshed.name, &refreshed.credential))
                {
                    account.name = refreshed.name.clone();
                }
                // 治理字段同样按 id 合并：刷新成功会解除 needs_login，凭据失效会写入
                // needs_login —— 只合并余额会让这两条状态在写盘时被静默丢掉。
                account.state = refreshed.state.clone();
                account.upstream_code = refreshed.upstream_code;
                account.failure_at = refreshed.failure_at;
                account.last_request_id = refreshed.last_request_id.clone();
                account.verification_restored = refreshed.verification_restored;
                // 小浣熊余额刷新可能已续期并轮换 token；只合并余额会把它丢掉。
                if !refreshed.credential.is_empty() {
                    account.credential = refreshed.credential.clone();
                }
                if !refreshed.refresh_credential.is_empty() {
                    account.refresh_credential = refreshed.refresh_credential.clone();
                }
            }
        }
        save_store(&latest)?;
        latest
    };
    drop(latest);
    Ok(json!({ "accounts": rows }))
}

struct Balance {
    remaining: f64,
    daily_remaining: Option<f64>,
    unit: &'static str,
}

fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(value) => value.as_f64(),
        Value::String(value) => value.trim().parse().ok(),
        _ => None,
    }
}

fn code_string(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Number(value) => value.to_string(),
        _ => String::new(),
    }
}

async fn body_json(response: reqwest::Response, provider: &str) -> Result<Value, String> {
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| format!("{provider} 响应读取失败：{error}"))?;
    let body: Value = serde_json::from_str(&text)
        .map_err(|_| format!("{provider} 返回非 JSON 响应（HTTP {status}）"))?;
    if !status.is_success() {
        return Err(format!("{provider} 请求失败（HTTP {status}）"));
    }
    Ok(body)
}

/// 豆包探测中属于「凭据本身被拒」的 HTTP 状态：401 未授权、403 禁止、302 跳登录。
///
/// 302 来自 [`reqwest::redirect::Policy::none()`]（见 [`probe_doubao_credential`] 与
/// [`refresh_provider`] 构建的 client），不会被自动跟随，因此能以状态码形式出现。
/// 其余状态不在此列：200 交给业务码判定，5xx / 连接错误仍按临时网络故障处理。
///
/// ★ P2-8：旧实现只判 401，403/302 会落到 [`body_json`] 被当成「非 JSON / 请求失败」，
/// 进而被当网络故障入库，用户看不到「重新添加 Cookie」的明确提示。
fn doubao_credential_rejected_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::FOUND
    )
}

async fn fetch_doubao(client: &Client, account: &Account) -> Result<Balance, String> {
    let mut url = reqwest::Url::parse(DOUBAO_DETAIL).map_err(|error| error.to_string())?;
    for (key, value) in [
        ("version_code", "20800"),
        ("language", "zh"),
        ("device_platform", "web"),
        ("doubao_device_platform", "web"),
        ("aid", "497858"),
        ("real_aid", "497858"),
        ("pkg_type", "release_version"),
        ("pc_version", "2.32.6"),
        ("doubao_pc_version", "5.72.66"),
        ("samantha_web", "1"),
        ("web_platform", "desktop"),
        ("use-olympus-account", "1"),
        ("web_tab_id", "0"),
        ("device_id", ""),
        ("region", ""),
        ("sys_region", ""),
    ] {
        url.query_pairs_mut().append_pair(key, value);
    }
    let response = client.post(url)
        .header(header::COOKIE, &account.credential)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/plain, */*")
        .header(header::REFERER, "https://www.doubao.com/pc/agent-explore")
        .header(header::ORIGIN, "https://www.doubao.com")
        .header(header::USER_AGENT, "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) DoubaoDesktop/2.32.6 Chrome/147.0.7727.149 Safari/537.36")
        .json(&json!({"campaign_group_code":"pc_incentive_task_mvp_v3"}))
        .send().await.map_err(|error| format!("豆包请求失败：{error}"))?;
    // ★ P2-8：401 / 403 / 302 都判凭据失效（302 由 redirect::none 原样返回，豆包登录
    //   过期常跳登录页），不再落到 body_json 被当成非 JSON / 网络故障。
    if doubao_credential_rejected_status(response.status()) {
        return Err(DOUBAO_CREDENTIAL_INVALID_MESSAGE.to_string());
    }
    let body = body_json(response, "豆包").await?;
    let code = body.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code == 710012001 {
        return Err(DOUBAO_CREDENTIAL_INVALID_MESSAGE.to_string());
    }
    if code != 0 {
        return Err(format!("豆包接口返回异常（code {code}）"));
    }
    let remaining = number(body.pointer("/data/progress/total_amount"))
        .ok_or("豆包响应缺少额度字段，未更新余额")?;
    Ok(Balance {
        remaining,
        daily_remaining: None,
        unit: "额度",
    })
}

/// 只验证一枚豆包凭据能不能读出余额（**不写库**）。
///
/// 给「从本机导入」「网页登录收割」在落库前做一次校验用：读到的可能是
/// **过期**或**别人**的 cookie（见 `external_doubao_import` 的 `ORDER BY` 说明），
/// 不验证就入库，用户会看到一条永远读不出余额的「豆包（本机客户端）」。
pub async fn probe_doubao_credential(credential: &str) -> Result<f64, String> {
    let client = Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("创建积分查询客户端失败：{error}"))?;
    let account = Account {
        id: String::new(),
        provider: "doubao".to_string(),
        name: String::new(),
        credential: credential.to_string(),
        refresh_credential: String::new(),
        remaining: None,
        daily_remaining: None,
        daily_consumption: None,
        updated_at: None,
        last_error: None,
        enabled: true,
        state: String::new(),
        upstream_code: None,
        failure_at: None,
        last_request_id: None,
        verification_restored: false,
        auto_checkin: false,
        deleted_at: None,
    };
    fetch_doubao(&client, &account)
        .await
        .map(|balance| balance.remaining)
}

/// 只验证一枚小浣熊凭据（access token）能不能读出余额（**不写库**）。
///
/// 与 [probe_doubao_credential] 同一纪律：从本机客户端读到的 token 可能**已过期**
/// 或属于**别的账号**。落库前真打一次余额端点——
/// - 读得出 ⇒ 返回剩余积分（前端立刻有数）；
/// - 明确被判「登录态已失效」（HTTP 401/403 或信封码 200001/200003）⇒ 由
///   [is_credential_rejected] 识别（fetch_raccoon 的失效文案含「登录态已失效」），调用方**不落库**；
/// - 网络 / 上游临时故障 ⇒ 调用方仍落库但带警告。
pub async fn probe_raccoon_credential(credential: &str) -> Result<f64, String> {
    let client = Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("创建积分查询客户端失败：{error}"))?;
    let mut account = Account {
        id: String::new(),
        provider: "raccoon".to_string(),
        name: String::new(),
        credential: credential.to_string(),
        refresh_credential: String::new(),
        remaining: None,
        daily_remaining: None,
        daily_consumption: None,
        updated_at: None,
        last_error: None,
        enabled: true,
        state: String::new(),
        upstream_code: None,
        failure_at: None,
        last_request_id: None,
        verification_restored: false,
        auto_checkin: false,
        deleted_at: None,
    };
    fetch_raccoon(&client, &mut account)
        .await
        .map(|balance| balance.remaining)
}

/// 该错误是否属于「凭据本身被拒」，而不是网络 / 上游临时故障。
///
/// 只用于决定**要不要落库**：凭据被拒 ⇒ 不落库并说清原因；
/// 网络故障 ⇒ 落库但把警告带回前端（不能让一次断网把用户挡在门外）。
pub fn is_credential_rejected(error: &str) -> bool {
    error.contains("登录凭据已失效") || error.contains("登录态已失效")
}

/// 只识别本机导入曾生成的占位名，避免刷新或重复导入覆盖用户自定义名称。
pub fn is_raccoon_placeholder_name(name: &str, credential: &str) -> bool {
    name == RACCOON_LOCAL_PLACEHOLDER
        || super::external_raccoon_login::jwt_subject(credential)
            .is_some_and(|subject| name == format!("小浣熊 {subject}"))
}

fn raccoon_masked_phone(value: &str) -> Option<String> {
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    (digits.len() >= 7).then(|| format!("{}****{}", &digits[..3], &digits[digits.len() - 4..]))
}

fn raccoon_masked_email(value: &str) -> Option<String> {
    let cleaned: String = value.chars().filter(|ch| !ch.is_control()).collect();
    let (local, domain) = cleaned.trim().split_once('@')?;
    let initial = local.chars().next()?;
    (!domain.trim().is_empty()).then(|| format!("{initial}***@{}", domain.trim()))
}

/// 将小浣熊 user_info 响应转换成列表展示名；昵称缺失时只用脱敏资料。
fn parse_raccoon_account_name(body: &Value) -> Result<String, String> {
    let code = body.get("code").map(code_string).unwrap_or_default();
    if code != "0" {
        return Err(format!("小浣熊用户资料接口返回异常（code {code}）"));
    }
    let data = body.get("data").ok_or("小浣熊用户资料响应缺少 data")?;
    if let Some(name) = data.get("name").and_then(Value::as_str) {
        let cleaned: String = name.chars().filter(|ch| !ch.is_control()).collect();
        let cleaned = cleaned.trim();
        if !cleaned.is_empty() {
            return Ok(cleaned.chars().take(64).collect());
        }
    }
    if let Some(phone) = data
        .get("phone")
        .and_then(Value::as_str)
        .and_then(raccoon_masked_phone)
    {
        return Ok(format!("小浣熊 {phone}"));
    }
    if let Some(email) = data
        .get("email")
        .and_then(Value::as_str)
        .and_then(raccoon_masked_email)
    {
        return Ok(format!("小浣熊 {email}"));
    }
    let id = data.get("id").map(code_string).unwrap_or_default();
    let id = id.trim();
    if !id.is_empty() && !id.chars().any(char::is_control) {
        return Ok(format!(
            "小浣熊 {}",
            id.chars().take(64).collect::<String>()
        ));
    }
    Err("小浣熊用户资料响应缺少可用名称".into())
}

/// 读取上游用户资料。失败仅意味着暂时沿用占位名，不能阻断有效凭据导入。
pub async fn fetch_raccoon_account_name(credential: &str) -> Option<String> {
    let token = raccoon_token(credential).unwrap_or(credential);
    if token.is_empty() {
        return None;
    }
    let client = Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    let response = client
        .get(RACCOON_USER_INFO)
        .header(header::ACCEPT, "application/json")
        .header(header::ORIGIN, "https://xiaohuanxiong.com")
        .header(header::REFERER, "https://xiaohuanxiong.com/work/home")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::COOKIE, format!("xhx_token={token}"))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body = response.json::<Value>().await.ok()?;
    parse_raccoon_account_name(&body).ok()
}

/// 账号名是否仍是旧版写死的合成名（[`DOUBAO_LOCAL_PLACEHOLDER`] /
/// [`DOUBAO_WEB_PLACEHOLDER`]）。
///
/// 只有这两种名字会被上游用户名回填：用户自己起的名字（哪怕也叫「豆包」）
/// 不在替换范围内，避免升级时把人的命名改掉。
pub fn is_doubao_placeholder_name(name: &str) -> bool {
    name == DOUBAO_LOCAL_PLACEHOLDER || name == DOUBAO_WEB_PLACEHOLDER
}

/// 从豆包 `/chat/` 首屏 HTML 里取当前登录账号的用户名（**纯函数**，便于单测）。
///
/// 结构：`window._ROUTER_DATA` 的 JSON 中
/// `loaderData.chat_layout.chat_layout.accountInfo.data` 是账号资料，
/// 优先 `name`、回落 `screen_name`。取不到 / 为空 ⇒ `None`。
fn parse_doubao_username(html: &str) -> Option<String> {
    let anchor = html.find("window._ROUTER_DATA")?;
    let rest = html.get(anchor..)?;
    let json_start = rest.find('{')?;
    // JSON 紧跟 `</script>`：从这里截断，别把后面的脚本一起喂给解析器。
    let json_end = rest.find("</script>")?;
    let raw = rest.get(json_start..json_end)?;
    let data: Value = serde_json::from_str(raw.trim().trim_end_matches(';')).ok()?;
    let profile = data.pointer("/loaderData/chat_layout/chat_layout/accountInfo/data")?;
    for key in ["name", "screen_name"] {
        let Some(candidate) = profile.get(key).and_then(Value::as_str) else {
            continue;
        };
        // 控制字符会污染 Rust 日志与前端布局；用户名上限 64 字符够用。
        let cleaned: String = candidate.chars().filter(|ch| !ch.is_control()).collect();
        let cleaned = cleaned.trim();
        if !cleaned.is_empty() {
            return Some(cleaned.chars().take(64).collect());
        }
    }
    None
}

/// 读豆包当前登录账号的用户名；**任何失败都返回 `None`**，绝不阻断导入 / 刷新。
///
/// 数据源是 `/chat/` 的 SSR 首屏（`window._ROUTER_DATA`），比单独找账号接口稳：
/// passport / alice / samantha 的 user-info 接口对本应用都无权限（error_code 16 / 404）。
pub async fn fetch_doubao_username(credential: &str) -> Option<String> {
    if credential.trim().is_empty() {
        return None;
    }
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    let response = client
        .get(DOUBAO_CHAT_URL)
        .header(header::COOKIE, credential)
        .header(
            header::ACCEPT,
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .header(header::USER_AGENT, "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) DoubaoDesktop/2.36.15 Chrome/147.0.7727.149 Safari/537.36")
        .send()
        .await
        .ok()?;
    // 302 跳登录页由 `redirect::none()` 原样返回，不是 2xx ⇒ 直接放弃。
    if !response.status().is_success() {
        return None;
    }
    let html = response.text().await.ok()?;
    parse_doubao_username(&html)
}

async fn fetch_loomy(client: &Client, account: &Account) -> Result<Balance, String> {
    let response = client
        .get(LOOMY_POINTS_SUMMARY_URL)
        .header("token", &account.credential)
        .header(header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|error| format!("Loomy 请求失败：{error}"))?;
    if response.status() == StatusCode::UNAUTHORIZED || response.status() == StatusCode::FORBIDDEN {
        return Err("Loomy 登录态已失效，请重新添加 session".into());
    }
    let body = body_json(response, "Loomy").await?;
    if body.get("success").and_then(Value::as_bool) != Some(true) {
        let code = body.get("code").map(code_string).unwrap_or_default();
        let msg = body.get("error").and_then(Value::as_str).unwrap_or("");
        if code == "100002" || code == "020002" || code == "UNAUTHORIZED" {
            return Err("Loomy 登录态已失效，请重新添加 session".into());
        }
        return Err(if msg.is_empty() {
            "Loomy 积分接口返回失败".to_string()
        } else {
            format!("Loomy 接口返回异常：{msg}")
        });
    }
    // 与官方客户端左下角一致：永久积分 = data.permanent，今日签到剩余 = data.daily
    // （daily 只统计当日已领取的每日签到积分，未签到时为 0；不再用 records 里的基础池 dailyBalance）。
    let data = body.get("data").unwrap_or(&body);
    let permanent =
        number(data.get("permanent")).ok_or("Loomy 响应缺少永久积分字段，未更新积分")?;
    let daily = number(data.get("daily")).unwrap_or(0.0);
    Ok(Balance {
        remaining: permanent + daily,
        daily_remaining: Some(daily),
        unit: "积分",
    })
}

async fn fetch_raccoon(client: &Client, account: &mut Account) -> Result<Balance, String> {
    let token = raccoon_token(&account.credential).unwrap_or(account.credential.as_str());
    let request = |token: &str| {
        client
            .get(RACCOON_BALANCE)
            .header(header::ACCEPT, "application/json")
            .header(header::ORIGIN, "https://xiaohuanxiong.com")
            .header(header::REFERER, "https://xiaohuanxiong.com/work/home")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::COOKIE, format!("xhx_token={token}"))
    };
    let mut response = if token.is_empty() {
        None
    } else {
        Some(
            request(token)
                .send()
                .await
                .map_err(|error| format!("小浣熊请求失败：{error}"))?,
        )
    };
    if response.as_ref().map_or(true, |response| {
        response.status() == StatusCode::UNAUTHORIZED
    }) && !account.refresh_credential.is_empty()
    {
        let refresh = client
            .post(RACCOON_REFRESH)
            .header(header::CONTENT_TYPE, "application/json")
            .json(&json!({"refresh_token": account.refresh_credential}))
            .send()
            .await
            .map_err(|error| format!("小浣熊续期失败：{error}"))?;
        let payload = body_json(refresh, "小浣熊续期").await?;
        let data = payload.get("data").unwrap_or(&payload);
        let access = data
            .get("access_token")
            .and_then(Value::as_str)
            .unwrap_or("");
        if access.is_empty() {
            return Err("小浣熊续期响应缺少 access_token，请重新添加登录凭据".into());
        }
        account.credential = access.to_string();
        if let Some(next) = data.get("refresh_token").and_then(Value::as_str) {
            if !next.is_empty() {
                account.refresh_credential = next.to_string();
            }
        }
        response = Some(
            request(&account.credential)
                .send()
                .await
                .map_err(|error| format!("小浣熊请求失败：{error}"))?,
        );
    }
    let response = response.ok_or("小浣熊缺少登录凭据，请重新添加 xhx_token 或 Cookie")?;
    if response.status() == StatusCode::UNAUTHORIZED || response.status() == StatusCode::FORBIDDEN {
        return Err("小浣熊登录态已失效，请重新添加 xhx_token 或 Cookie".into());
    }
    let body = body_json(response, "小浣熊").await?;
    let code = body
        .get("code")
        .map(code_string)
        .unwrap_or_else(|| "0".to_string());
    if code == "200001" || code == "200003" {
        return Err("小浣熊登录态已失效，请重新添加 xhx_token 或 Cookie".into());
    }
    if code != "0" {
        return Err(format!("小浣熊接口返回异常（code {code}）"));
    }
    let data = body.get("data").unwrap_or(&body);
    let remaining =
        number(data.get("available_points")).ok_or("小浣熊响应缺少可用积分字段，未更新余额")?;
    // 余额查询可能已续期并轮换凭据；成功后再取资料可使用最新 token。
    if is_raccoon_placeholder_name(&account.name, &account.credential) {
        if let Some(name) = fetch_raccoon_account_name(&account.credential).await {
            account.name = name;
        }
    }
    Ok(Balance {
        remaining,
        daily_remaining: None,
        unit: "积分",
    })
}

async fn fetch_raccoon_daily_consumed(
    client: &Client,
    account: &Account,
    day: &str,
) -> Result<f64, String> {
    let token = raccoon_token(&account.credential).unwrap_or(account.credential.as_str());
    if token.is_empty() {
        return Err("小浣熊缺少登录凭据，无法读取官方积分流水".into());
    }
    let mut cursor = None::<String>;
    let mut seen_cursors = HashSet::new();
    let mut total = 0.0;
    for _ in 0..RACCOON_BILL_MAX_PAGES {
        let mut url = reqwest::Url::parse(RACCOON_BILLS)
            .map_err(|error| format!("小浣熊积分流水地址无效：{error}"))?;
        url.query_pairs_mut()
            .append_pair("type", "expense")
            .append_pair("paging.limit", "100");
        if let Some(cursor) = cursor.as_deref() {
            url.query_pairs_mut().append_pair("cursor", cursor);
        }
        let response = client
            .get(url)
            .header(header::ACCEPT, "application/json")
            .header(header::ORIGIN, "https://xiaohuanxiong.com")
            .header(header::REFERER, "https://xiaohuanxiong.com/work/home")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::COOKIE, format!("xhx_token={token}"))
            .send()
            .await
            .map_err(|error| format!("小浣熊积分流水请求失败：{error}"))?;
        if matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            return Err("小浣熊登录态已失效，无法读取官方积分流水".into());
        }
        let body = body_json(response, "小浣熊积分流水").await?;
        let code = body
            .get("code")
            .map(code_string)
            .unwrap_or_else(|| "0".to_string());
        if matches!(code.as_str(), "200001" | "200003") {
            return Err("小浣熊登录态已失效，无法读取官方积分流水".into());
        }
        if code != "0" {
            return Err(format!("小浣熊积分流水接口返回异常（code {code}）"));
        }
        let data = body.get("data").ok_or("小浣熊积分流水响应缺少 data")?;
        let (page_total, reached_previous_day) = raccoon_bill_page_consumed(data, day)?;
        total += page_total;
        if reached_previous_day || data.get("has_more").and_then(Value::as_bool) != Some(true) {
            return Ok(total);
        }
        let next = data
            .get("next_cursor")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or("小浣熊积分流水缺少下一页游标，未生成不完整消耗合计")?;
        if !seen_cursors.insert(next.to_string()) {
            return Err("小浣熊积分流水游标重复，未生成不完整消耗合计".into());
        }
        cursor = Some(next.to_string());
    }
    Err("小浣熊积分流水分页超过安全上限，未生成不完整消耗合计".into())
}

/// 汇总一页官方支出流水。返回（本页今日消耗，是否已遇到昨日记录）。
/// 过期清零与退款扣除虽然也是负数，但不属于 AI 任务实际消耗。
fn raccoon_bill_page_consumed(data: &Value, day: &str) -> Result<(f64, bool), String> {
    let items = data
        .get("items")
        .and_then(Value::as_array)
        .ok_or("小浣熊积分流水响应缺少 items")?;
    let mut consumed = 0.0;
    let mut reached_previous_day = false;
    for item in items {
        let created_at = item
            .get("created_at")
            .and_then(Value::as_str)
            .ok_or("小浣熊积分流水缺少 created_at，未生成不完整消耗合计")?;
        let timestamp = DateTime::parse_from_rfc3339(created_at)
            .map_err(|_| "小浣熊积分流水时间格式无效，未生成不完整消耗合计")?
            .timestamp_millis();
        let item_day = cst::cst_date_str(timestamp);
        if item_day.as_str() < day {
            reached_previous_day = true;
            break;
        }
        if item_day != day {
            continue;
        }
        let points =
            number(item.get("points")).ok_or("小浣熊积分流水缺少 points，未生成不完整消耗合计")?;
        if points >= 0.0 || raccoon_bill_is_non_consumption(item) {
            continue;
        }
        consumed += -points;
    }
    Ok((consumed, reached_previous_day))
}

fn raccoon_bill_is_non_consumption(item: &Value) -> bool {
    let biz_type = item
        .get("biz_type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let event_name = item
        .get("event_name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    biz_type.ends_with("_expire")
        || biz_type.contains("refund")
        || event_name.contains("过期")
        || event_name.contains("退款")
}

fn raccoon_token(raw: &str) -> Option<&str> {
    raccoon_cookie_pair(raw, "xhx_token").map(|(_, value)| value)
}

/// 从整段 Cookie 里按名字取一个值。`raccoon_cookie_value` 只返回 `find_map` 的**第一个**
/// 命中，所以粘贴同时含 `xhx_token` 和 `raccoon_refresh_token` 的 Cookie 时，
/// 旧实现会把 refresh token 丢掉（登录态过期后无法自动刷新）。
fn raccoon_cookie_pair<'a>(raw: &'a str, wanted: &str) -> Option<(&'a str, &'a str)> {
    let cookie = strip_header_prefix(raw, "cookie");
    cookie.split(';').find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        let key = key.trim();
        key.eq_ignore_ascii_case(wanted)
            .then_some((key, value.trim()))
    })
}

fn strip_header_prefix<'a>(raw: &'a str, header_name: &str) -> &'a str {
    let raw = raw.trim();
    raw.split_once(':')
        .filter(|(name, _)| name.trim().eq_ignore_ascii_case(header_name))
        .map(|(_, value)| value.trim())
        .unwrap_or(raw)
}

// ---------------------------------------------------------------------------
// 账号治理：状态机 + 人工验证恢复 + 启停 / 自动签到开关
//
// 对齐 magpie-doubao-egg 的 `AccountState`：`needs_login` / `needs_verification`
// 的账号**不再参与选号**，否则每次请求都会再撞一次同一堵墙；用户处理完后必须先
// 「试跑验证」，成功才恢复 `ready`（参考实现用 `/alice/ug/campaign/v3/detail/`
// 探一次，这里复用余额探测，代价更低）。
// ---------------------------------------------------------------------------

/// 上游业务码 → 账号状态。非豆包账号不写状态机。
pub fn state_for_upstream_code(code: i64) -> Option<&'static str> {
    match code {
        // 豆包「需要人工验证」：账号被风控，任何请求都会继续失败，只能去官网过人机验证。
        710022004 => Some("needs_verification"),
        // 登录态失效：Cookie 过期 / 被踢。
        710012001 => Some("needs_login"),
        // 上游限流：短冷却后自动恢复。
        429 => Some("rate_limited"),
        _ => None,
    }
}

fn find_account_mut<'a>(
    store: &'a mut Store,
    provider: &str,
    account_id: &str,
) -> Option<&'a mut Account> {
    store
        .accounts
        .iter_mut()
        .find(|account| account.provider == provider && account.id == account_id)
}

/// 记录一次上游失败（供网关在请求路径上调用）。
pub fn mark_account_failure(
    provider: &str,
    account_id: &str,
    state: &str,
    code: Option<i64>,
    request_id: Option<&str>,
    message: &str,
) -> Result<(), String> {
    let provider = provider.trim().to_ascii_lowercase();
    let _guard = lock_store();
    let mut store = load_store()?;
    let Some(account) = find_account_mut(&mut store, &provider, account_id) else {
        return Ok(());
    };
    account.state = state.to_string();
    account.upstream_code = code;
    account.failure_at = Some(Utc::now().timestamp_millis());
    account.last_request_id = request_id.map(str::to_string);
    account.last_error = Some(message.to_string());
    // 新的失败意味着上一次「我已验证」已经过期，必须重新试跑。
    if state != "ready" {
        account.verification_restored = false;
    }
    save_store(&store)
}

/// 一次成功请求后清空失败状态（`verification_restored` 也一并归位）。
pub fn mark_account_success(provider: &str, account_id: &str) -> Result<(), String> {
    let provider = provider.trim().to_ascii_lowercase();
    let _guard = lock_store();
    let mut store = load_store()?;
    let Some(account) = find_account_mut(&mut store, &provider, account_id) else {
        return Ok(());
    };
    if account.state.is_empty()
        && account.upstream_code.is_none()
        && account.last_error.is_none()
        && !account.verification_restored
    {
        return Ok(());
    }
    account.state = "ready".to_string();
    account.upstream_code = None;
    account.failure_at = None;
    account.last_request_id = None;
    account.last_error = None;
    account.verification_restored = false;
    save_store(&store)
}

/// 凭据续期成功后就地写回账号库（供签到等后台链路换取新 token 后持久化）。
pub fn update_account_credentials(
    provider: &str,
    account_id: &str,
    credential: &str,
    refresh_credential: Option<&str>,
) -> Result<(), String> {
    let provider = provider.trim().to_ascii_lowercase();
    let _guard = lock_store();
    let mut store = load_store()?;
    let Some(account) = find_account_mut(&mut store, &provider, account_id) else {
        return Ok(());
    };
    if !credential.trim().is_empty() {
        account.credential = credential.trim().to_string();
    }
    if let Some(refresh) = refresh_credential
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        account.refresh_credential = refresh.to_string();
    }
    save_store(&store)
}

fn set_account_flag(
    provider: &str,
    account_id: &str,
    mutate: impl FnOnce(&mut Account),
) -> Result<Value, String> {
    let provider = provider.trim().to_ascii_lowercase();
    provider_label(&provider).ok_or("暂不支持该积分来源")?;
    let _guard = lock_store();
    let mut store = load_store()?;
    let Some(account) = find_account_mut(&mut store, &provider, account_id) else {
        return Err("第三方积分账号不存在".into());
    };
    mutate(account);
    let row = json!({
        "id": account.id,
        "enabled": account.enabled,
        "state": account.normalized_state(),
        "autoCheckin": account.auto_checkin,
        "verificationRestored": account.verification_restored,
        "lastRequestId": account.last_request_id,
    });
    save_store(&store)?;
    Ok(row)
}

/// 账号启停（停用后网关与自动签到都不再使用它）。
pub fn set_account_enabled(
    provider: &str,
    account_id: &str,
    enabled: bool,
) -> Result<Value, String> {
    set_account_flag(provider, account_id, |account| account.enabled = enabled)
}

/// 单账号「自动签到」开关。
pub fn set_account_auto_checkin(
    provider: &str,
    account_id: &str,
    enabled: bool,
) -> Result<Value, String> {
    set_account_flag(provider, account_id, |account| {
        account.auto_checkin = enabled
    })
}

/// 用户点「我已人工验证」：允许账号**单次**试跑（不直接恢复 `ready`）。
///
/// 为什么不是直接恢复：人工验证是否真的通过只有上游知道。直接放回池里会让
/// 一条坏账号继续吃掉请求；单次试跑成功后由 [`mark_account_success`] 自动转正。
pub fn mark_account_verification_restored(
    provider: &str,
    account_id: &str,
) -> Result<Value, String> {
    set_account_flag(provider, account_id, |account| {
        account.verification_restored = true;
        account.state = "needs_verification".to_string();
    })
}

/// 「试跑验证」：用余额探测确认账号是否真的恢复。
///
/// 成功 ⇒ `ready`（清空失败状态）；失败 ⇒ 原状态保留，并把错误写回账号。
pub async fn verify_account(provider: &str, account_id: &str) -> Result<Value, String> {
    let provider = provider.trim().to_ascii_lowercase();
    provider_label(&provider).ok_or("暂不支持该积分来源")?;
    let (name, credential) = {
        let store = load_store()?;
        let account = store
            .accounts
            .iter()
            .find(|account| account.provider == provider && account.id == account_id)
            .ok_or("第三方积分账号不存在")?;
        (account.name.clone(), account.credential.clone())
    };
    let result = match provider.as_str() {
        "doubao" => probe_doubao_credential(&credential).await.map(|_| ()),
        _ => Ok(()),
    };
    match result {
        Ok(()) => {
            mark_account_success(&provider, account_id)?;
            Ok(json!({"ok": true, "id": account_id, "name": name, "state": "ready"}))
        }
        Err(error) => {
            let state = if is_credential_rejected(&error) {
                "needs_login"
            } else {
                "needs_verification"
            };
            mark_account_failure(&provider, account_id, state, None, None, &error)?;
            Err(error)
        }
    }
}

/// 从 checkin-all secrets 的 `checkin.manual.minimaxWeb` 读凭据，打包成账库 blob。
///
/// checkin-all 是**外部**账号库：这里只读它的 secrets.json（`CHECKIN_ALL_HOME` 可覆盖），
/// 不回写；导入走 [`upsert_account_entry`]（调用方负责）。供 server 与桌面 command 共用。
pub fn minimax_blob_from_checkin_all() -> Result<String, String> {
    let secrets = match std::env::var("CHECKIN_ALL_HOME") {
        Ok(home) if !home.trim().is_empty() => {
            std::path::PathBuf::from(home.trim()).join("secrets.json")
        }
        _ => super::config::home_dir().join(".local/share/checkin-all/secrets.json"),
    };
    let text = std::fs::read_to_string(&secrets)
        .map_err(|_| format!("checkin-all secrets 不存在: {}", secrets.display()))?;
    let value: Value = serde_json::from_str(&text).map_err(|e| format!("secrets 解析失败: {e}"))?;
    let entry = &value["checkin"]["manual"]["minimaxWeb"];
    let get = |key: &str| entry[key].as_str().unwrap_or_default().trim().to_owned();
    let blob = json!({
        "token": get("token"),
        "uuid": get("uuid"),
        "deviceId": get("deviceId"),
        "userId": get("userId"),
    });
    for key in ["token", "uuid", "deviceId", "userId"] {
        if blob[key].as_str().unwrap_or_default().is_empty() {
            return Err(format!("checkin-all 的 minimaxWeb 缺字段 {key}"));
        }
    }
    Ok(blob.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raccoon_jwt(subject: &str) -> String {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use base64::Engine as _;
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(json!({"sub": subject}).to_string());
        format!("{header}.{payload}.sig")
    }

    #[test]
    fn raccoon_profile_name_uses_nickname_and_sanitizes_it() {
        let body = json!({"code": 0, "data": {"name": "  小\n浣熊  ", "id": "u-1"}});
        assert_eq!(parse_raccoon_account_name(&body).unwrap(), "小浣熊");
        let long_name = "名".repeat(80);
        let body = json!({"code": "0", "data": {"name": long_name}});
        assert_eq!(
            parse_raccoon_account_name(&body).unwrap().chars().count(),
            64
        );
    }

    #[test]
    fn raccoon_profile_name_falls_back_without_leaking_contact_details() {
        let body = json!({
            "code": 0,
            "data": {"name": " ", "phone": "13812345678", "email": "user@example.com", "id": "u-1"}
        });
        let name = parse_raccoon_account_name(&body).unwrap();
        assert_eq!(name, "小浣熊 138****5678");
        assert!(!name.contains("13812345678"));
        let body =
            json!({"code": 0, "data": {"phone": "", "email": "user@example.com", "id": "u-1"}});
        assert_eq!(
            parse_raccoon_account_name(&body).unwrap(),
            "小浣熊 u***@example.com"
        );
        let body = json!({"code": 0, "data": {"id": "u-1"}});
        assert_eq!(parse_raccoon_account_name(&body).unwrap(), "小浣熊 u-1");
    }

    #[test]
    fn raccoon_profile_name_rejects_bad_envelopes_and_empty_fields() {
        for body in [
            json!({"code": 500, "data": {"name": "不该采用"}}),
            json!({"data": {"name": "不该采用"}}),
            json!({"code": 0}),
            json!({"code": 0, "data": {"name": "\n", "phone": "12", "email": "bad", "id": " "}}),
        ] {
            assert!(parse_raccoon_account_name(&body).is_err());
        }
    }

    #[test]
    fn raccoon_placeholder_detection_is_strict() {
        let token = raccoon_jwt("pu-test");
        assert!(is_raccoon_placeholder_name(
            RACCOON_LOCAL_PLACEHOLDER,
            &token
        ));
        assert!(is_raccoon_placeholder_name("小浣熊 pu-test", &token));
        assert!(!is_raccoon_placeholder_name("小浣熊 我的账号", &token));
        assert!(!is_raccoon_placeholder_name("小浣熊 pu-other", &token));
    }

    #[test]
    fn raccoon_import_only_replaces_generated_names() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-raccoon-name-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("create isolated home");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);
        let token = raccoon_jwt("pu-import-test");
        let (id, created, name) =
            upsert_raccoon_import_entry("小浣熊 pu-import-test", &token, "").unwrap();
        assert!(created);
        assert_eq!(name, "小浣熊 pu-import-test");
        let (same_id, created, name) = upsert_raccoon_import_entry("真实昵称", &token, "").unwrap();
        assert_eq!(same_id, id);
        assert!(!created);
        assert_eq!(name, "真实昵称");
        let (_, _, name) = upsert_raccoon_import_entry("另一昵称", &token, "").unwrap();
        assert_eq!(name, "真实昵称", "重复导入不能覆盖自定义名称");
    }

    fn bill(biz_type: &str, event_name: &str, points: Value, created_at: &str) -> Value {
        json!({
            "bill_id": format!("bill-{biz_type}-{points}"),
            "biz_type": biz_type,
            "event_name": event_name,
            "points": points,
            "created_at": created_at,
        })
    }

    #[test]
    fn raccoon_bills_sum_only_today_actual_consumption_in_cst() {
        let data = json!({"items": [
            bill("desktop", "桌面端 LLM 对话消耗", json!(-1.5), "2026-12-27T00:00:01+08:00"),
            bill("desktop", "桌面端 LLM 对话消耗", json!("-2.5"), "2026-12-27T23:59:59+08:00"),
            bill("daily_expire", "每日积分过期", json!(-300), "2026-12-27T12:00:00+08:00"),
            bill("refund_deduct", "退款扣除", json!(-50), "2026-12-27T12:00:00+08:00"),
            bill("daily_grant", "每日积分发放", json!(300), "2026-12-27T12:00:00+08:00"),
            bill("desktop", "昨日消耗", json!(-99), "2026-12-26T23:59:59+08:00"),
            bill("desktop", "不应继续读取", json!(-100), "2026-12-26T12:00:00+08:00"),
        ]});
        let (consumed, previous) =
            raccoon_bill_page_consumed(&data, "2026-12-27").expect("汇总官方流水");
        assert_eq!(consumed, 4.0);
        assert!(previous, "遇到昨日记录后应停止本页汇总");
    }

    #[test]
    fn raccoon_bills_empty_page_is_real_zero() {
        let data = json!({"items": []});
        assert_eq!(
            raccoon_bill_page_consumed(&data, "2026-12-27"),
            Ok((0.0, false))
        );
    }

    #[test]
    fn raccoon_bills_reject_incomplete_rows_instead_of_partial_totals() {
        for data in [
            json!({}),
            json!({"items": [{"points": -1}]}),
            json!({"items": [{"created_at": "bad", "points": -1}]}),
            json!({"items": [{"created_at": "2026-12-27T12:00:00+08:00"}]}),
        ] {
            assert!(
                raccoon_bill_page_consumed(&data, "2026-12-27").is_err(),
                "不完整数据不得被当成完整消耗：{data}"
            );
        }
    }

    #[test]
    fn raccoon_daily_consumption_walks_cursors_until_previous_day() {
        // 与 `fetch_raccoon_daily_consumed` 同一判据的纯走查：has_more + next_cursor ⇒ 续页，
        // 遇到昨日记录 ⇒ 停止；重复游标 ⇒ 报错（不产出半截合计）。
        let page1 = json!({
            "items": [bill("desktop", "第一笔", json!(-1.5), "2026-12-27T23:00:00+08:00")],
            "has_more": true, "next_cursor": "cursor-2",
        });
        let page2 = json!({
            "items": [
                bill("desktop", "第二笔", json!(-2.5), "2026-12-27T12:00:00+08:00"),
                bill("desktop", "昨日消耗", json!(-100), "2026-12-26T23:00:00+08:00"),
            ],
            "has_more": true, "next_cursor": "cursor-3",
        });
        let mut seen: HashSet<String> = HashSet::new();
        let mut total = 0.0;
        let mut walked = 0usize;
        for page in [page1, page2] {
            let (page_total, reached_previous_day) =
                raccoon_bill_page_consumed(&page, "2026-12-27").expect("汇总页");
            total += page_total;
            walked += 1;
            if reached_previous_day || page.get("has_more").and_then(Value::as_bool) != Some(true) {
                break;
            }
            let next = page
                .get("next_cursor")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .expect("next_cursor");
            assert!(seen.insert(next.to_string()), "重复游标必须被识别：{next}");
        }
        assert_eq!(walked, 2, "昨日记录后停止翻页");
        assert_eq!(total, 4.0);
    }

    #[test]
    fn raccoon_daily_consumption_rejects_has_more_without_cursor() {
        // has_more=true 但缺 next_cursor ⇒ fetch 侧必须报错，不能返回半截合计。
        let broken = json!({
            "items": [bill("desktop", "消耗", json!(-1), "2026-12-27T12:00:00+08:00")],
            "has_more": true,
        });
        let next = broken
            .get("next_cursor")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        assert!(next.is_none(), "缺游标时 fetch 侧报错，不产出合计");
    }

    #[test]
    fn daily_consumption_is_scoped_to_its_cst_day_and_preserves_unknown() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-raccoon-daily-consumption-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("create isolated home");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);
        let added = add_account("raccoon", "小浣熊", "test-token", None).expect("添加账号");
        let id = added["id"].as_str().expect("账号 ID").to_string();
        {
            let mut store = load_store().expect("读取账号");
            let account = store.accounts.first_mut().expect("小浣熊账号");
            account.daily_consumption = Some(DailyConsumption {
                day: raccoon_today(),
                consumed: None,
                updated_at: 123,
                error: Some("官方流水暂不可用".into()),
            });
            save_store(&store).expect("保存今日失败快照");
        }
        let listed = list_accounts_for(Some("raccoon")).expect("读取今日快照");
        assert_eq!(listed["accounts"][0]["id"], id);
        assert!(listed["accounts"][0]["dailyConsumed"].is_null());
        assert_eq!(listed["accounts"][0]["dailyConsumedAt"], 123);
        assert_eq!(
            listed["accounts"][0]["dailyConsumedError"],
            "官方流水暂不可用"
        );
        {
            let mut store = load_store().expect("读取账号");
            store.accounts[0].daily_consumption = Some(DailyConsumption {
                day: "2000-01-01".into(),
                consumed: Some(88.0),
                updated_at: 456,
                error: None,
            });
            save_store(&store).expect("保存昨日快照");
        }
        let listed = list_accounts_for(Some("raccoon")).expect("读取昨日快照");
        assert!(listed["accounts"][0]["dailyConsumed"].is_null());
        assert!(listed["accounts"][0]["dailyConsumedAt"].is_null());
        assert!(listed["accounts"][0]["dailyConsumedError"].is_null());
    }

    #[test]
    fn old_account_json_without_daily_consumption_still_deserializes() {
        let old = json!({
            "id": "old", "provider": "raccoon", "name": "旧账号", "credential": "token"
        });
        let account: Account = serde_json::from_value(old).expect("兼容旧账号 JSON");
        assert!(account.daily_consumption.is_none());
        assert!(account.enabled);
    }

    /// 豆包用户名来自 `/chat/` 的 SSR `window._ROUTER_DATA`；后面还有别的 `<script>`
    /// 时必须只解析前一段 JSON。
    #[test]
    fn reads_doubao_username_from_router_data() {
        let html = r#"<!doctype html><html><body>
<script>window._ROUTER_DATA = {"loaderData":{"chat_layout":{"chat_layout":{"accountInfo":{"data":{"name":"Jack","screen_name":"jack","mobile":"151******11"}}}}}};</script>
<script>console.log("after")</script></body></html>"#;
        assert_eq!(parse_doubao_username(html).as_deref(), Some("Jack"));
    }

    /// `name` 为空时回落 `screen_name`；两者都没有 ⇒ `None`（调用方回落占位名）。
    #[test]
    fn doubao_username_falls_back_to_screen_name() {
        let html = r#"<script>window._ROUTER_DATA = {"loaderData":{"chat_layout":{"chat_layout":{"accountInfo":{"data":{"name":"","screen_name":"jack"}}}}}};</script>"#;
        assert_eq!(parse_doubao_username(html).as_deref(), Some("jack"));
        assert_eq!(parse_doubao_username("<html>未登录</html>"), None);
        assert_eq!(
            parse_doubao_username(
                r#"<script>window._ROUTER_DATA = {"loaderData":{"chat_layout":{}}};</script>"#
            ),
            None
        );
    }

    /// 只回填旧版写死的两个合成名；用户自己起的名字一律不动。
    #[test]
    fn only_placeholder_names_are_backfilled() {
        assert!(is_doubao_placeholder_name(DOUBAO_LOCAL_PLACEHOLDER));
        assert!(is_doubao_placeholder_name(DOUBAO_WEB_PLACEHOLDER));
        assert!(!is_doubao_placeholder_name("Jack"));
        assert!(!is_doubao_placeholder_name("豆包"));
        assert!(!is_doubao_placeholder_name("我的豆包账号"));
    }

    /// ★ P2-8：豆包探测的 **401 / 403 / 302** 三种响应都必须判为凭据失效。
    /// 旧实现只认 401，403/302 会落到 `body_json` 被当成「非 JSON / 网络故障」入库。
    #[test]
    fn doubao_401_403_302_are_credential_rejected() {
        for status in [
            StatusCode::UNAUTHORIZED, // 401
            StatusCode::FORBIDDEN,    // 403
            StatusCode::FOUND,        // 302（redirect::Policy::none() 原样返回，不跟随）
        ] {
            assert!(
                doubao_credential_rejected_status(status),
                "HTTP {status} 必须判为豆包凭据失效"
            );
        }
    }

    /// 200 / 404 / 5xx 不在状态码层判凭据失效：200 交给业务码（如 710012001），
    /// 5xx / 连接错误仍按临时网络故障处理，不能把一次服务端抖动误判成 Cookie 过期。
    #[test]
    fn doubao_other_statuses_are_not_credential_rejected() {
        for status in [
            StatusCode::OK,
            StatusCode::NOT_FOUND,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::BAD_GATEWAY,
        ] {
            assert!(
                !doubao_credential_rejected_status(status),
                "HTTP {status} 不应在状态码层判凭据失效"
            );
        }
    }

    /// 三种状态产出的错误文案都必须被 [`is_credential_rejected`] 识别（决定**不落库**、
    /// 提示重新添加 Cookie）；而旧的网络/解析故障文案不得被误判为凭据失效。
    #[test]
    fn doubao_credential_message_is_classified_as_rejected() {
        for status in [401u16, 403, 302] {
            assert!(
                is_credential_rejected(DOUBAO_CREDENTIAL_INVALID_MESSAGE),
                "HTTP {status} 对应的凭据错误必须被 is_credential_rejected 识别"
            );
        }
        // 反例：网络 / 非 JSON 故障文案保持「非凭据」分类（旧 302 会走到的那条路径）。
        assert!(!is_credential_rejected("豆包 请求失败（HTTP 500）"));
        assert!(!is_credential_rejected("豆包 返回非 JSON 响应（HTTP 302）"));
        assert!(!is_credential_rejected(
            "豆包请求失败：connection reset by peer"
        ));
    }

    /// 回收站生命周期：删除 → 不在账号列表但可恢复 → 恢复 → 再次删除并彻底清理；
    /// 超过 30 天的条目在读取时被自动清理（凭据一并消失）。
    #[test]
    fn trash_soft_delete_restore_purge_and_expiry() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-external-trash-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("create isolated home");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);

        let (id, added) =
            upsert_account_entry("doubao", "回收站测试", "sessionid=trash", "").expect("添加账号");
        assert!(added);
        let listed = list_accounts_for(Some("doubao")).expect("列出账号");
        assert_eq!(listed["accounts"].as_array().map(Vec::len), Some(1));

        remove_account_for(&id, Some("doubao")).expect("移入回收站");
        assert_eq!(
            list_accounts_for(Some("doubao")).expect("列出账号")["accounts"]
                .as_array()
                .map(Vec::len),
            Some(0),
            "回收站账号不能出现在账号列表"
        );
        let trash = list_trash(Some("doubao")).expect("列出回收站");
        assert_eq!(trash["accounts"].as_array().map(Vec::len), Some(1));
        assert!(
            !trash.to_string().contains("sessionid=trash"),
            "回收站列表不能泄露凭据"
        );

        restore_account(&id, Some("doubao")).expect("恢复账号");
        assert_eq!(
            list_accounts_for(Some("doubao")).expect("列出账号")["accounts"]
                .as_array()
                .map(Vec::len),
            Some(1)
        );
        assert_eq!(
            list_trash(Some("doubao")).expect("列出回收站")["accounts"]
                .as_array()
                .map(Vec::len),
            Some(0)
        );

        remove_account_for(&id, Some("doubao")).expect("再次移入回收站");
        purge_account(&id, Some("doubao")).expect("彻底删除");
        assert_eq!(
            list_trash(Some("doubao")).expect("列出回收站")["accounts"]
                .as_array()
                .map(Vec::len),
            Some(0)
        );

        let (expired_id, _) =
            upsert_account_entry("doubao", "过期条目", "sessionid=old", "").expect("添加过期条目");
        remove_account_for(&expired_id, Some("doubao")).expect("移入回收站");
        {
            let mut store = load_store().expect("读 store");
            let account = store
                .accounts
                .iter_mut()
                .find(|account| account.id == expired_id)
                .expect("找到过期条目");
            account.deleted_at = Some(Utc::now().timestamp_millis() - TRASH_RETENTION_MS - 1);
            save_store(&store).expect("写 store");
        }
        assert_eq!(
            list_trash(Some("doubao")).expect("列出回收站")["accounts"]
                .as_array()
                .map(Vec::len),
            Some(0),
            "超过 30 天的回收站条目应在读取时清理"
        );
    }

    /// 删除 → 重新添加同一凭据 ⇒ 恢复原账号，不产生「活跃 + 回收站」两条同凭据记录。
    #[test]
    fn readding_trashed_credential_restores_instead_of_duplicating() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-external-readd-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("create isolated home");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);

        let added = add_account("doubao", "原账号", "sessionid=readd", None).expect("添加");
        let id = added["id"].as_str().expect("id").to_string();
        remove_account_for(&id, Some("doubao")).expect("移入回收站");

        let readded = add_account("doubao", "新名字", "sessionid=readd", None).expect("重新添加");
        assert_eq!(readded["id"].as_str(), Some(id.as_str()), "应恢复原账号");
        assert_eq!(readded["restored"], true, "应标记为恢复");

        let listed = list_accounts_for(Some("doubao")).expect("列出账号");
        assert_eq!(listed["accounts"].as_array().map(Vec::len), Some(1));
        assert_eq!(listed["accounts"][0]["name"], "新名字");
        assert_eq!(
            list_trash(Some("doubao")).expect("列出回收站")["accounts"]
                .as_array()
                .map(Vec::len),
            Some(0),
            "恢复后回收站不应残留同凭据条目"
        );
    }

    /// MiniMax 凭据归一化：四字段必填、userId 必须是纯数字（防拿别名 userID 入库）。
    #[test]
    fn minimax_credential_requires_four_fields_and_numeric_user_id() {
        let good = normalize_minimax_credential(
            r#"{"token":" t ","uuid":"u1","deviceId":"12345678","userId":"123456789"}"#,
        )
        .expect("合法四元组必须通过");
        let parsed: Value = serde_json::from_str(&good).expect("blob 仍是 JSON");
        assert_eq!(parsed["token"], "t");
        assert_eq!(parsed["userId"], "123456789");

        let alias = r#"{"token":"t","uuid":"u","deviceId":"12345678","userId":"l43Om9JxdBy1"}"#;
        assert!(normalize_minimax_credential(alias)
            .unwrap_err()
            .contains("纯数字"));
        let missing = r#"{"token":"t","uuid":"u","deviceId":"12345678"}"#;
        assert!(normalize_minimax_credential(missing)
            .unwrap_err()
            .contains("字段不全"));
        assert!(normalize_minimax_credential("not json").is_err());
    }

    /// upsert 路径（登录收割 / 备份导入）也必须拦住非纯数字 userId 的 MiniMax 凭据。
    #[test]
    fn upsert_rejects_minimax_credential_with_alias_user_id() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-external-upsert-minimax-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("create isolated home");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);

        let alias = r#"{"token":"t","uuid":"u","deviceId":"12345678","userId":"l43Om9JxdBy1"}"#;
        assert!(upsert_account_entry("minimax", "MiniMax", alias, "").is_err());

        let good = r#"{"token":"t","uuid":"u","deviceId":"12345678","userId":"123456789"}"#;
        let (first_id, created) =
            upsert_account_entry("minimax", "MiniMax", good, "").expect("首次写入");
        assert!(created);
        let (second_id, created_again) =
            upsert_account_entry("minimax", "MiniMax", good, "").expect("重复写入");
        assert_eq!(second_id, first_id, "同凭据 upsert 不应新建账号");
        assert!(!created_again);
        let listed = list_accounts_for(Some("minimax")).expect("列出账号");
        assert_eq!(listed["accounts"].as_array().map(Vec::len), Some(1));
    }

    /// 刷新 MiniMax 账号：没有余额接口 ⇒ 跳过且不写 error，绝不把正常账号标成
    /// 「未知积分来源」（登录/导入后的 finishLogin 与页面自动刷新都会调这里）。
    #[tokio::test]
    async fn minimax_refresh_is_skipped_without_setting_error() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-external-refresh-minimax-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("create isolated home");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);

        let good = r#"{"token":"t","uuid":"u","deviceId":"12345678","userId":"123456789"}"#;
        add_account("minimax", "MiniMax", good, None).expect("添加");

        let refreshed = refresh_provider(Some("minimax"))
            .await
            .expect("刷新必须成功");
        let rows = refreshed["accounts"].as_array().expect("accounts 数组");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["ok"], true);
        assert_eq!(rows[0]["skipped"], true);
        // 刷新行与账号列表行字段对齐：成功时显式给出 error: null（前端合并时用它清掉旧错误），
        // 并带上启停 / 自动签到与失败诊断字段。
        assert!(rows[0]["error"].is_null());
        assert_eq!(rows[0]["enabled"], true);
        assert_eq!(rows[0]["autoCheckin"], false);

        let listed = list_accounts_for(Some("minimax")).expect("列出账号");
        assert!(
            listed["accounts"][0]["error"].is_null(),
            "不得写入 last_error"
        );
        assert_eq!(listed["accounts"][0]["state"], "ready");
    }
}
