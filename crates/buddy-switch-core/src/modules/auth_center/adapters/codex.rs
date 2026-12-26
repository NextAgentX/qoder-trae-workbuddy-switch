//! Codex（ChatGPT / OpenAI）OAuth adapter：device code + browser PKCE + 粘贴回调 + token 交换 + 额度解析。
//!
//! 常量与请求形状对齐参考实现 `cc-switch/src-tauri/src/proxy/providers/codex_oauth_auth.rs`：
//! - 设备码：`POST /api/accounts/deviceauth/usercode`（JSON `{client_id}`）→ `device_auth_id` / `user_code`；
//!   轮询 `POST /api/accounts/deviceauth/token`（JSON `{device_auth_id, user_code}`），403/404 = 待授权，
//!   成功后拿 `{authorization_code, code_verifier}` 再换 OAuth token；
//! - 浏览器 PKCE / 粘贴回调：`authorization_code + code_verifier` → `POST /oauth/token`（form）。

use serde_json::{json, Value};

use super::super::http::HttpRequest;
use super::{
    decode_jwt_payload, f64_field, int_field, now_ms, percent_encode, pkce_challenge,
    random_code_verifier, random_state, str_field,
};
use crate::modules::upstream_accounts::{
    AccountIdentity, AccountQuotaCache, AccountQuotaCredits, AccountQuotaWindow,
};

