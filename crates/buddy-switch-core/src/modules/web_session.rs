//! WorkBuddy 网页登录态（codebuddy.cn cookie jar）托管与静默重登（issue #340）。
//!
//! 这里不保存用户密码，只保存用户在浏览器登录 codebuddy.cn 后的 cookie jar 与当时
//! 的 User-Agent，用于在插件 refresh token 被上游拒绝（12153 / 401 / 403）时，
//! 按官方插件协议重新换取一组 access/refresh token，且**不调用旧的
//! `/v2/plugin/auth/token/refresh`**。
//!
//! ## 边界与安全约定
//!
//! - 仅支持国内版（codebuddy.cn）；国际版 workbuddy.ai 的网页会话协议不同，明确拒绝。
//! - cookie jar + UA 以密文落盘到 `{store_dir}/web_sessions/{region}-{account}.bin`：
//!   Windows 用 DPAPI（当前用户作用域）；其他平台用 AES-256-GCM + 本机 0600 密钥文件。
//!   明文不写入账号库、导出包、日志或错误消息。
//! - 体检（health check）与静默重登共用同一套 302 链路处理：当只有 `_pre_auth_session`
//!   时，`GET /console/account` 会经过 `/auth-v2/...` 自动换出新 `session*` 并回写 jar。
//! - 静默重登是自动动作：从自动刷新链路进入时必须尊重 `automationPausedAt`；手动入口
//!   由用户显式触发，允许对暂停账号执行。
//! - 每次失败/成功都写一条审计（step / status / requestId / 结果），不包含 cookie / token。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::modules::account;
use crate::modules::config::{
    atomic_write_bytes, ensure_private_dir, norm_ts, now_ms, store_dir, WORKBUDDY_API_PREFIX,
};
use crate::modules::region::{region_spec, Region};

const CONSOLE_HOST: &str = "www.codebuddy.cn";
const CONSOLE_ORIGIN: &str = "https://www.codebuddy.cn";
const CONSOLE_ACCOUNT_URL: &str = "https://www.codebuddy.cn/console/account";
const FILE_MAGIC: &[u8] = b"BSWS1";
const AUDIT_LIMIT: usize = 24;
const EXPIRING_SOON_MS: i64 = 24 * 60 * 60 * 1000;
const PRE_AUTH_ESTIMATE_MS: i64 = 8 * 60 * 60 * 1000;
const HEALTH_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const HEALTH_FIRST_DELAY: Duration = Duration::from_secs(60);

#[cfg(not(target_os = "windows"))]
use aes_gcm::aead::{Aead, AeadCore, OsRng};
#[cfg(not(target_os = "windows"))]
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
#[cfg(not(target_os = "windows"))]
use rand_core::RngCore;

#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{LocalFree, HLOCAL};
#[cfg(target_os = "windows")]
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB,
};

static HTTP_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
static ACCOUNT_LOCKS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
    OnceLock::new();
static HEALTH_SCHEDULER_STARTED: OnceLock<bool> = OnceLock::new();
/// 跨账号串行化 `/console/auth/login` 流程，配合最小间隔避免多账号同时重登触发风控。
static LOGIN_FLOW_GATE: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static LAST_LOGIN_FLOW_AT_MS: OnceLock<Mutex<i64>> = OnceLock::new();
/// 静默重登失败后的指数退避（15s → 30s → 60s → … 上限 5 分钟）；重新绑定即清零。
static RECOVERY_BACKOFF: OnceLock<Mutex<HashMap<String, (u32, i64)>>> = OnceLock::new();
const LOGIN_FLOW_MIN_INTERVAL_MS: i64 = 2_000;
const RECOVERY_BACKOFF_BASE_MS: i64 = 15_000;
const RECOVERY_BACKOFF_MAX_MS: i64 = 5 * 60_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct WebCookie {
    name: String,
    value: String,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    path: String,
    /// epoch 毫秒；来自 cookie 自身 exp 或 Set-Cookie 的 Max-Age/Expires。
    #[serde(default)]
    expires_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct WebSessionAudit {
    at: i64,
    action: String,
    step: String,
    ok: bool,
    #[serde(default)]
    http_status: Option<u16>,
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WebSessionRecord {
    version: u32,
    account_id: String,
    /// 网页登录态绑定的 uid（由 `/console/account` 校验得到）。
    #[serde(default)]
    uid: String,
    cookies: Vec<WebCookie>,
    user_agent: String,
    saved_at: i64,
    #[serde(default)]
    session_expires_at: Option<i64>,
    #[serde(default)]
    sso_expires_at: Option<i64>,
    #[serde(default)]
    last_checked_at: Option<i64>,
    #[serde(default)]
    last_check_status: Option<u16>,
    #[serde(default)]
    last_check_ok: Option<bool>,
    #[serde(default)]
    last_error: Option<String>,
    /// "expired" | "network" | "protocol"；仅用于状态展示与自动重登短路。
    #[serde(default)]
    last_error_kind: Option<String>,
    /// 服务端明确判定登录态失效（登录页 / 401 / 403）。重新绑定后清除。
    #[serde(default)]
    server_expired: bool,
    #[serde(default)]
    last_success_at: Option<i64>,
    #[serde(default)]
    last_recovery_at: Option<i64>,
    #[serde(default)]
    last_recovery_ok: Option<bool>,
    #[serde(default)]
    audit: Vec<WebSessionAudit>,
}

#[derive(Debug, Clone)]
struct HttpReply {
    status: u16,
    location: Option<String>,
    body: String,
    set_cookies: Vec<String>,
    request_id: Option<String>,
}

#[derive(Debug, Clone)]
struct CheckOutcome {
    ok: bool,
    expired: bool,
    network_error: bool,
    status: Option<u16>,
    request_id: Option<String>,
    uid: Option<String>,
    message: Option<String>,
}

impl CheckOutcome {
    fn ok(status: u16, request_id: Option<String>, uid: Option<String>) -> Self {
        Self {
            ok: true,
            expired: false,
            network_error: false,
            status: Some(status),
            request_id,
            uid,
            message: None,
        }
    }

    fn expired(
        status: Option<u16>,
        request_id: Option<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            ok: false,
            expired: true,
            network_error: false,
            status,
            request_id,
            uid: None,
            message: Some(message.into()),
        }
    }

    fn network(status: Option<u16>, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            expired: false,
            network_error: true,
            status,
            request_id: None,
            uid: None,
            message: Some(message.into()),
        }
    }

    fn protocol(
        status: Option<u16>,
        request_id: Option<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            ok: false,
            expired: false,
            network_error: false,
            status,
            request_id,
            uid: None,
            message: Some(message.into()),
        }
    }
}

#[derive(Debug, Clone)]
struct RecoveryTokens {
    access_token: String,
    refresh_token: String,
    data: Value,
}

/// 该 region 是否支持网页登录态托管（目前仅 codebuddy.cn）。
pub fn is_supported_region(region: Region) -> bool {
    region == Region::Cn
}

fn sessions_dir() -> PathBuf {
    store_dir().join("web_sessions")
}

fn safe_account_file_name(region: Region, account_id: &str) -> String {
    let mut safe = String::with_capacity(account_id.len());
    for ch in account_id.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            safe.push(ch);
        } else {
            safe.push('_');
        }
    }
    if safe.is_empty() {
        safe.push_str("unknown");
    }
    format!("{}-{safe}.bin", region.as_str())
}

pub(crate) fn session_file_for(region: Region, account_id: &str) -> PathBuf {
    sessions_dir().join(safe_account_file_name(region, account_id))
}

fn client() -> Result<&'static reqwest::Client, String> {
    HTTP_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(20))
                .connect_timeout(Duration::from_secs(10))
                .build()
                .map_err(|e| format!("初始化网页会话 HTTP 客户端失败: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn account_lock(region: Region, account_id: &str) -> Arc<tokio::sync::Mutex<()>> {
    let map = ACCOUNT_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let key = format!("{}:{account_id}", region.as_str());
    let mut guard = map.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    guard
        .entry(key)
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

fn recovery_backoff_remaining_ms(region: Region, account_id: &str) -> i64 {
    let key = format!("{}:{account_id}", region.as_str());
    let guard = RECOVERY_BACKOFF.get_or_init(|| Mutex::new(HashMap::new()));
    let map = guard
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    map.get(&key)
        .map(|(_, until)| (*until - now_ms()).max(0))
        .unwrap_or(0)
}

fn note_recovery_failure(region: Region, account_id: &str) {
    let key = format!("{}:{account_id}", region.as_str());
    let guard = RECOVERY_BACKOFF.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = guard
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let entry = map.entry(key).or_insert((0, 0));
    entry.0 = entry.0.saturating_add(1);
    let shift = entry.0.saturating_sub(1).min(6) as u32;
    let delay = RECOVERY_BACKOFF_BASE_MS
        .saturating_mul(1i64 << shift)
        .min(RECOVERY_BACKOFF_MAX_MS);
    entry.1 = now_ms().saturating_add(delay);
}

fn clear_recovery_backoff(region: Region, account_id: &str) {
    let key = format!("{}:{account_id}", region.as_str());
    let guard = RECOVERY_BACKOFF.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = guard
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    map.remove(&key);
}

// ---------------------------------------------------------------------------
// 加密落盘
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
fn seal_bytes(plain: &[u8], _dir: &Path) -> Result<Vec<u8>, String> {
    unsafe {
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: plain.len() as u32,
            pbData: plain.as_ptr() as *mut u8,
        };
        let mut data_out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        CryptProtectData(&data_in, None, None, None, None, 0, &mut data_out)
            .map_err(|e| format!("DPAPI CryptProtectData failed: {e}"))?;
        if data_out.pbData.is_null() || data_out.cbData == 0 {
            return Err("DPAPI 返回空密文".to_string());
        }
        let slice = std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize);
        let mut result = FILE_MAGIC.to_vec();
        result.extend_from_slice(slice);
        let _ = LocalFree(HLOCAL(data_out.pbData as _));
        Ok(result)
    }
}

