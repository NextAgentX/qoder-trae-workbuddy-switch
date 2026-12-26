//! 授权中心 adapter：三家 P0 服务（copilot / codex / xai）的纯函数 + fixture 单测。
//!
//! 纪律：adapter **只做**「构造请求描述 + 解析响应 JSON」，所有纯函数可脱离网络单测；
//! 真正的 HTTP 由 `mod.rs` 通过 [`super::http::HttpTransport`] 发出。
//! 常量与端点口径来自只读参考实现 `D:\_refs\cc-switch\src-tauri\src\proxy\providers\*`。

pub mod agy;
pub mod claude;
pub mod codebuddy;
pub mod codex;
pub mod copilot;
pub mod dsh;
pub mod kimi;
pub mod qoder;
pub mod workbuddy;
pub mod xai;

use crate::modules::auth_center::http::HttpRequest;
use crate::modules::upstream_accounts::{AccountIdentity, AccountQuotaCache};

/// 本机原生登录态 → 可落账账号（`collect_native` 的产出；`mod.rs` 统一写账）。
pub struct NativeAccount {
    /// 账号标签（同 Agent + 作用域 + 标签 upsert；用可读身份，如邮箱 / 昵称 / uid）。
    pub name: String,
    pub identity: AccountIdentity,
    /// 主凭据（oauth = access token；snapshot 允许空串）。
    pub credential: String,
    pub refresh_credential: Option<String>,
    /// 写回原生槽所需的完整快照（密封进账本 `secret_envelope`）。
    pub envelope: serde_json::Value,
    pub expires_at: Option<i64>,
    /// 原生槽类型（`file-set` / `keychain`）。
    pub native_slot: Option<&'static str>,
    /// 本机当前默认槽是否就是它。
    pub in_use: bool,
    /// `oauth` | `snapshot`。
    pub credential_kind: &'static str,
    pub secret_kind: &'static str,
}

/// `switch_native` 成功后的结果。
pub struct SwitchOutcome {
    /// 写回后是否需要重启客户端才生效。
    pub requires_restart: bool,
}

/// 设备码流（kimi）的发起结果。
pub struct DeviceStart {
    pub device_code: String,
    pub user_code: String,
    pub verify_url: String,
    pub expires_in: u64,
    pub interval_secs: u64,
}

/// 设备码流轮询结果。
pub enum DevicePoll {
    Pending,
    SlowDown(u64),
    Expired,
    Denied(String),
    Failed(String),
    Authorized {
        access_token: String,
        refresh_token: Option<String>,
        expires_at: Option<i64>,
    },
}

/// `requires_closed` 服务各自需要先退出的进程名（任一命中即视为运行中）。
pub fn closed_guard_images(agent_id: &str) -> &'static [&'static str] {
    match agent_id {
        "workbuddy" => &["WorkBuddy.exe", "WorkBuddy AI.exe"],
        "codebuddy" => &["CodeBuddy.exe"],
        "qoder" => &["Qoder CN.exe", "Qoder.exe", "qoder-cn.exe", "qoder.exe"],
        "agy" => &["Antigravity.exe", "agy.exe"],
        _ => &[],
    }
}

/// 默认进程探测：`crate::modules::process::is_image_running`（查询失败视为运行中，fail-closed）。
pub fn process_running(image: &str) -> bool {
    crate::modules::process::is_image_running(image)
}

/// 某 Agent 的目标进程当前是否在运行（注入 `probe` 便于单测）。
pub fn agent_app_running(agent_id: &str, probe: &dyn Fn(&str) -> bool) -> bool {
    closed_guard_images(agent_id).iter().any(|image| probe(image))
}

/// 进程级环境变量（home / 服务配置目录）是全局状态：所有会改 env 的 adapter 单测与
/// auth_center 集成单测共用同一把测试锁，避免并行用例互相看到对方的 HOME。
#[cfg(test)]
pub(crate) static ENV_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(crate) fn env_test_lock() -> std::sync::MutexGuard<'static, ()> {
    ENV_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 兼容性占位：`HttpRequest` 须在 adapter 契约中可见。
