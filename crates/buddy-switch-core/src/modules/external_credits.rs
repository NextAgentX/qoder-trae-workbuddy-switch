//! 用户主动添加的第三方积分来源（豆包、Loomy、商汤小浣熊）。
//!
//! 这些服务不是 WorkBuddy Switch 的可切换客户端平台；本模块只保管用户提供的会话，
//! 查询余额并把脱敏结果呈现在「用量 → 积分」。凭据文件沿用本仓 owner-only 原子写入。

use chrono::Utc;
use reqwest::{header, Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

use super::config::{atomic_write, ensure_private_dir, store_dir};

const FILE_NAME: &str = "external_credit_accounts.json";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const DOUBAO_DETAIL: &str = "https://www.doubao.com/alice/ug/campaign/v3/detail/";
/// 豆包凭据被拒（HTTP 401/403/302 或业务码 710012001）时的统一文案。
/// `is_credential_rejected` 靠其中「登录凭据已失效」子串识别，决定**不落库**。
const DOUBAO_CREDENTIAL_INVALID_MESSAGE: &str = "豆包登录凭据已失效，请重新添加 Cookie";
const LOOMY_RECORDS: &str =
    "https://loomyad.xunfei.cn/api/v1/points/records?pageNo=1&pageSize=1&recordType=all";
const RACCOON_BALANCE: &str = "https://xiaohuanxiong.com/api/web/points/v1/balance";
const RACCOON_REFRESH: &str = "https://xiaohuanxiong.com/api/web/auth/v1/refresh";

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
    #[serde(default)]
    pub(crate) updated_at: Option<i64>,
    #[serde(default)]
    pub(crate) last_error: Option<String>,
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
}

/// Read credentials for one provider for the local gateway router.
///
/// This is separate from `list_accounts_for`, whose serialized response is
/// explicitly credential-free.
pub fn gateway_accounts(provider: &str) -> Result<Vec<GatewayAccount>, String> {
    provider_label(provider).ok_or("暂不支持该积分来源")?;
    let store = load_store()?;
    Ok(store
        .accounts
        .into_iter()
        .filter(|account| account.provider == provider)
        .map(|account| GatewayAccount {
            id: account.id,
            provider: account.provider,
            name: account.name,
            credential: account.credential,
            refresh_credential: account.refresh_credential,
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
        _ => None,
    }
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
    Ok(json!({
        "accounts": store.accounts.iter()
            .filter(|account| provider.is_none_or(|provider| account.provider == provider))
            .map(|account| json!({
            "id": account.id,
            "provider": account.provider,
            "name": account.name,
            "remaining": account.remaining,
            "dailyRemaining": account.daily_remaining,
            "unit": match account.provider.as_str() { "doubao" => "额度", _ => "积分" },
            "updatedAt": account.updated_at,
            "error": account.last_error,
        })).collect::<Vec<_>>(),
    }))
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
    if credential.is_empty() && !(provider == "raccoon" && !refresh_credential.is_empty()) {
        return Err("凭据不能为空".into());
    }
    let _guard = lock_store();
    let mut store = load_store()?;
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
        updated_at: None,
        last_error: None,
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
        .filter(|account| account_ids.is_empty() || account_ids.iter().any(|id| id == &account.id))
        .map(super::external_accounts_backup::export_record)
        .collect())
}

/// 按「同 provider + 同凭据」 upsert 一条账号。
///
/// 返回 `true` = 新增，`false` = 命中既有记录（只更新名称，不重复添加）。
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
    let _guard = lock_store();
    let mut store = load_store()?;
    if let Some(existing) = store
        .accounts
        .iter_mut()
        .find(|account| account.provider == provider && account.credential == credential)
    {
        // 命中既有账号：只更新名称（用户可能在新机器上改过名字）。
        // 凭据相同 ⇒ 不动余额快照，下一次刷新自然会覆盖。
        let id = existing.id.clone();
        let trimmed = name.trim();
        if !trimmed.is_empty() && trimmed != existing.name {
            existing.name = trimmed.to_string();
            save_store(&store)?;
        }
        return Ok((id, false));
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
        credential: credential.to_string(),
        refresh_credential: refresh_credential.trim().to_string(),
        remaining: None,
        daily_remaining: None,
        updated_at: None,
        last_error: None,
    });
    save_store(&store)?;
    Ok((id, true))
}

pub fn remove_account_for(account_id: &str, provider: Option<&str>) -> Result<Value, String> {
    if let Some(provider) = provider {
        provider_label(provider).ok_or("暂不支持该积分来源")?;
    }
    let _guard = lock_store();
    let mut store = load_store()?;
    let before = store.accounts.len();
    store.accounts.retain(|account| {
        account.id != account_id || provider.is_some_and(|provider| account.provider != provider)
    });
    if before == store.accounts.len() {
        return Err("第三方积分账号不存在".into());
    }
    save_store(&store)?;
    Ok(json!({ "ok": true }))
}