#[cfg(target_os = "windows")]
fn open_bytes(payload: &[u8], _dir: &Path) -> Result<Vec<u8>, String> {
    if !payload.starts_with(FILE_MAGIC) {
        return Err("网页登录态文件格式不受支持".to_string());
    }
    let encrypted = &payload[FILE_MAGIC.len()..];
    unsafe {
        let data_in = CRYPT_INTEGER_BLOB {
            cbData: encrypted.len() as u32,
            pbData: encrypted.as_ptr() as *mut u8,
        };
        let mut data_out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        CryptUnprotectData(&data_in, None, None, None, None, 0, &mut data_out)
            .map_err(|e| format!("无法解密网页登录态（可能更换了系统用户）: {e}"))?;
        if data_out.pbData.is_null() || data_out.cbData == 0 {
            return Err("DPAPI 返回空明文".to_string());
        }
        let slice = std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(HLOCAL(data_out.pbData as _));
        Ok(result)
    }
}

#[cfg(not(target_os = "windows"))]
fn local_key(dir: &Path) -> Result<[u8; 32], String> {
    let key_path = dir.join(".web_session.key");
    if let Ok(bytes) = std::fs::read(&key_path) {
        if bytes.len() == 32 {
            return Ok(bytes.try_into().unwrap_or([0u8; 32]));
        }
    }
    let mut key = [0u8; 32];
    OsRng.fill_bytes(&mut key);
    ensure_private_dir(dir).map_err(|e| format!("创建网页登录态目录失败: {e}"))?;
    atomic_write_bytes(&key_path, &key).map_err(|e| format!("写入网页登录态密钥失败: {e}"))?;
    Ok(key)
}

#[cfg(not(target_os = "windows"))]
fn seal_bytes(plain: &[u8], dir: &Path) -> Result<Vec<u8>, String> {
    let key = local_key(dir)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| "初始化会话密钥失败".to_string())?;
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let ciphertext = cipher
        .encrypt(&nonce, plain)
        .map_err(|e| format!("加密网页登录态失败: {e}"))?;
    let mut out = FILE_MAGIC.to_vec();
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

#[cfg(not(target_os = "windows"))]
fn open_bytes(payload: &[u8], dir: &Path) -> Result<Vec<u8>, String> {
    if !payload.starts_with(FILE_MAGIC) || payload.len() <= FILE_MAGIC.len() + 12 {
        return Err("网页登录态文件格式不受支持".to_string());
    }
    let key = local_key(dir)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| "初始化会话密钥失败".to_string())?;
    let nonce = &payload[FILE_MAGIC.len()..FILE_MAGIC.len() + 12];
    let ciphertext = &payload[FILE_MAGIC.len() + 12..];
    cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|e| format!("解密网页登录态失败: {e}"))
}

fn record_path(region: Region, account_id: &str) -> PathBuf {
    session_file_for(region, account_id)
}

fn record_dir() -> PathBuf {
    sessions_dir()
}

fn save_record_to(path: &Path, dir: &Path, record: &WebSessionRecord) -> Result<(), String> {
    ensure_private_dir(dir).map_err(|e| format!("创建网页登录态目录失败: {e}"))?;
    let plain = serde_json::to_vec(record).map_err(|e| format!("序列化网页登录态失败: {e}"))?;
    let sealed = seal_bytes(&plain, dir)?;
    atomic_write_bytes(path, &sealed).map_err(|e| format!("写入网页登录态失败: {e}"))
}

fn load_record_from(path: &Path, dir: &Path) -> Result<WebSessionRecord, String> {
    let payload = std::fs::read(path).map_err(|e| format!("读取网页登录态失败: {e}"))?;
    let plain = open_bytes(&payload, dir)?;
    serde_json::from_slice(&plain).map_err(|e| format!("解析网页登录态失败: {e}"))
}

fn save_record(region: Region, record: &WebSessionRecord) -> Result<(), String> {
    let dir = record_dir();
    let path = record_path(region, &record.account_id);
    save_record_to(&path, &dir, record)
}

fn load_record(region: Region, account_id: &str) -> Result<WebSessionRecord, String> {
    let dir = record_dir();
    let path = record_path(region, account_id);
    if !path.exists() {
        return Err("该账号未绑定网页登录态".to_string());
    }
    load_record_from(&path, &dir)
}

/// 账号是否绑定过网页登录态（不验证内容，仅用于刷新失败分支快速短路）。
pub fn has_bound_session(region: Region, account_id: &str) -> bool {
    is_supported_region(region) && record_path(region, account_id).exists()
}

/// 清除某账号的网页登录态密文文件（幂等）。
pub fn clear_session(region: Region, account_id: &str) -> Result<Value, String> {
    if !is_supported_region(region) {
        return Err("网页登录态目前仅支持国内版 WorkBuddy".to_string());
    }
    let path = record_path(region, account_id);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("删除网页登录态失败: {e}"))?;
    }
    clear_recovery_backoff(region, account_id);
    Ok(unbound_summary(true))
}

// ---------------------------------------------------------------------------
// cookie 解析 / jar 合并 / 过期时间
// ---------------------------------------------------------------------------

fn is_valid_cookie_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_graphic() && b != b'=' && b != b';' && b != b',')
}

fn has_control_chars(value: &str) -> bool {
    value.chars().any(|ch| ch.is_control())
}

fn parse_expiration_date_ms(raw: &str) -> Option<i64> {
    let parsed = DateTime::parse_from_rfc2822(raw).ok()?;
    Some(parsed.timestamp_millis())
}

fn cookie_from_set_cookie(header: &str, request_url: &reqwest::Url, now: i64) -> Option<WebCookie> {
    let mut parts = header.split(';');
    let first = parts.next()?.trim();
    let (name, value) = first.split_once('=')?;
    let name = name.trim();
    if !is_valid_cookie_name(name) {
        return None;
    }
    let mut cookie = WebCookie {
        name: name.to_string(),
        value: value.trim().to_string(),
        domain: request_url.host_str().unwrap_or(CONSOLE_HOST).to_string(),
        path: "/".to_string(),
        expires_at: None,
    };
    for attr in parts {
        let attr = attr.trim();
        let Some((key, val)) = attr.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let val = val.trim();
        match key.as_str() {
            "domain" => {
                if !val.is_empty() {
                    cookie.domain = val.to_string();
                }
            }
            "path" => {
                if val.starts_with('/') {
                    cookie.path = val.to_string();
                }
            }
            "max-age" => {
                if let Ok(seconds) = val.parse::<i64>() {
                    cookie.expires_at = Some(now + seconds.max(0) * 1000);
                }
            }
            "expires" => {
                if let Some(ms) = parse_expiration_date_ms(val) {
                    cookie.expires_at = Some(ms);
                }
            }
            _ => {}
        }
    }
    Some(cookie)
}

fn cookie_from_json(item: &Value) -> Option<WebCookie> {
    let name = item.get("name")?.as_str()?.trim();
    let value = item.get("value")?.as_str()?.trim();
    if !is_valid_cookie_name(name) || has_control_chars(value) {
        return None;
    }
    let domain = item
        .get("domain")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(".codebuddy.cn")
        .to_string();
    let path = item
        .get("path")
        .and_then(Value::as_str)
        .filter(|v| v.starts_with('/'))
        .unwrap_or("/")
        .to_string();
    let expires_at = item
        .get("expirationDate")
        .or_else(|| item.get("expires"))
        .and_then(Value::as_f64)
        .map(|secs| (secs * 1000.0) as i64)
        .filter(|ms| *ms > 0);
    Some(WebCookie {
        name: name.to_string(),
        value: value.to_string(),
        domain,
        path,
        expires_at,
    })
}