#[allow(dead_code)]
fn _contract_request_marker(_: &HttpRequest) {}

/// 兼容性占位：`AccountQuotaCache` 须在 adapter 契约中可见。
#[allow(dead_code)]
fn _contract_quota_marker(_: &AccountQuotaCache) {}

use base64::Engine as _;
use sha2::{Digest, Sha256};

/// RFC 3986 百分号编码（query / form 值）。
pub fn percent_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// 从 JSON 取非空字符串（做 trim）。
pub(crate) fn str_field(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// 从 JSON 取整数 / 数字串 / 浮点，容忍服务端字段类型不一致。
pub(crate) fn int_field(value: &serde_json::Value, key: &str) -> Option<i64> {
    match value.get(key) {
        Some(serde_json::Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Some(serde_json::Value::String(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

pub(crate) fn f64_field(value: &serde_json::Value, key: &str) -> Option<f64> {
    match value.get(key) {
        Some(serde_json::Value::Number(n)) => n.as_f64(),
        Some(serde_json::Value::String(s)) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// 当前毫秒时间戳。
pub(crate) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// 解码 JWT 的 payload（不验签：仅用于读 `exp` / `email` 等声明）。
pub fn decode_jwt_payload(token: &str) -> Option<serde_json::Value> {
    let payload = token.split('.').nth(1)?;
    let normalized = payload.trim_end_matches('=');
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(normalized)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// PKCE：`code_verifier` → `code_challenge = BASE64URL(SHA256(verifier))`（无 padding）。
pub fn pkce_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
}

/// 随机 PKCE verifier（64 个 URL 安全字符）。
pub fn random_code_verifier() -> String {
    let raw = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    raw
}

/// 随机 state（防 CSRF）。
pub fn random_state() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// 解析查询串（`a=1&b=2`，容忍前导 `?` 与完整回调 URL）。
pub fn parse_query_params(raw: &str) -> Vec<(String, String)> {
    let trimmed = raw.trim();
    let after_q = match trimmed.split_once('?') {
        Some((_, rest)) => rest,
        None => trimmed,
    };
    let query = after_q.split('#').next().unwrap_or("");
    query
        .split('&')
        .filter_map(|pair| {
            if pair.is_empty() {
                return None;
            }
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            Some((percent_decode(key), percent_decode(value)))
        })
        .collect()
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        i += 3;
                        continue;
                    }
                    Err(_) => out.push(bytes[i]),
                }
            }
            b'+' => out.push(b' '),
            other => out.push(other),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 标准 OAuth 设备流待授权 / 失败错误码判定。
pub(crate) fn oauth_error_code(body: &serde_json::Value) -> Option<String> {
    str_field(body, "error")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_rfc7636_vector() {
        // RFC 7636 Appendix B 测试向量
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            pkce_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn percent_roundtrip_and_jwt_decode() {
        let encoded = percent_encode("openid profile/email");
        assert_eq!(encoded, "openid%20profile%2Femail");
        let params = parse_query_params("https://x/cb?code=ab%2Bc&state=st-1");
        assert_eq!(
            params,
            vec![
                ("code".to_string(), "ab+c".to_string()),
                ("state".to_string(), "st-1".to_string())
            ]
        );
        // {"exp":1700000000,"email":"u@example.com"}
        let jwt = "hdr.eyJleHAiOjE3MDAwMDAwMDAsImVtYWlsIjoidUBleGFtcGxlLmNvbSJ9.sig";
        let payload = decode_jwt_payload(jwt).expect("jwt payload");
        assert_eq!(payload["exp"], 1_700_000_000);
        assert_eq!(payload["email"], "u@example.com");
        assert!(decode_jwt_payload("not-a-jwt").is_none());
    }
}