/// 逐个刷新，单账号失败时保留其他来源结果，并显式携带错误而不伪造 0。
pub async fn refresh_all() -> Result<Value, String> {
    refresh_provider(None).await
}

pub async fn refresh_provider(provider: Option<&str>) -> Result<Value, String> {
    if let Some(provider) = provider {
        provider_label(provider).ok_or("暂不支持该积分来源")?;
    }
    let mut store = load_store()?;
    let client = Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("创建积分查询客户端失败：{error}"))?;
    let mut rows = Vec::with_capacity(store.accounts.len());
    for account in &mut store.accounts {
        if provider.is_some_and(|provider| account.provider != provider) {
            continue;
        }
        let result = match account.provider.as_str() {
            "doubao" => fetch_doubao(&client, account).await,
            "loomy" => fetch_loomy(&client, account).await,
            "raccoon" => fetch_raccoon(&client, account).await,
            _ => Err("未知积分来源".to_string()),
        };
        match result {
            Ok(balance) => {
                account.remaining = Some(balance.remaining);
                account.daily_remaining = balance.daily_remaining;
                account.updated_at = Some(Utc::now().timestamp_millis());
                account.last_error = None;
                rows.push(json!({
                    "id": account.id,
                    "provider": account.provider,
                    "name": account.name,
                    "ok": true,
                    "remaining": balance.remaining,
                    "dailyRemaining": balance.daily_remaining,
                    "unit": balance.unit,
                    "updatedAt": account.updated_at,
                }));
            }
            Err(error) => {
                account.last_error = Some(error.clone());
                rows.push(json!({
                    "id": account.id,
                    "provider": account.provider,
                    "name": account.name,
                    "ok": false,
                    "remaining": account.remaining,
                    "dailyRemaining": account.daily_remaining,
                    "updatedAt": account.updated_at,
                    "error": error,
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
                account.updated_at = refreshed.updated_at;
                account.last_error = refreshed.last_error.clone();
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
        updated_at: None,
        last_error: None,
    };
    fetch_doubao(&client, &account)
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

async fn fetch_loomy(client: &Client, account: &Account) -> Result<Balance, String> {
    let response = client
        .get(LOOMY_RECORDS)
        .header("token", &account.credential)
        .send()
        .await
        .map_err(|error| format!("Loomy 请求失败：{error}"))?;
    if response.status() == StatusCode::UNAUTHORIZED || response.status() == StatusCode::FORBIDDEN {
        return Err("Loomy 登录态已失效，请重新添加 session".into());
    }
    let body = body_json(response, "Loomy").await?;
    let code = body.get("code").map(code_string).unwrap_or_default();
    if code == "100002" || code == "020002" {
        return Err("Loomy 登录态已失效，请重新添加 session".into());
    }
    if !matches!(code.as_str(), "000000" | "0") {
        return Err(format!("Loomy 接口返回异常（code {code}）"));
    }
    let data = body
        .pointer("/data/data")
        .or_else(|| body.get("data"))
        .unwrap_or(&body);
    let permanent = number(data.get("balance")).ok_or("Loomy 响应缺少余额字段，未更新积分")?;
    let daily = number(data.get("dailyBalance"));
    let remaining =
        number(data.get("availableBalance")).unwrap_or(permanent + daily.unwrap_or(0.0));
    Ok(Balance {
        remaining,
        daily_remaining: daily,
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
            return Err("小浣熊续期响应缺少 access token，请重新添加登录凭据".into());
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
    let response = response.ok_or("小浣熊缺少访问凭据，请重新添加 token")?;
    if response.status() == StatusCode::UNAUTHORIZED || response.status() == StatusCode::FORBIDDEN {
        return Err("小浣熊登录态已失效，请重新添加 token".into());
    }
    let body = body_json(response, "小浣熊").await?;
    let code = body
        .get("code")
        .map(code_string)
        .unwrap_or_else(|| "0".to_string());
    if code == "200001" || code == "200003" {
        return Err("小浣熊登录态已失效，请重新添加 token".into());
    }
    if code != "0" {
        return Err(format!("小浣熊接口返回异常（code {code}）"));
    }
    let data = body.get("data").unwrap_or(&body);
    let remaining =
        number(data.get("available_points")).ok_or("小浣熊响应缺少可用积分字段，未更新余额")?;
    Ok(Balance {
        remaining,
        daily_remaining: None,
        unit: "积分",
    })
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