/// 接受浏览器扩展导出的 JSON cookie 数组 / Playwright storageState，或直接粘贴的
/// `Cookie` 头字符串。只保留 codebuddy.cn 域的 cookie，拒绝控制字符（避免头注入）。
fn parse_manual_cookies(input: &str) -> Result<Vec<WebCookie>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("请粘贴 codebuddy.cn 的 Cookie".to_string());
    }
    let mut cookies = Vec::new();
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        let parsed: Value =
            serde_json::from_str(trimmed).map_err(|e| format!("Cookie JSON 解析失败: {e}"))?;
        let items = if let Some(arr) = parsed.as_array() {
            arr.clone()
        } else if let Some(arr) = parsed.get("cookies").and_then(Value::as_array) {
            arr.clone()
        } else if let Some(obj) = parsed.as_object() {
            // 也兼容 {"session":"...","session_2":"..."} 这种键值对象。
            obj.iter()
                .map(|(name, value)| json!({"name": name, "value": value}))
                .collect()
        } else {
            return Err("Cookie JSON 里没有 cookie 列表".to_string());
        };
        for item in &items {
            if let Some(cookie) = cookie_from_json(item) {
                cookies.push(cookie);
            }
        }
    } else {
        let raw = trimmed
            .strip_prefix("Cookie:")
            .or_else(|| trimmed.strip_prefix("cookie:"))
            .unwrap_or(trimmed)
            .trim();
        if has_control_chars(raw) {
            return Err("Cookie 内容包含非法控制字符".to_string());
        }
        for segment in raw.split(';') {
            let segment = segment.trim();
            if segment.is_empty() {
                continue;
            }
            let Some((name, value)) = segment.split_once('=') else {
                continue;
            };
            let name = name.trim();
            let value = value.trim();
            if !is_valid_cookie_name(name) || has_control_chars(value) {
                continue;
            }
            cookies.push(WebCookie {
                name: name.to_string(),
                value: value.to_string(),
                domain: ".codebuddy.cn".to_string(),
                path: "/".to_string(),
                expires_at: None,
            });
        }
    }
    // 去重（同名取最后一个）并只保留 codebuddy.cn 域。
    let mut dedup: HashMap<String, WebCookie> = HashMap::new();
    for cookie in cookies {
        let domain = cookie.domain.trim_start_matches('.').to_ascii_lowercase();
        if !(domain == "codebuddy.cn" || domain.ends_with(".codebuddy.cn")) {
            continue;
        }
        dedup.insert(cookie.name.clone(), cookie);
    }
    let mut out: Vec<WebCookie> = dedup.into_values().collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    if out.is_empty() {
        return Err("没有找到 codebuddy.cn 域的有效 cookie（至少需要 session / session_2 / _pre_auth_session 之一）".to_string());
    }
    if !out.iter().any(|c| {
        matches!(
            c.name.as_str(),
            "session" | "session_2" | "_pre_auth_session" | "KEYCLOAK_SESSION"
        )
    }) {
        return Err(
            "Cookie 中缺少 session / session_2 / _pre_auth_session / KEYCLOAK_SESSION".to_string(),
        );
    }
    Ok(out)
}

fn cookie_domain_matches(cookie_domain: &str, host: &str) -> bool {
    if cookie_domain.is_empty() {
        return true;
    }
    let domain = cookie_domain.trim_start_matches('.').to_ascii_lowercase();
    let host = host.to_ascii_lowercase();
    host == domain || host.ends_with(&format!(".{domain}"))
}

fn cookie_header_for(record: &WebSessionRecord, url: &reqwest::Url) -> String {
    let Some(host) = url.host_str() else {
        return String::new();
    };
    record
        .cookies
        .iter()
        .filter(|c| cookie_domain_matches(&c.domain, host))
        .map(|c| format!("{}={}", c.name, c.value))
        .collect::<Vec<_>>()
        .join("; ")
}

fn merge_cookie(record: &mut WebSessionRecord, incoming: WebCookie, now: i64) {
    let expired = incoming.expires_at.map(|ms| ms <= now).unwrap_or(false);
    // codebuddy.cn 只存在单跳主机；同名的旧 cookie 必须被覆盖，否则 Cookie 头里会
    // 同时出现新旧两个 session，服务端可能优先取到旧值。
    let existing_idx = record.cookies.iter().position(|c| c.name == incoming.name);
    if expired {
        if let Some(idx) = existing_idx {
            record.cookies.remove(idx);
        }
        return;
    }
    if let Some(idx) = existing_idx {
        record.cookies[idx] = incoming;
    } else {
        record.cookies.push(incoming);
    }
}

fn merge_set_cookie_headers(
    record: &mut WebSessionRecord,
    headers: &[String],
    url: &reqwest::Url,
    now: i64,
) {
    for header in headers {
        if let Some(cookie) = cookie_from_set_cookie(header, url, now) {
            merge_cookie(record, cookie, now);
        }
    }
    record.session_expires_at = derive_session_expiry_ms(record);
    record.sso_expires_at = derive_sso_expiry_ms(record);
}

fn session_cookie_expiry_ms(cookie: &WebCookie) -> Option<i64> {
    // session / session_2 / KEYCLOAK_SESSION 常见格式：`<cipher>|<10 位 unix 秒>|<sig>`。
    // 值内时间戳是会话自身的权威过期时刻；存在时优先于 Set-Cookie 的 Max-Age / Expires。
    let parts: Vec<&str> = cookie.value.split('|').collect();
    if parts.len() >= 3 {
        for part in parts.iter().rev() {
            let trimmed = part.trim();
            if trimmed.len() == 10 && trimmed.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(secs) = trimmed.parse::<i64>() {
                    // 合理区间：2020-01-01 ~ 2100-01-01，避免把明文里的数字误当时间戳。
                    if (1_577_836_800..4_102_444_800).contains(&secs) {
                        return Some(secs * 1000);
                    }
                }
            }
        }
    }
    cookie.expires_at
}

fn derive_session_expiry_ms(record: &WebSessionRecord) -> Option<i64> {
    record
        .cookies
        .iter()
        .filter(|c| c.name == "session" || c.name == "session_2")
        .filter_map(session_cookie_expiry_ms)
        .max()
}

fn derive_sso_expiry_ms(record: &WebSessionRecord) -> Option<i64> {
    let pre_auth: Vec<&WebCookie> = record
        .cookies
        .iter()
        .filter(|c| c.name == "_pre_auth_session" || c.name == "KEYCLOAK_SESSION")
        .collect();
    if pre_auth.is_empty() {
        return None;
    }
    let explicit = pre_auth
        .iter()
        .filter_map(|c| c.expires_at.or_else(|| session_cookie_expiry_ms(c)))
        .max();
    explicit.or_else(|| {
        // `_pre_auth_session` 是不透明 cok.* 值、不含时间戳：只能按 8 小时估算。
        if pre_auth.iter().any(|c| c.name == "_pre_auth_session") {
            Some(record.saved_at + PRE_AUTH_ESTIMATE_MS)
        } else {
            None
        }
    })
}

fn effective_expiry_ms(record: &WebSessionRecord) -> Option<i64> {
    match (record.session_expires_at, record.sso_expires_at) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => derive_session_expiry_ms(record).max(derive_sso_expiry_ms(record)),
    }
}

fn account_uid(account: &Value) -> String {
    account
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("")
        .to_string()
}

// ---------------------------------------------------------------------------
// 状态摘要（绝不含 cookie / UA）
// ---------------------------------------------------------------------------

fn unbound_summary(supported: bool) -> Value {
    json!({
        "supported": supported,
        "bound": false,
        "state": if supported { "unbound" } else { "unsupported" },
        "daysLeft": Value::Null,
        "savedAt": Value::Null,
        "sessionExpiresAt": Value::Null,
        "ssoExpiresAt": Value::Null,
        "lastCheckedAt": Value::Null,
        "lastCheckStatus": Value::Null,
        "lastError": Value::Null,
        "lastSuccessAt": Value::Null,
        "lastRecoveryAt": Value::Null,
        "lastRecoveryOk": Value::Null,
        "hasSessionCookie": false,
        "hasPreAuthCookie": false,
    })
}

fn summary_from_record(record: &WebSessionRecord, now: i64) -> Value {
    let expiry = effective_expiry_ms(record);
    let days_left = expiry.map(|ms| ((ms - now) as f64 / 86_400_000.0).ceil().max(0.0) as i64);
    let time_expired = expiry.map(|ms| ms <= now).unwrap_or(false);
    let state = if record.server_expired || time_expired {
        "expired"
    } else if record.last_error_kind.as_deref() == Some("network")
        || record.last_error_kind.as_deref() == Some("protocol")
    {
        "error"
    } else if expiry
        .map(|ms| ms > now && ms - now <= EXPIRING_SOON_MS)
        .unwrap_or(false)
    {
        "expiring"
    } else {
        "valid"
    };
    let has_session = record
        .cookies
        .iter()
        .any(|c| c.name == "session" || c.name == "session_2");
    let has_pre_auth = record.cookies.iter().any(|c| c.name == "_pre_auth_session");
    let last_error = if state == "expired" && record.last_error.is_none() {
        Some("网页登录态已过期，请重新绑定".to_string())
    } else {
        record.last_error.clone()
    };
    json!({
        "supported": true,
        "bound": true,
        "state": state,
        "daysLeft": days_left,
        "savedAt": record.saved_at,
        "sessionExpiresAt": record.session_expires_at,
        "ssoExpiresAt": record.sso_expires_at,
        "lastCheckedAt": record.last_checked_at,
        "lastCheckStatus": record.last_check_status,
        "lastError": last_error,
        "lastSuccessAt": record.last_success_at,
        "lastRecoveryAt": record.last_recovery_at,
        "lastRecoveryOk": record.last_recovery_ok,
        "hasSessionCookie": has_session,
        "hasPreAuthCookie": has_pre_auth,
    })
}