pub const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
pub const AUTHORIZE_URL: &str = "https://auth.openai.com/oauth/authorize";
pub const OAUTH_TOKEN_URL: &str = "https://auth.openai.com/oauth/token";
pub const DEVICE_USERCODE_URL: &str = "https://auth.openai.com/api/accounts/deviceauth/usercode";
pub const DEVICE_TOKEN_URL: &str = "https://auth.openai.com/api/accounts/deviceauth/token";
pub const DEVICE_VERIFICATION_URL: &str = "https://auth.openai.com/codex/device";
pub const DEVICE_REDIRECT_URI: &str = "https://auth.openai.com/deviceauth/callback";
pub const BROWSER_REDIRECT_URI: &str = "http://localhost:1455/auth/callback";
pub const BROWSER_SCOPE: &str = "openid profile email offline_access";
pub const DEVICE_DEFAULT_EXPIRES_IN: u64 = 900;
pub const USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
pub const ORIGINATOR: &str = "codex_cli_rs";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceStart {
    pub device_code: String,
    pub user_code: String,
    pub verify_url: String,
    pub expires_in: u64,
    pub interval_secs: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DevicePoll {
    Pending,
    SlowDown(u64),
    Authorized { code: String, code_verifier: String },
    Expired,
    Denied(String),
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    /// access token 过期时间（Unix 毫秒）。
    pub expires_at: Option<i64>,
    /// ChatGPT workspace / account id（来自 JWT claim）。
    pub account_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserStart {
    pub url: String,
    pub code_verifier: String,
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedCallback {
    pub code: String,
    pub state: Option<String>,
}

// ─────────────────────────── 请求构造（纯函数） ───────────────────────────

pub fn device_start_request() -> HttpRequest {
    HttpRequest::post_json(DEVICE_USERCODE_URL, json!({ "client_id": CLIENT_ID }))
        .with_header("User-Agent", ORIGINATOR)
}

pub fn device_poll_request(device_auth_id: &str, user_code: &str) -> HttpRequest {
    HttpRequest::post_json(
        DEVICE_TOKEN_URL,
        json!({ "device_auth_id": device_auth_id, "user_code": user_code }),
    )
    .with_header("User-Agent", ORIGINATOR)
}

pub fn token_exchange_request(code: &str, code_verifier: &str, redirect_uri: &str) -> HttpRequest {
    HttpRequest::post_form(
        OAUTH_TOKEN_URL,
        vec![
            ("grant_type".into(), "authorization_code".into()),
            ("code".into(), code.to_string()),
            ("redirect_uri".into(), redirect_uri.to_string()),
            ("client_id".into(), CLIENT_ID.to_string()),
            ("code_verifier".into(), code_verifier.to_string()),
        ],
    )
    .with_header("User-Agent", ORIGINATOR)
}

pub fn refresh_request(refresh_token: &str) -> HttpRequest {
    HttpRequest::post_form(
        OAUTH_TOKEN_URL,
        vec![
            ("grant_type".into(), "refresh_token".into()),
            ("refresh_token".into(), refresh_token.to_string()),
            ("client_id".into(), CLIENT_ID.to_string()),
            ("scope".into(), "openid profile email".into()),
        ],
    )
    .with_header("User-Agent", ORIGINATOR)
}

pub fn usage_request(access_token: &str, account_id: Option<&str>) -> HttpRequest {
    let mut request = HttpRequest::get(USAGE_URL).bearer(access_token);
    if let Some(account_id) = account_id.filter(|id| !id.trim().is_empty()) {
        request = request.with_header("ChatGPT-Account-Id", account_id.trim());
    }
    request.with_header("User-Agent", ORIGINATOR)
}

/// 浏览器 PKCE 授权页 URL。
pub fn build_authorize_url(redirect_uri: &str, code_challenge: &str, state: &str) -> String {
    format!(
        "{AUTHORIZE_URL}?response_type=code&client_id={}&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method=S256&state={}&id_token_add_organizations=true&codex_cli_simplified_flow=true&originator={}",
        percent_encode(CLIENT_ID),
        percent_encode(redirect_uri),
        percent_encode(BROWSER_SCOPE),
        percent_encode(code_challenge),
        percent_encode(state),
        percent_encode(ORIGINATOR),
    )
}

/// 生成一次浏览器 PKCE 登录的 URL + verifier + state。
pub fn start_browser_pkce() -> BrowserStart {
    let code_verifier = random_code_verifier();
    let state = random_state();
    let challenge = pkce_challenge(&code_verifier);
    BrowserStart {
        url: build_authorize_url(BROWSER_REDIRECT_URI, &challenge, &state),
        code_verifier,
        state,
    }
}

// ─────────────────────────── 响应解析（纯函数） ───────────────────────────

pub fn parse_device_start(body: &Value) -> Result<DeviceStart, String> {
    let device_code = str_field(body, "device_auth_id")
        .or_else(|| str_field(body, "device_code"))
        .ok_or_else(|| "Codex 设备码响应缺少 device_auth_id".to_string())?;
    let user_code =
        str_field(body, "user_code").ok_or_else(|| "Codex 设备码响应缺少 user_code".to_string())?;
    let expires_in = int_field(body, "expires_in")
        .filter(|v| *v > 0)
        .map(|v| v as u64)
        .unwrap_or(DEVICE_DEFAULT_EXPIRES_IN);
    let interval_secs = int_field(body, "interval")
        .filter(|v| *v > 0)
        .map(|v| v as u64)
        .unwrap_or(5)
        .clamp(1, 60);
    Ok(DeviceStart {
        device_code,
        user_code,
        verify_url: DEVICE_VERIFICATION_URL.to_string(),
        expires_in,
        interval_secs,
    })
}

pub fn parse_device_poll(status: u16, body: &Value) -> DevicePoll {
    if status == 403 || status == 404 {
        return DevicePoll::Pending;
    }
    if status == 410 {
        return DevicePoll::Expired;
    }
    if status == 429 {
        return DevicePoll::SlowDown(5);
    }
    if let Some(code) = super::oauth_error_code(body) {
        return match code.as_str() {
            "authorization_pending" | "pending" => DevicePoll::Pending,
            "slow_down" => DevicePoll::SlowDown(5),
            "expired_token" => DevicePoll::Expired,
            "access_denied" => DevicePoll::Denied("用户拒绝了授权".to_string()),
            other => DevicePoll::Failed(format!("Codex 设备码轮询失败: {other}")),
        };
    }
    if !(200..300).contains(&status) {
        return DevicePoll::Failed(format!("Codex 设备码轮询失败: HTTP {status}"));
    }
    if let (Some(code), Some(code_verifier)) = (
        str_field(body, "authorization_code"),
        str_field(body, "code_verifier"),
    ) {
        return DevicePoll::Authorized {
            code,
            code_verifier,
        };
    }
    if let Some(access_token) = str_field(body, "access_token") {
        // 少数环境直接返回 token：用 sentinel 让上层走 parse_token_response 分支。
        return DevicePoll::Authorized {
            code: access_token,
            code_verifier: String::new(),
        };
    }
    DevicePoll::Failed("Codex 设备码轮询响应无法识别".to_string())
}

/// 解析粘贴输入：直接 code，或完整回调 URL（`?code=..&state=..`）/ `code#state` 片段。
pub fn parse_callback_input(raw: &str) -> Result<ParsedCallback, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("回调内容不能为空".into());
    }
    if trimmed.contains("code=") {
        let params = super::parse_query_params(trimmed);
        let code = params
            .iter()
            .find(|(key, _)| key == "code")
            .map(|(_, value)| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "回调地址里没有 code 参数".to_string())?;
        let state = params
            .iter()
            .find(|(key, _)| key == "state")
            .map(|(_, value)| value.trim().to_string())
            .filter(|value| !value.is_empty());
        return Ok(ParsedCallback { code, state });
    }
    Ok(ParsedCallback {
        code: trimmed.to_string(),
        state: None,
    })
}

/// 解析 OAuth token 响应；未带 `expires_in` 时回退读 JWT `exp`。
pub fn parse_token_response(body: &Value) -> Result<TokenSet, String> {
    let access_token = str_field(body, "access_token")
        .ok_or_else(|| "Codex token 响应缺少 access_token".to_string())?;
    let refresh_token = str_field(body, "refresh_token");
    let id_token = str_field(body, "id_token");
    let expires_at = int_field(body, "expires_in")
        .filter(|v| *v > 0)
        .map(|secs| now_ms() + secs * 1000)
        .or_else(|| {
            decode_jwt_payload(&access_token)
                .and_then(|claims| claims.get("exp").and_then(Value::as_i64))
                .map(|secs| secs * 1000)
        });
    let claims = id_token
        .as_deref()
        .and_then(decode_jwt_payload)
        .or_else(|| decode_jwt_payload(&access_token));
    let account_id = claims.as_ref().and_then(extract_account_id);
    Ok(TokenSet {
        access_token,
        refresh_token,
        id_token,
        expires_at,
        account_id,
    })
}

fn extract_account_id(claims: &Value) -> Option<String> {
    str_field(claims, "chatgpt_account_id").or_else(|| {
        claims
            .get("https://api.openai.com/auth")
            .and_then(|auth| str_field(auth, "chatgpt_account_id"))
    })
}

/// 从 token 集合提取脱敏身份（login / plan / org / edition）。
pub fn identity_from_tokens(tokens: &TokenSet) -> AccountIdentity {
    let claims = tokens
        .id_token
        .as_deref()
        .and_then(decode_jwt_payload)
        .or_else(|| decode_jwt_payload(&tokens.access_token));
    let Some(claims) = claims else {
        return AccountIdentity {
            login: None,
            plan: None,
            org: tokens.account_id.clone(),
            edition: None,
        };
    };
    let login = str_field(&claims, "email").or_else(|| str_field(&claims, "preferred_username"));
    let auth_claim = claims.get("https://api.openai.com/auth");
    let plan_raw = auth_claim
        .and_then(|auth| str_field(auth, "chatgpt_plan_type"))
        .or_else(|| str_field(&claims, "chatgpt_plan_type"));
    let plan = plan_raw.as_deref().and_then(plan_label);
    AccountIdentity {
        login,
        plan,
        org: tokens
            .account_id
            .clone()
            .or_else(|| auth_claim.and_then(|auth| str_field(auth, "organization_id"))),
        edition: None,
    }
}

/// `plan_type` → 展示名（对齐 Codex `/status` 叫法）。
pub fn plan_label(plan_type: &str) -> Option<String> {
    let plan = plan_type.trim().to_ascii_lowercase();
    let label = match plan.as_str() {
        "" | "unknown" => return None,
        "free" => "Free",
        "go" => "Go",
        "plus" => "Plus",
        "prolite" => "Pro 100",
        "pro" => "Pro 200",
        "promax" => "Pro 500",
        "team" | "self_serve_business_usage_based" => "Business",
        "self_serve_business_prolite" => "Business Premium",
        "edu" => "Edu",
        "edu_plus" => "Edu Plus",
        "edu_pro" => "Edu Pro",
        p if p == "business" || p == "ent26" || p.starts_with("enterprise") => "Enterprise",
        _ => return Some(plan_type.trim().to_string()),
    };
    Some(label.to_string())
}

fn window_id(seconds: i64) -> String {
    match seconds {
        18_000 => "5h".to_string(),
        604_800 => "7d".to_string(),
        2_592_000 => "30d".to_string(),
        s if s >= 86_400 => format!("{}d", s / 86_400),
        s => format!("{}h", (s / 3_600).max(1)),
    }
}

/// 解析 `wham/usage` 为额度缓存（窗口 + credits + 套餐）。
pub fn parse_usage(body: &Value) -> AccountQuotaCache {
    let mut windows = Vec::new();
    if let Some(rate_limit) = body.get("rate_limit") {
        for (key, fallback_id) in [("primary_window", "primary"), ("secondary_window", "secondary")]
        {
            let Some(window) = rate_limit.get(key).filter(|v| v.is_object()) else {
                continue;
            };
            let id = int_field(window, "limit_window_seconds")
                .filter(|v| *v > 0)
                .map(window_id)
                .unwrap_or_else(|| fallback_id.to_string());
            windows.push(AccountQuotaWindow {
                id,
                used: f64_field(window, "used_percent"),
                limit: Some(100.0),
                reset_at: int_field(window, "reset_at").map(|secs| secs * 1000),
                label: None,
            });
        }
    }
    let credits = body.get("credits").and_then(|credits| {
        let has_credits = credits.get("has_credits").and_then(Value::as_bool) == Some(true);
        let unlimited = credits.get("unlimited").and_then(Value::as_bool) == Some(true);
        let balance = f64_field(credits, "balance");
        if !has_credits && !unlimited && balance.is_none() {
            return None;
        }
        Some(AccountQuotaCredits {
            balance,
            used: None,
            remaining: balance,
            unlimited,
            reset_credits: None,
        })
    });
    let plan = str_field(body, "plan_type").as_deref().and_then(plan_label);
    AccountQuotaCache {
        plan,
        windows,
        credits,
        balance: None,
        fetched_at: Some(now_ms()),
        source: Some("codex".to_string()),
        last_error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_device_start_parses_openai_shape() {
        let body = json!({ "device_auth_id": "dev-abc", "user_code": "ABCD-1234", "interval": "5" });
        let start = parse_device_start(&body).expect("device start");
        assert_eq!(start.device_code, "dev-abc");
        assert_eq!(start.user_code, "ABCD-1234");
        assert_eq!(start.verify_url, DEVICE_VERIFICATION_URL);
        assert_eq!(start.expires_in, 900);
        assert_eq!(start.interval_secs, 5);
        assert_eq!(start.verify_url, "https://auth.openai.com/codex/device");

        let req = device_start_request();
        assert_eq!(req.method, "POST");
        assert_eq!(req.url, DEVICE_USERCODE_URL);
        assert_eq!(req.json_body, Some(json!({ "client_id": CLIENT_ID })));
        assert!(parse_device_start(&json!({})).is_err());
    }

    #[test]
    fn fixture_device_poll_pending_authorized_expired() {
        // 403 / 404 = 用户未完成授权
        assert_eq!(parse_device_poll(403, &json!({})), DevicePoll::Pending);
        assert_eq!(parse_device_poll(404, &json!({})), DevicePoll::Pending);
        assert_eq!(parse_device_poll(410, &json!({})), DevicePoll::Expired);
        assert_eq!(
            parse_device_poll(400, &json!({ "error": "authorization_pending" })),
            DevicePoll::Pending
        );
        assert_eq!(
            parse_device_poll(200, &json!({ "authorization_code": "auth-code", "code_verifier": "ver-1" })),
            DevicePoll::Authorized { code: "auth-code".into(), code_verifier: "ver-1".into() }
        );
        let poll = device_poll_request("dev-abc", "ABCD-1234");
        assert_eq!(poll.url, DEVICE_TOKEN_URL);
        assert_eq!(
            poll.json_body,
            Some(json!({ "device_auth_id": "dev-abc", "user_code": "ABCD-1234" }))
        );
    }

    #[test]
    fn fixture_browser_pkce_url_and_callback_parse() {
        let start = start_browser_pkce();
        assert!(start.url.starts_with(AUTHORIZE_URL));
        assert!(start.url.contains("code_challenge_method=S256"));
        assert!(start.url.contains("client_id=app_EMoamEEZ73f0CkXaXp7hrann"));
        assert!(start.url.contains(&format!("state={}", start.state)));
        assert!(start.url.contains(&format!(
            "code_challenge={}",
            pkce_challenge(&start.code_verifier)
        )));
        assert!(start.url.contains("redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback"));

        let parsed = parse_callback_input(&format!(
            "http://localhost:1455/auth/callback?code=cb-code&state={}",
            start.state
        ))
        .expect("callback");
        assert_eq!(parsed.code, "cb-code");
        assert_eq!(parsed.state.as_deref(), Some(start.state.as_str()));
        let raw = parse_callback_input("  just-the-code ").expect("raw code");
        assert_eq!(raw.code, "just-the-code");
        assert!(raw.state.is_none());
        assert!(parse_callback_input("   ").is_err());
    }

    #[test]
    fn fixture_token_response_and_identity_from_jwt() {
        // {"exp":1700000000,"email":"dev@example.com","https://api.openai.com/auth":{"chatgpt_account_id":"acct-1","chatgpt_plan_type":"plus"}}
        let claims_b64 = "eyJleHAiOjE3MDAwMDAwMDAsImVtYWlsIjoiZGV2QGV4YW1wbGUuY29tIiwiaHR0cHM6Ly9hcGkub3BlbmFpLmNvbS9hdXRoIjp7ImNoYXRncHRfYWNjb3VudF9pZCI6ImFjY3QtMSIsImNoYXRncHRfcGxhbl90eXBlIjoicGx1cyJ9fQ";
        let id_token = format!("hdr.{claims_b64}.sig");
        let body = json!({
            "access_token": "at-1",
            "refresh_token": "rt-1",
            "id_token": id_token,
            "expires_in": 3600,
        });
        let tokens = parse_token_response(&body).expect("tokens");
        assert_eq!(tokens.access_token, "at-1");
        assert_eq!(tokens.refresh_token.as_deref(), Some("rt-1"));
        assert!(tokens.expires_at.unwrap() > now_ms());
        assert_eq!(tokens.account_id.as_deref(), Some("acct-1"));
        let identity = identity_from_tokens(&tokens);
        assert_eq!(identity.login.as_deref(), Some("dev@example.com"));
        assert_eq!(identity.plan.as_deref(), Some("Plus"));
        assert_eq!(identity.org.as_deref(), Some("acct-1"));
        assert!(parse_token_response(&json!({})).is_err());

        let exchange = token_exchange_request("cb-code", &start_verifier(), BROWSER_REDIRECT_URI);
        assert_eq!(exchange.url, OAUTH_TOKEN_URL);
        let form = exchange.form.expect("form");
        assert!(form.contains(&("grant_type".into(), "authorization_code".into())));
        assert!(form.contains(&("code".into(), "cb-code".into())));
        assert!(form.contains(&("client_id".into(), CLIENT_ID.into())));
        assert!(form.contains(&("code_verifier".into(), start_verifier())));
    }

    fn start_verifier() -> String {
        "verifier-xyz".to_string()
    }

    #[test]
    fn fixture_wham_usage_parses_windows_credits_plan() {
        let body = json!({
            "plan_type": "pro",
            "rate_limit": {
                "primary_window": { "used_percent": 42.5, "limit_window_seconds": 18000, "reset_at": 1700003600 },
                "secondary_window": { "used_percent": "7", "limit_window_seconds": 604800, "reset_at": 1700500000 }
            },
            "credits": { "has_credits": true, "unlimited": false, "balance": "62500" }
        });
        let quota = parse_usage(&body);
        assert_eq!(quota.plan.as_deref(), Some("Pro 200"));
        assert_eq!(quota.source.as_deref(), Some("codex"));
        assert_eq!(quota.windows.len(), 2);
        assert_eq!(quota.windows[0].id, "5h");
        assert_eq!(quota.windows[0].used, Some(42.5));
        assert_eq!(quota.windows[0].limit, Some(100.0));
        assert_eq!(quota.windows[0].reset_at, Some(1_700_003_600_000));
        assert_eq!(quota.windows[1].id, "7d");
        assert_eq!(quota.windows[1].used, Some(7.0));
        let credits = quota.credits.expect("credits");
        assert_eq!(credits.balance, Some(62500.0));
        assert!(!credits.unlimited);

        let req = usage_request("tok-1", Some("acct-1"));
        assert_eq!(req.url, USAGE_URL);
        assert!(req
            .headers
            .contains(&("Authorization".into(), "Bearer tok-1".into())));
        assert!(req
            .headers
            .contains(&("ChatGPT-Account-Id".into(), "acct-1".into())));
    }
}