/// 供账号元数据内联的摘要：无绑定返回 unbound，不泄露 cookie/UA。
pub fn status_summary_for(region: Region, account: &Value) -> Value {
    if !is_supported_region(region) {
        return unbound_summary(false);
    }
    let Some(id) = account
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return unbound_summary(true);
    };
    match load_record(region, id) {
        Ok(record) => summary_from_record(&record, now_ms()),
        Err(_) => unbound_summary(true),
    }
}

/// 读取某账号的公开网页登录态摘要（不发起网络请求）。
pub fn public_status(region: Region, account_id: &str) -> Result<Value, String> {
    if !is_supported_region(region) {
        return Ok(unbound_summary(false));
    }
    if !record_path(region, account_id).exists() {
        return Ok(unbound_summary(true));
    }
    let record = load_record(region, account_id)?;
    Ok(summary_from_record(&record, now_ms()))
}

fn push_audit(
    record: &mut WebSessionRecord,
    action: &str,
    step: &str,
    ok: bool,
    status: Option<u16>,
    request_id: Option<&str>,
    detail: Option<&str>,
) {
    record.audit.push(WebSessionAudit {
        at: now_ms(),
        action: action.to_string(),
        step: step.to_string(),
        ok,
        http_status: status,
        request_id: request_id.map(str::to_string),
        detail: detail.map(|s| s.chars().take(240).collect()),
    });
    let overflow = record.audit.len().saturating_sub(AUDIT_LIMIT);
    if overflow > 0 {
        record.audit.drain(0..overflow);
    }
    // 运行日志只写可诊断元数据；绝不写 cookie / token / 原始响应体。
    let line = format!(
        "action={action} step={step} ok={ok} status={} requestId={} detail={}",
        status
            .map(|s| s.to_string())
            .unwrap_or_else(|| "-".to_string()),
        request_id.unwrap_or("-"),
        detail.unwrap_or("-")
    );
    if ok {
        crate::modules::runtime_log::info("web_session", &line);
    } else {
        crate::modules::runtime_log::warn("web_session", &line);
    }
}

// ---------------------------------------------------------------------------
// HTTP 与体检
// ---------------------------------------------------------------------------

fn is_allowed_console_url(url: &reqwest::Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    host == "codebuddy.cn" || host.ends_with(".codebuddy.cn")
}

fn extract_request_id(headers: &reqwest::header::HeaderMap) -> Option<String> {
    const KEYS: &[&str] = &[
        "x-request-id",
        "x-trace-id",
        "request-id",
        "x-tt-logid",
        "x-oneid",
        "x-requestid",
    ];
    for key in KEYS {
        if let Some(value) = headers.get(*key) {
            if let Ok(text) = value.to_str() {
                let text = text.trim();
                if !text.is_empty() {
                    return Some(text.chars().take(80).collect());
                }
            }
        }
    }
    None
}

fn set_cookie_headers(headers: &reqwest::header::HeaderMap) -> Vec<String> {
    headers
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok().map(str::to_string))
        .collect()
}

async fn send_request(
    record: &WebSessionRecord,
    method: reqwest::Method,
    url: &reqwest::Url,
    extra_headers: &[(&str, &str)],
    body: Option<&'static str>,
) -> Result<HttpReply, String> {
    let client = client()?;
    let cookie = cookie_header_for(record, url);
    let mut request = client
        .request(method, url.clone())
        .header(reqwest::header::USER_AGENT, &record.user_agent)
        .header(reqwest::header::ACCEPT_LANGUAGE, "zh-CN,zh;q=0.9");
    if !cookie.is_empty() {
        request = request.header(reqwest::header::COOKIE, cookie);
    }
    if let Some(body) = body {
        request = request
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body);
    }
    for (name, value) in extra_headers {
        request = request.header(*name, *value);
    }
    let response = request
        .send()
        .await
        .map_err(|e| format!("请求 codebuddy.cn 失败: {e}"))?;
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let location = headers
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let body = response.text().await.unwrap_or_default();
    Ok(HttpReply {
        status,
        location,
        body,
        set_cookies: set_cookie_headers(&headers),
        request_id: extract_request_id(&headers),
    })
}

fn find_uid_in_profile(value: &Value) -> Option<String> {
    let candidates = [
        value.pointer("/data/uid"),
        value.pointer("/data/account/uid"),
        value.pointer("/data/user/uid"),
        value.pointer("/uid"),
    ];
    for candidate in candidates {
        if let Some(uid) = candidate.and_then(Value::as_str) {
            let uid = uid.trim();
            if !uid.is_empty() {
                return Some(uid.to_string());
            }
        }
    }
    None
}

fn json_message(value: &Value) -> String {
    value
        .get("message")
        .or_else(|| value.get("msg"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("未知响应")
        .chars()
        .take(160)
        .collect()
}

fn looks_like_auth_failure_code(code: i64) -> bool {
    matches!(code, 401 | 403 | 12153)
}

fn looks_like_login_body(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    lower.contains("<html") || lower.contains("/login") || lower.contains("登录")
}

/// 用当前 jar GET `/console/account`，手动跟随重定向并合并 Set-Cookie。
///
/// `_pre_auth_session` 有效时，官方会 302 经 `/auth-v2/...` 下发新的 session* 后回到
/// `/console/account`；本函数会把新 cookie 写回 record。
async fn check_record_session(record: &mut WebSessionRecord) -> CheckOutcome {
    let now = now_ms();
    let mut url = match reqwest::Url::parse(CONSOLE_ACCOUNT_URL) {
        Ok(url) => url,
        Err(error) => {
            return CheckOutcome::protocol(None, None, format!("无效的校验地址: {error}"))
        }
    };
    let mut last_status: Option<u16> = None;
    let mut last_request_id: Option<String> = None;
    for hop in 0..=8 {
        if !is_allowed_console_url(&url) {
            return CheckOutcome::expired(
                last_status,
                last_request_id,
                "网页登录态跳转到了非 codebuddy.cn 域名，已中止",
            );
        }
        let reply = match send_request(
            record,
            reqwest::Method::GET,
            &url,
            &[
                ("Accept", "application/json, text/plain, */*"),
                ("X-Domain", CONSOLE_HOST),
                ("Referer", "https://www.codebuddy.cn/"),
            ],
            None,
        )
        .await
        {
            Ok(reply) => reply,
            Err(error) => return CheckOutcome::network(last_status, error),
        };
        merge_set_cookie_headers(record, &reply.set_cookies, &url, now);
        last_status = Some(reply.status);
        if let Some(request_id) = &reply.request_id {
            last_request_id = Some(request_id.clone());
        }
        if (300..400).contains(&reply.status) {
            let Some(location) = reply.location else {
                return CheckOutcome::protocol(
                    Some(reply.status),
                    reply.request_id,
                    "网页登录态校验返回重定向但缺少 Location",
                );
            };
            let next = match url.join(&location) {
                Ok(next) => next,
                Err(error) => {
                    return CheckOutcome::protocol(
                        Some(reply.status),
                        reply.request_id,
                        format!("无效的重定向地址: {error}"),
                    )
                }
            };
            if hop >= 8 {
                return CheckOutcome::network(Some(reply.status), "网页登录态校验重定向次数过多");
            }
            url = next;
            continue;
        }
        if reply.status == 401 || reply.status == 403 {
            return CheckOutcome::expired(
                Some(reply.status),
                reply.request_id,
                "网页登录态已失效（HTTP 401/403）",
            );
        }
        if !(200..300).contains(&reply.status) {
            return CheckOutcome::network(
                Some(reply.status),
                format!("网页登录态校验返回 HTTP {}", reply.status),
            );
        }
        let parsed: Option<Value> = serde_json::from_str(&reply.body).ok();
        let Some(json) = parsed else {
            if looks_like_login_body(&reply.body) {
                return CheckOutcome::expired(
                    Some(reply.status),
                    reply.request_id,
                    "网页登录态已失效或 User-Agent 与登录时不一致（被重定向到登录页）",
                );
            }
            return CheckOutcome::protocol(
                Some(reply.status),
                reply.request_id,
                "网页登录态校验返回了非 JSON 响应",
            );
        };
        let code = json.get("code").and_then(Value::as_i64).unwrap_or(-1);
        if code == 0 || code == 200 {
            let uid = find_uid_in_profile(&json);
            return CheckOutcome::ok(reply.status, reply.request_id, uid);
        }
        let message = json_message(&json);
        if looks_like_auth_failure_code(code)
            || message.to_ascii_lowercase().contains("login")
            || message.contains("登录")
            || message.to_ascii_lowercase().contains("authorization")
        {
            return CheckOutcome::expired(
                Some(reply.status),
                reply.request_id,
                format!("网页登录态已失效（code={code} {message}）"),
            );
        }
        return CheckOutcome::protocol(
            Some(reply.status),
            reply.request_id,
            format!("网页登录态校验失败（code={code} {message}）"),
        );
    }
    CheckOutcome::network(last_status, "网页登录态校验超出重定向上限")
}

fn apply_check_outcome(record: &mut WebSessionRecord, action: &str, outcome: &CheckOutcome) {
    let now = now_ms();
    record.last_checked_at = Some(now);
    record.last_check_status = outcome.status;
    record.session_expires_at = derive_session_expiry_ms(record);
    record.sso_expires_at = derive_sso_expiry_ms(record);
    if let Some(uid) = &outcome.uid {
        if !uid.is_empty() {
            record.uid = uid.clone();
        }
    }
    if outcome.ok {
        record.last_check_ok = Some(true);
        record.server_expired = false;
        record.last_error = None;
        record.last_error_kind = None;
        record.last_success_at = Some(now);
        push_audit(
            record,
            action,
            "console_account",
            true,
            outcome.status,
            outcome.request_id.as_deref(),
            Some("网页登录态有效"),
        );
    } else if outcome.expired {
        record.last_check_ok = Some(false);
        record.server_expired = true;
        record.last_error_kind = Some("expired".to_string());
        record.last_error = outcome.message.clone();
        push_audit(
            record,
            action,
            "console_account",
            false,
            outcome.status,
            outcome.request_id.as_deref(),
            outcome.message.as_deref(),
        );
    } else if outcome.network_error {
        // 网络错误只提示，不把尚在有效期内的 cookie 直接判死。
        record.last_check_ok = Some(false);
        record.last_error_kind = Some("network".to_string());
        record.last_error = outcome.message.clone();
        push_audit(
            record,
            action,
            "console_account",
            false,
            outcome.status,
            outcome.request_id.as_deref(),
            outcome.message.as_deref(),
        );
    } else {
        record.last_check_ok = Some(false);
        record.last_error_kind = Some("protocol".to_string());
        record.last_error = outcome.message.clone();
        push_audit(
            record,
            action,
            "console_account",
            false,
            outcome.status,
            outcome.request_id.as_deref(),
            outcome.message.as_deref(),
        );
    }
}

fn validate_user_agent(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请填写登录 codebuddy.cn 时浏览器的 User-Agent".to_string());
    }
    if trimmed.len() > 1024 || has_control_chars(trimmed) {
        return Err("User-Agent 包含非法字符或过长".to_string());
    }
    Ok(trimmed.to_string())
}

/// 绑定 / 重新绑定网页登录态：解析 cookie + UA，请求 `/console/account` 验证 uid
/// 与目标账号一致后加密保存。
pub async fn bind_session(
    region: Region,
    account_id: &str,
    cookie_input: &str,
    user_agent: &str,
) -> Result<Value, String> {
    if !is_supported_region(region) {
        return Err("网页登录态目前仅支持国内版 WorkBuddy（codebuddy.cn）".to_string());
    }
    let account_id = account_id.trim();
    if account_id.is_empty() {
        return Err("缺少账号 id".to_string());
    }
    if account::find_account_for(region, account_id).is_none() {
        return Err("账号不存在或已被移除".to_string());
    }
    let cookies = parse_manual_cookies(cookie_input)?;
    let ua = validate_user_agent(user_agent)?;
    let now = now_ms();
    let mut record = WebSessionRecord {
        version: 1,
        account_id: account_id.to_string(),
        uid: String::new(),
        cookies,
        user_agent: ua,
        saved_at: now,
        session_expires_at: None,
        sso_expires_at: None,
        last_checked_at: None,
        last_check_status: None,
        last_check_ok: None,
        last_error: None,
        last_error_kind: None,
        server_expired: false,
        last_success_at: None,
        last_recovery_at: None,
        last_recovery_ok: None,
        audit: Vec::new(),
    };
    record.session_expires_at = derive_session_expiry_ms(&record);
    record.sso_expires_at = derive_sso_expiry_ms(&record);

    let lock = account_lock(region, account_id);
    let _guard = lock.lock().await;
    let outcome = check_record_session(&mut record).await;
    apply_check_outcome(&mut record, "bind", &outcome);
    if !outcome.ok {
        let message = outcome
            .message
            .unwrap_or_else(|| "网页登录态校验失败".to_string());
        // 绑定失败不落盘，也不改动账号本身的 needs_relogin 状态。
        return Err(message);
    }
    let expected_uid = account::find_account_for(region, account_id)
        .map(|a| account_uid(&a))
        .unwrap_or_default();
    if !record.uid.is_empty() && !expected_uid.is_empty() && record.uid != expected_uid {
        push_audit(
            &mut record,
            "bind",
            "uid_check",
            false,
            None,
            None,
            Some("uid mismatch"),
        );
        return Err("网页登录态与目标账号不一致，请确认登录的是同一账号".to_string());
    }
    if record.uid.is_empty() && !expected_uid.is_empty() {
        record.uid = expected_uid;
    }
    save_record(region, &record)?;
    clear_recovery_backoff(region, account_id);
    Ok(summary_from_record(&record, now))
}

/// 体检一次：发 `GET /console/account`，自动沿 302 链路刷新 session* 并回写加密 jar。
pub async fn health_check(region: Region, account_id: &str) -> Result<Value, String> {
    if !is_supported_region(region) {
        return Err("网页登录态目前仅支持国内版 WorkBuddy（codebuddy.cn）".to_string());
    }
    let lock = account_lock(region, account_id);
    let _guard = lock.lock().await;
    let mut record = load_record(region, account_id)?;
    let outcome = check_record_session(&mut record).await;
    apply_check_outcome(&mut record, "health_check", &outcome);
    save_record(region, &record)?;
    if !outcome.ok && outcome.expired {
        return Ok(summary_from_record(&record, now_ms()));
    }
    if !outcome.ok {
        return Err(outcome
            .message
            .unwrap_or_else(|| "网页登录态体检失败".to_string()));
    }
    Ok(summary_from_record(&record, now_ms()))
}

/// 对所有已绑定会话做一轮低频体检（供后台调度器调用）。
pub async fn run_health_cycle() -> Value {
    let mut checked = 0usize;
    let mut expired = 0usize;
    let mut errors = 0usize;
    for region in Region::all() {
        if !is_supported_region(region) {
            continue;
        }
        for account in account::load_accounts_for(region) {
            let Some(account_id) = account
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if !record_path(region, &account_id).exists() {
                continue;
            }
            checked += 1;
            match health_check(region, &account_id).await {
                Ok(summary) => {
                    if summary.get("state").and_then(Value::as_str) == Some("expired") {
                        expired += 1;
                    }
                }
                Err(_) => errors += 1,
            }
        }
    }
    json!({ "checked": checked, "expired": expired, "errors": errors })
}

/// 启动网页登录态低频体检调度（幂等；桌面端与 server 启动时调用）。
pub fn ensure_health_scheduler() {
    if HEALTH_SCHEDULER_STARTED.set(true).is_err() {
        return;
    }
    tokio::spawn(async move {
        tokio::time::sleep(HEALTH_FIRST_DELAY).await;
        loop {
            let _ = run_health_cycle().await;
            tokio::time::sleep(HEALTH_INTERVAL).await;
        }
    });
}

// ---------------------------------------------------------------------------
// 静默重登
// ---------------------------------------------------------------------------

fn is_pending_login_response(json: &Value) -> bool {
    let code = json.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if matches!(code, 11217 | 100001 | 100002 | 100003) {
        return true;
    }
    let message = json_message(json);
    message.contains("登录中") || message.contains("稍后") || message.contains("processing")
}

async fn plugin_auth_state(
    record: &mut WebSessionRecord,
) -> Result<(String, Option<String>), String> {
    let base = region_spec(Region::Cn).billing_base;
    let url = reqwest::Url::parse(&format!(
        "{base}{WORKBUDDY_API_PREFIX}/auth/state?platform=workbuddy"
    ))
    .map_err(|e| format!("无效的 auth/state 地址: {e}"))?;
    let reply = send_request(
        record,
        reqwest::Method::POST,
        &url,
        &[
            ("Accept", "application/json, text/plain, */*"),
            ("X-Domain", CONSOLE_HOST),
            ("Origin", CONSOLE_ORIGIN),
            ("Referer", "https://www.codebuddy.cn/"),
        ],
        Some("{}"),
    )
    .await?;
    if reply.status == 401 || reply.status == 403 {
        push_audit(
            record,
            "silent_relogin",
            "auth_state",
            false,
            Some(reply.status),
            reply.request_id.as_deref(),
            Some("网页登录态被拒绝"),
        );
        return Err("网页登录态已失效（auth/state 返回 401/403）".to_string());
    }
    if !(200..300).contains(&reply.status) {
        let message = format!("auth/state 返回 HTTP {}", reply.status);
        push_audit(
            record,
            "silent_relogin",
            "auth_state",
            false,
            Some(reply.status),
            reply.request_id.as_deref(),
            Some(&message),
        );
        return Err(message);
    }
    let parsed: Value =
        serde_json::from_str(&reply.body).map_err(|_| "auth/state 返回非 JSON 响应".to_string())?;
    let code = parsed.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 && code != 200 {
        let message = format!("auth/state 失败（code={code} {}）", json_message(&parsed));
        push_audit(
            record,
            "silent_relogin",
            "auth_state",
            false,
            Some(reply.status),
            reply.request_id.as_deref(),
            Some(&message),
        );
        return Err(message);
    }
    let state = parsed
        .pointer("/data/state")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if state.is_empty() {
        let message = "auth/state 响应缺少 state".to_string();
        push_audit(
            record,
            "silent_relogin",
            "auth_state",
            false,
            Some(reply.status),
            reply.request_id.as_deref(),
            Some(&message),
        );
        return Err(message);
    }
    push_audit(
        record,
        "silent_relogin",
        "auth_state",
        true,
        Some(reply.status),
        reply.request_id.as_deref(),
        Some("已申请插件登录 state"),
    );
    Ok((state, reply.request_id))
}

async fn plugin_auth_login(
    record: &mut WebSessionRecord,
    state: &str,
) -> Result<Option<String>, String> {
    let mut url = reqwest::Url::parse(&format!("{CONSOLE_ORIGIN}/console/auth/login"))
        .map_err(|e| format!("无效的 auth/login 地址: {e}"))?;
    url.query_pairs_mut()
        .append_pair("platform", "workbuddy")
        .append_pair("state", state)
        .append_pair("domain", CONSOLE_HOST);
    let reply = send_request(
        record,
        reqwest::Method::GET,
        &url,
        &[
            (
                "Accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            ),
            ("X-Domain", CONSOLE_HOST),
            ("Referer", "https://www.codebuddy.cn/login"),
        ],
        None,
    )
    .await?;
    merge_set_cookie_headers(record, &reply.set_cookies, &url, now_ms());
    if reply.status == 401 || reply.status == 403 {
        push_audit(
            record,
            "silent_relogin",
            "auth_login",
            false,
            Some(reply.status),
            reply.request_id.as_deref(),
            Some("网页登录态被拒绝"),
        );
        return Err("网页登录态已失效（auth/login 返回 401/403）".to_string());
    }
    if !(200..400).contains(&reply.status) {
        let message = format!("auth/login 返回 HTTP {}", reply.status);
        push_audit(
            record,
            "silent_relogin",
            "auth_login",
            false,
            Some(reply.status),
            reply.request_id.as_deref(),
            Some(&message),
        );
        return Err(message);
    }
    push_audit(
        record,
        "silent_relogin",
        "auth_login",
        true,
        Some(reply.status),
        reply.request_id.as_deref(),
        Some("浏览器登录态已转换为插件 state"),
    );
    Ok(reply.request_id)
}

fn token_payload_to_tokens(parsed: &Value) -> Result<RecoveryTokens, String> {
    let code = parsed.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 && code != 200 {
        return Err(format!(
            "auth/token 失败（code={code} {}）",
            json_message(parsed)
        ));
    }
    let data = parsed.get("data").cloned().unwrap_or_else(|| json!({}));
    let access_token = data
        .get("accessToken")
        .and_then(Value::as_str)
        .or_else(|| data.get("access_token").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "auth/token 响应缺少 accessToken".to_string())?
        .to_string();
    let refresh_token = data
        .get("refreshToken")
        .and_then(Value::as_str)
        .or_else(|| data.get("refresh_token").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "auth/token 响应缺少 refreshToken".to_string())?
        .to_string();
    Ok(RecoveryTokens {
        access_token,
        refresh_token,
        data,
    })
}

async fn plugin_auth_token(
    record: &mut WebSessionRecord,
    state: &str,
) -> Result<RecoveryTokens, String> {
    let base = region_spec(Region::Cn).billing_base;
    let url = reqwest::Url::parse(&format!(
        "{base}{WORKBUDDY_API_PREFIX}/auth/token?state={state}"
    ))
    .map_err(|e| format!("无效的 auth/token 地址: {e}"))?;
    let mut last_error = String::new();
    for attempt in 0..6 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let reply = send_request(
            record,
            reqwest::Method::GET,
            &url,
            &[
                ("Accept", "application/json, text/plain, */*"),
                ("X-No-Authorization", "true"),
                ("X-Domain", CONSOLE_HOST),
                ("Origin", CONSOLE_ORIGIN),
                ("Referer", "https://www.codebuddy.cn/"),
            ],
            None,
        )
        .await?;
        merge_set_cookie_headers(record, &reply.set_cookies, &url, now_ms());
        if reply.status == 401 || reply.status == 403 {
            push_audit(
                record,
                "silent_relogin",
                "auth_token",
                false,
                Some(reply.status),
                reply.request_id.as_deref(),
                Some("网页登录态被拒绝"),
            );
            return Err("网页登录态已失效（auth/token 返回 401/403）".to_string());
        }
        if !(200..300).contains(&reply.status) {
            last_error = format!("auth/token 返回 HTTP {}", reply.status);
            push_audit(
                record,
                "silent_relogin",
                "auth_token",
                false,
                Some(reply.status),
                reply.request_id.as_deref(),
                Some(&last_error),
            );
            return Err(last_error);
        }
        let parsed: Value = match serde_json::from_str(&reply.body) {
            Ok(parsed) => parsed,
            Err(_) => {
                let message = "auth/token 返回非 JSON 响应".to_string();
                push_audit(
                    record,
                    "silent_relogin",
                    "auth_token",
                    false,
                    Some(reply.status),
                    reply.request_id.as_deref(),
                    Some(&message),
                );
                return Err(message);
            }
        };
        match token_payload_to_tokens(&parsed) {
            Ok(tokens) => {
                push_audit(
                    record,
                    "silent_relogin",
                    "auth_token",
                    true,
                    Some(reply.status),
                    reply.request_id.as_deref(),
                    Some("已取得新的插件 token"),
                );
                return Ok(tokens);
            }
            Err(error) => {
                if is_pending_login_response(&parsed) && attempt + 1 < 6 {
                    last_error = error;
                    continue;
                }
                push_audit(
                    record,
                    "silent_relogin",
                    "auth_token",
                    false,
                    Some(reply.status),
                    reply.request_id.as_deref(),
                    Some(&error),
                );
                return Err(error);
            }
        }
    }
    Err(if last_error.is_empty() {
        "auth/token 轮询超时".to_string()
    } else {
        last_error
    })
}

async fn plugin_login_account(
    record: &mut WebSessionRecord,
    state: &str,
    access_token: &str,
) -> Result<Value, String> {
    let base = region_spec(Region::Cn).billing_base;
    let url = reqwest::Url::parse(&format!(
        "{base}{WORKBUDDY_API_PREFIX}/login/account?state={state}"
    ))
    .map_err(|e| format!("无效的 login/account 地址: {e}"))?;
    let bearer = format!("Bearer {access_token}");
    let reply = send_request(
        record,
        reqwest::Method::GET,
        &url,
        &[
            ("Accept", "application/json, text/plain, */*"),
            ("Authorization", &bearer),
            ("X-Domain", CONSOLE_HOST),
            ("Origin", CONSOLE_ORIGIN),
            ("Referer", "https://www.codebuddy.cn/"),
        ],
        None,
    )
    .await?;
    merge_set_cookie_headers(record, &reply.set_cookies, &url, now_ms());
    if reply.status == 401 || reply.status == 403 {
        let message = "新 token 拉取账号信息被拒绝（HTTP 401/403）".to_string();
        push_audit(
            record,
            "silent_relogin",
            "login_account",
            false,
            Some(reply.status),
            reply.request_id.as_deref(),
            Some(&message),
        );
        return Err(message);
    }
    if !(200..300).contains(&reply.status) {
        let message = format!("login/account 返回 HTTP {}", reply.status);
        push_audit(
            record,
            "silent_relogin",
            "login_account",
            false,
            Some(reply.status),
            reply.request_id.as_deref(),
            Some(&message),
        );
        return Err(message);
    }
    let parsed: Value = serde_json::from_str(&reply.body)
        .map_err(|_| "login/account 返回非 JSON 响应".to_string())?;
    let code = parsed.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 && code != 200 {
        let message = format!(
            "login/account 失败（code={code} {}）",
            json_message(&parsed)
        );
        push_audit(
            record,
            "silent_relogin",
            "login_account",
            false,
            Some(reply.status),
            reply.request_id.as_deref(),
            Some(&message),
        );
        return Err(message);
    }
    let profile = parsed.get("data").cloned().unwrap_or_else(|| json!({}));
    push_audit(
        record,
        "silent_relogin",
        "login_account",
        true,
        Some(reply.status),
        reply.request_id.as_deref(),
        Some("已取得账号资料"),
    );
    Ok(profile)
}

fn apply_tokens_to_account(existing: &Value, tokens: &RecoveryTokens, profile: &Value) -> Value {
    let mut collected = existing.clone();
    if !collected.is_object() {
        collected = json!({});
    }
    let domain = tokens
        .data
        .get("domain")
        .and_then(Value::as_str)
        .unwrap_or(CONSOLE_HOST)
        .to_string();
    let expires_at = norm_ts(
        tokens
            .data
            .get("expiresAt")
            .or_else(|| tokens.data.get("expires_at")),
    )
    .or_else(|| {
        tokens
            .data
            .get("expiresIn")
            .and_then(Value::as_i64)
            .filter(|e| *e > 0 && *e <= 10 * 365 * 24 * 3600)
            .map(|e| now_ms() + e * 1000)
    });
    let refresh_expires_at = norm_ts(
        tokens
            .data
            .get("refreshExpiresAt")
            .or_else(|| tokens.data.get("refresh_expires_at")),
    )
    .or_else(|| {
        tokens
            .data
            .get("refreshExpiresIn")
            .and_then(Value::as_i64)
            .filter(|e| *e > 0 && *e <= 10 * 365 * 24 * 3600)
            .map(|e| now_ms() + e * 1000)
    });
    let obj = collected.as_object_mut().expect("checked object");
    obj.insert("access_token".to_string(), json!(tokens.access_token));
    obj.insert("refresh_token".to_string(), json!(tokens.refresh_token));
    obj.insert(
        "token_type".to_string(),
        json!(tokens
            .data
            .get("tokenType")
            .and_then(Value::as_str)
            .or_else(|| tokens.data.get("token_type").and_then(Value::as_str))
            .unwrap_or("Bearer")),
    );
    obj.insert("domain".to_string(), json!(domain));
    obj.insert("expiresAt".to_string(), json!(expires_at));
    obj.insert("refreshExpiresAt".to_string(), json!(refresh_expires_at));
    obj.insert("auth_raw".to_string(), tokens.data.clone());
    obj.insert("profile_raw".to_string(), profile.clone());
    obj.insert("refreshedAt".to_string(), json!(now_ms()));
    obj.insert("credentialUpdatedAt".to_string(), json!(now_ms()));
    obj.insert("credentialSource".to_string(), json!("web_session"));
    if let Some(uid) = profile.get("uid").and_then(Value::as_str) {
        obj.insert("uid".to_string(), json!(uid));
    }
    if let Some(nickname) = profile.get("nickname").and_then(Value::as_str) {
        if !nickname.trim().is_empty() {
            obj.insert("nickname".to_string(), json!(nickname));
        }
    }
    if let Some(email) = profile.get("email").and_then(Value::as_str) {
        if !email.trim().is_empty() {
            obj.insert("email".to_string(), json!(email));
        }
    }
    if let Some(enterprise) = profile.get("enterpriseName") {
        if !enterprise.is_null() {
            obj.insert("enterpriseName".to_string(), enterprise.clone());
        }
    }
    if let Some(enterprise_id) = profile.get("enterpriseId") {
        if !enterprise_id.is_null() {
            obj.insert("enterpriseId".to_string(), enterprise_id.clone());
        }
    }
    obj.remove("needs_relogin");
    obj.remove("needs_relogin_reason");
    obj.remove("refresh_transient_error");
    collected
}

fn should_auto_recover(record: &WebSessionRecord, now: i64) -> Result<(), String> {
    if record.server_expired {
        return Err("网页登录态已失效，请重新绑定 codebuddy.cn 登录态".to_string());
    }
    if let Some(expiry) = effective_expiry_ms(record) {
        if expiry <= now {
            return Err("网页登录态已过期，请重新绑定 codebuddy.cn 登录态".to_string());
        }
    }
    Ok(())
}

/// 用已绑定的网页登录态静默换取一组新的插件 token 并回写账号库。
///
/// `manual` 为 false（自动刷新链路）时拒绝已暂停自动任务的账号；手动恢复入口传 true。
pub async fn silent_relogin(
    region: Region,
    account: &Value,
    manual: bool,
) -> Result<Value, String> {
    if !is_supported_region(region) {
        return Err("网页登录态目前仅支持国内版 WorkBuddy（codebuddy.cn）".to_string());
    }
    let account_id = account
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少账号 id".to_string())?
        .to_string();
    if !manual && account::automation_paused(account) {
        return Err("账号已暂停自动任务，跳过静默重登".to_string());
    }
    let lock = account_lock(region, &account_id);
    let _guard = lock.lock().await;
    let remaining = recovery_backoff_remaining_ms(region, &account_id);
    if remaining > 0 {
        return Err(format!(
            "静默重登失败后冷却中，请 {} 秒后再试",
            (remaining + 999) / 1000
        ));
    }
    let mut record = load_record(region, &account_id)?;
    if !record.server_expired {
        if let Err(error) = should_auto_recover(&record, now_ms()) {
            record.last_error = Some(error.clone());
            record.last_error_kind = Some("expired".to_string());
            record.last_recovery_at = Some(now_ms());
            record.last_recovery_ok = Some(false);
            push_audit(
                &mut record,
                "silent_relogin",
                "precheck",
                false,
                None,
                None,
                Some(&error),
            );
            let _ = save_record(region, &record);
            return Err(error);
        }
    } else {
        let error = "网页登录态已失效，请重新绑定 codebuddy.cn 登录态".to_string();
        record.last_recovery_at = Some(now_ms());
        record.last_recovery_ok = Some(false);
        push_audit(
            &mut record,
            "silent_relogin",
            "precheck",
            false,
            None,
            None,
            Some(&error),
        );
        let _ = save_record(region, &record);
        return Err(error);
    }

    // 先确认（或在只有 _pre_auth_session 时自动换新 session*）网页登录态仍然可用。
    let outcome = check_record_session(&mut record).await;
    apply_check_outcome(&mut record, "silent_relogin_precheck", &outcome);
    if !outcome.ok {
        record.last_recovery_at = Some(now_ms());
        record.last_recovery_ok = Some(false);
        let _ = save_record(region, &record);
        return Err(outcome
            .message
            .unwrap_or_else(|| "网页登录态校验失败".to_string()));
    }
    let expected_uid = account_uid(account);
    if !record.uid.is_empty() && !expected_uid.is_empty() && record.uid != expected_uid {
        let error = "网页登录态与目标账号不一致，已中止恢复".to_string();
        push_audit(
            &mut record,
            "silent_relogin",
            "uid_check",
            false,
            None,
            None,
            Some(&error),
        );
        record.last_recovery_at = Some(now_ms());
        record.last_recovery_ok = Some(false);
        let _ = save_record(region, &record);
        return Err(error);
    }

    let result = async {
        // 全局串行 + 最小间隔：多账号同时被 12153 吊销时不并发打 /console/auth/login。
        let gate = LOGIN_FLOW_GATE.get_or_init(|| tokio::sync::Mutex::new(()));
        let _flow_guard = gate.lock().await;
        let wait_ms = {
            let last_mutex = LAST_LOGIN_FLOW_AT_MS.get_or_init(|| Mutex::new(0));
            let mut last = last_mutex
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let now = now_ms();
            let wait = if *last > 0 {
                (*last + LOGIN_FLOW_MIN_INTERVAL_MS - now).max(0)
            } else {
                0
            };
            *last = now.saturating_add(wait);
            wait
        };
        if wait_ms > 0 {
            tokio::time::sleep(Duration::from_millis(wait_ms as u64)).await;
        }
        let (state, _) = plugin_auth_state(&mut record).await?;
        plugin_auth_login(&mut record, &state).await?;
        let tokens = plugin_auth_token(&mut record, &state).await?;
        let profile = plugin_login_account(&mut record, &state, &tokens.access_token).await?;
        let profile_uid = profile
            .get("uid")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        if profile_uid.is_empty() {
            return Err("login/account 响应缺少 uid".to_string());
        }
        if !expected_uid.is_empty() && profile_uid != expected_uid {
            return Err("新 token 对应的是另一个账号，已拒绝覆盖".to_string());
        }
        if !record.uid.is_empty() && record.uid != profile_uid {
            return Err("新 token 对应的是另一个账号，已拒绝覆盖".to_string());
        }
        record.uid = profile_uid;
        let collected = apply_tokens_to_account(account, &tokens, &profile);
        account::save_collected_account_for(region, collected)
            .map_err(|e| format!("回写账号凭据失败: {e}"))
    }
    .await;

    match result {
        Ok(saved) => {
            clear_recovery_backoff(region, &account_id);
            let now = now_ms();
            record.last_recovery_at = Some(now);
            record.last_recovery_ok = Some(true);
            record.last_error = None;
            record.last_error_kind = None;
            record.last_checked_at = Some(now);
            record.last_check_ok = Some(true);
            record.server_expired = false;
            push_audit(
                &mut record,
                "silent_relogin",
                "complete",
                true,
                None,
                None,
                Some("已用网页登录态换发新插件 token"),
            );
            let _ = save_record(region, &record);
            Ok(saved)
        }
        Err(error) => {
            note_recovery_failure(region, &account_id);
            record.last_recovery_at = Some(now_ms());
            record.last_recovery_ok = Some(false);
            push_audit(
                &mut record,
                "silent_relogin",
                "complete",
                false,
                None,
                None,
                Some(&error),
            );
            let _ = save_record(region, &record);
            Err(error)
        }
    }
}

/// 页面手动点击「用网页登录态恢复」：从账号库按 id 读取账号后执行静默重登。
pub async fn recover_account(region: Region, account_id: &str) -> Result<Value, String> {
    if !is_supported_region(region) {
        return Err("网页登录态目前仅支持国内版 WorkBuddy（codebuddy.cn）".to_string());
    }
    let account = account::find_account_for(region, account_id)
        .ok_or_else(|| "账号不存在或已被移除".to_string())?;
    let saved = silent_relogin(region, &account, true).await?;
    Ok(account::account_meta_for(region, &saved))
}

// ---------------------------------------------------------------------------
// 单元测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn test_record(cookies: Vec<WebCookie>) -> WebSessionRecord {
        let saved_at = 1_800_000_000_000i64;
        let mut record = WebSessionRecord {
            version: 1,
            account_id: "acc-1".to_string(),
            uid: "uid-1".to_string(),
            cookies,
            user_agent: "Mozilla/5.0 test".to_string(),
            saved_at,
            session_expires_at: None,
            sso_expires_at: None,
            last_checked_at: None,
            last_check_status: None,
            last_check_ok: None,
            last_error: None,
            last_error_kind: None,
            server_expired: false,
            last_success_at: None,
            last_recovery_at: None,
            last_recovery_ok: None,
            audit: Vec::new(),
        };
        record.session_expires_at = derive_session_expiry_ms(&record);
        record.sso_expires_at = derive_sso_expiry_ms(&record);
        record
    }

    fn cookie(name: &str, value: &str) -> WebCookie {
        WebCookie {
            name: name.to_string(),
            value: value.to_string(),
            domain: ".codebuddy.cn".to_string(),
            path: "/".to_string(),
            expires_at: None,
        }
    }

    #[test]
    fn parses_raw_cookie_header_and_filters_other_domains() {
        let cookies =
            parse_manual_cookies("Cookie: session=abc|1800003600|sig; wb_device_id=dev; foo=bar")
                .expect("parse");
        assert!(cookies.iter().any(|c| c.name == "session"));
        assert!(cookies.iter().any(|c| c.name == "wb_device_id"));
        let json_cookies = parse_manual_cookies(
            r#"[{"name":"session","value":"abc","domain":".codebuddy.cn"},{"name":"evil","value":"x","domain":".example.com"}]"#,
        )
        .expect("parse json");
        assert_eq!(json_cookies.len(), 1);
        assert_eq!(json_cookies[0].name, "session");
        assert!(parse_manual_cookies("foo=bar").is_err());
    }

    #[test]
    fn derives_session_expiry_from_pipe_format() {
        let record = test_record(vec![cookie("session", "cipher|1800003600|sig")]);
        assert_eq!(record.session_expires_at, Some(1_800_003_600_000));
    }

    #[test]
    fn estimates_pre_auth_expiry_as_eight_hours() {
        let record = test_record(vec![cookie("_pre_auth_session", "cok.abc.1.sig")]);
        assert_eq!(
            record.sso_expires_at,
            Some(record.saved_at + PRE_AUTH_ESTIMATE_MS)
        );
    }

    #[test]
    fn merge_set_cookie_updates_and_deletes_cookies() {
        let mut record = test_record(vec![cookie("session", "old|1800003600|sig")]);
        let url = reqwest::Url::parse("https://www.codebuddy.cn/console/account").unwrap();
        merge_set_cookie_headers(
            &mut record,
            &["session=new|1900000000|sig; Path=/; Max-Age=3600; HttpOnly".to_string()],
            &url,
            1_800_000_000_000,
        );
        assert_eq!(
            record
                .cookies
                .iter()
                .find(|c| c.name == "session")
                .unwrap()
                .value,
            "new|1900000000|sig"
        );
        assert_eq!(record.session_expires_at, Some(1_900_000_000_000));
        merge_set_cookie_headers(
            &mut record,
            &["session=deleted; Path=/; Max-Age=0".to_string()],
            &url,
            1_800_000_000_000,
        );
        assert!(!record.cookies.iter().any(|c| c.name == "session"));
    }

    #[test]
    fn status_summary_never_exposes_secrets() {
        let record = test_record(vec![
            cookie("session", "cipher|9999999999|sig"),
            cookie("_pre_auth_session", "cok.secret"),
        ]);
        let summary = summary_from_record(&record, 1_800_000_000_000);
        let text = serde_json::to_string(&summary).unwrap();
        assert!(!text.contains("cipher"));
        assert!(!text.contains("cok.secret"));
        assert!(!text.contains("Mozilla"));
        assert_eq!(summary["bound"], json!(true));
        assert_eq!(summary["hasSessionCookie"], json!(true));
        assert_eq!(summary["hasPreAuthCookie"], json!(true));
    }

    #[test]
    fn expired_status_is_visible() {
        let record = test_record(vec![cookie("session", "cipher|1700000000|sig")]);
        let summary = summary_from_record(&record, 1_800_000_000_000);
        assert_eq!(summary["state"], json!("expired"));
        assert!(summary["lastError"].as_str().unwrap_or("").contains("过期"));
    }

    #[test]
    fn token_payload_requires_both_tokens() {
        let payload = json!({"code": 0, "data": {"accessToken": "at", "refreshToken": "rt"}});
        let tokens = token_payload_to_tokens(&payload).expect("tokens");
        assert_eq!(tokens.access_token, "at");
        assert_eq!(tokens.refresh_token, "rt");
        let missing = json!({"code": 0, "data": {"accessToken": "at"}});
        assert!(token_payload_to_tokens(&missing).is_err());
    }

    #[test]
    fn apply_tokens_clears_relogin_and_preserves_local_fields() {
        let existing = json!({
            "id": "acc-1",
            "uid": "uid-1",
            "createdAt": 123,
            "remark": "keep-me",
            "groupName": "pool",
            "automationPausedAt": 456,
            "needs_relogin": true,
            "needs_relogin_reason": "12153",
            "refresh_transient_error": "transient",
            "refresh_token": "old-rt"
        });
        let tokens = RecoveryTokens {
            access_token: "new-at".to_string(),
            refresh_token: "new-rt".to_string(),
            data: json!({
                "accessToken": "new-at",
                "refreshToken": "new-rt",
                "expiresIn": 3600,
                "refreshExpiresIn": 7200,
                "tokenType": "Bearer",
                "domain": "www.codebuddy.cn"
            }),
        };
        let profile = json!({"uid": "uid-1", "nickname": "New Name"});
        let out = apply_tokens_to_account(&existing, &tokens, &profile);
        assert_eq!(out["access_token"], json!("new-at"));
        assert_eq!(out["refresh_token"], json!("new-rt"));
        assert_eq!(out["nickname"], json!("New Name"));
        assert!(out.get("needs_relogin").is_none());
        assert!(out.get("needs_relogin_reason").is_none());
        assert!(out.get("refresh_transient_error").is_none());
        assert_eq!(out["id"], json!("acc-1"));
        assert_eq!(out["createdAt"], json!(123));
        assert_eq!(out["remark"], json!("keep-me"));
        assert_eq!(out["groupName"], json!("pool"));
        assert_eq!(out["automationPausedAt"], json!(456));
    }

    #[test]
    fn recovery_backoff_is_tracked_and_clearable() {
        let id = format!("backoff-{}", uuid::Uuid::new_v4().simple());
        assert_eq!(recovery_backoff_remaining_ms(Region::Cn, &id), 0);
        note_recovery_failure(Region::Cn, &id);
        assert!(recovery_backoff_remaining_ms(Region::Cn, &id) > 0);
        clear_recovery_backoff(Region::Cn, &id);
        assert_eq!(recovery_backoff_remaining_ms(Region::Cn, &id), 0);
    }

    #[test]
    fn sealed_session_roundtrip_without_plaintext_on_disk() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-web-session-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let record = test_record(vec![cookie("session", "cipher|9999999999|sig")]);
        let path = dir.join("cn-acc.bin");
        save_record_to(&path, &dir, &record).expect("save");
        let raw = std::fs::read(&path).expect("read raw");
        assert!(!raw.windows(b"cipher".len()).any(|w| w == b"cipher"));
        assert!(raw.starts_with(FILE_MAGIC));
        let loaded = load_record_from(&path, &dir).expect("load");
        assert_eq!(loaded.account_id, record.account_id);
        assert_eq!(loaded.cookies, record.cookies);
        assert_eq!(loaded.user_agent, record.user_agent);
        std::fs::remove_dir_all(&dir).ok();
    }
}
