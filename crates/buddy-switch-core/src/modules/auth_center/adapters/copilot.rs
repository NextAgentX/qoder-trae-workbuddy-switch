//! GitHub Copilot adapter：GitHub 设备码登录（github.com / GHES 域）+ 用户信息 + 额度解析。
//!
//! 常量与端点对齐参考实现 `cc-switch/src-tauri/src/proxy/providers/copilot_auth.rs`：
//! - 设备码：`POST https://{domain}/login/device/code`；换 token：`POST https://{domain}/login/oauth/access_token`；
//! - 用户信息：`GET https://api.github.com/user`（GHES：`https://{domain}/api/v3/user`）；
//! - github.com 用 `Iv1.b507a08c87ecfe98`，其它域（GHES）用 `Ov23li8tweQw6odWQebz`。

use serde_json::Value;

use super::super::http::HttpRequest;
use super::{f64_field, int_field, now_ms, str_field};
use crate::modules::upstream_accounts::{
    AccountIdentity, AccountQuotaCache, AccountQuotaCredits, AccountQuotaWindow,
};

pub const CLIENT_ID: &str = "Iv1.b507a08c87ecfe98";
pub const CLIENT_ID_GHES: &str = "Ov23li8tweQw6odWQebz";
pub const DEFAULT_DOMAIN: &str = "github.com";
pub const DEVICE_SCOPE: &str = "read:user";
pub const DEFAULT_EXPIRES_IN: u64 = 900;
pub const COPILOT_QUOTA_URL: &str = "https://api.github.com/copilot_internal/user";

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
    Authorized { access_token: String },
    Expired,
    Denied(String),
    Failed(String),
}

/// 归一化 GHE 域名：剥协议 / 路径 / 空白；只接受主机名（可带端口）。
pub fn normalize_domain(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(DEFAULT_DOMAIN.to_string());
    }
    let host = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host = host.split('/').next().unwrap_or("").trim();
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
        || host.starts_with('.')
        || host.ends_with('.')
    {
        return Err(format!("GHE 域名不合法: {raw}"));
    }
    Ok(host.to_ascii_lowercase())
}

pub fn client_id_for(domain: &str) -> &'static str {
    if domain.eq_ignore_ascii_case(DEFAULT_DOMAIN) {
        CLIENT_ID
    } else {
        CLIENT_ID_GHES
    }
}

pub fn device_code_url(domain: &str) -> String {
    format!("https://{domain}/login/device/code")
}

pub fn access_token_url(domain: &str) -> String {
    format!("https://{domain}/login/oauth/access_token")
}

pub fn api_base(domain: &str) -> String {
    if domain.eq_ignore_ascii_case(DEFAULT_DOMAIN) {
        "https://api.github.com".to_string()
    } else {
        format!("https://{domain}/api/v3")
    }
}

// ─────────────────────────── 请求构造（纯函数） ───────────────────────────

pub fn device_start_request(domain: &str) -> HttpRequest {
    HttpRequest::post_form(
        device_code_url(domain),
        vec![
            ("client_id".into(), client_id_for(domain).to_string()),
            ("scope".into(), DEVICE_SCOPE.to_string()),
        ],
    )
}

pub fn device_poll_request(domain: &str, device_code: &str) -> HttpRequest {
    HttpRequest::post_form(
        access_token_url(domain),
        vec![
            ("client_id".into(), client_id_for(domain).to_string()),
            ("device_code".into(), device_code.to_string()),
            (
                "grant_type".into(),
                "urn:ietf:params:oauth:grant-type:device_code".to_string(),
            ),
        ],
    )
}

pub fn user_request(domain: &str, access_token: &str) -> HttpRequest {
    HttpRequest::get(format!("{}/user", api_base(domain))).bearer(access_token)
}

pub fn quota_request(github_token: &str) -> HttpRequest {
    HttpRequest::get(COPILOT_QUOTA_URL)
        .bearer(github_token)
        .with_header("Accept", "application/json")
}

// ─────────────────────────── 响应解析（纯函数） ───────────────────────────

pub fn parse_device_start(body: &Value) -> Result<DeviceStart, String> {
    let device_code =
        str_field(body, "device_code").ok_or_else(|| "GitHub 设备码响应缺少 device_code".to_string())?;
    let user_code =
        str_field(body, "user_code").ok_or_else(|| "GitHub 设备码响应缺少 user_code".to_string())?;
    let verify_url = str_field(body, "verification_uri")
        .unwrap_or_else(|| "https://github.com/login/device".to_string());
    let expires_in = int_field(body, "expires_in")
        .filter(|v| *v > 0)
        .map(|v| v as u64)
        .unwrap_or(DEFAULT_EXPIRES_IN);
    let interval_secs = int_field(body, "interval")
        .filter(|v| *v > 0)
        .map(|v| v as u64)
        .unwrap_or(5)
        .clamp(1, 60);
    Ok(DeviceStart {
        device_code,
        user_code,
        verify_url,
        expires_in,
        interval_secs,
    })
}

pub fn parse_device_poll(status: u16, body: &Value) -> DevicePoll {
    if let Some(code) = super::oauth_error_code(body) {
        return match code.as_str() {
            "authorization_pending" => DevicePoll::Pending,
            "slow_down" => DevicePoll::SlowDown(5),
            "expired_token" => DevicePoll::Expired,
            "access_denied" => DevicePoll::Denied("用户拒绝了授权".to_string()),
            other => DevicePoll::Failed(format!(
                "GitHub 设备码轮询失败: {other}{}",
                str_field(body, "error_description")
                    .map(|desc| format!("（{desc}）"))
                    .unwrap_or_default()
            )),
        };
    }
    if !(200..300).contains(&status) {
        return DevicePoll::Failed(format!("GitHub 设备码轮询失败: HTTP {status}"));
    }
    match str_field(body, "access_token") {
        Some(access_token) => DevicePoll::Authorized { access_token },
        None => DevicePoll::Failed("GitHub 设备码响应缺少 access_token".to_string()),
    }
}

/// 解析 `GET /user`：login 优先，回退 email / name。
pub fn parse_user(body: &Value) -> AccountIdentity {
    AccountIdentity {
        login: str_field(body, "login")
            .or_else(|| str_field(body, "email"))
            .or_else(|| str_field(body, "name")),
        plan: None,
        org: str_field(body, "company"),
        edition: None,
    }
}

/// 解析 `copilot_internal/user` 为额度缓存（`quota_snapshots` 各窗口 + 套餐）。
pub fn parse_quota(body: &Value) -> AccountQuotaCache {
    let plan = str_field(body, "copilot_plan").map(|plan| match plan.as_str() {
        "free" => "Free".to_string(),
        "individual" => "Individual".to_string(),
        "business" => "Business".to_string(),
        "enterprise" => "Enterprise".to_string(),
        other => other.to_string(),
    });
    let mut windows = Vec::new();
    let mut credits: Option<AccountQuotaCredits> = None;
    if let Some(snapshots) = body.get("quota_snapshots").and_then(Value::as_object) {
        for (key, snapshot) in snapshots {
            if !snapshot.is_object() {
                continue;
            }
            let entitlement = f64_field(snapshot, "entitlement");
            let remaining = f64_field(snapshot, "remaining");
            let unlimited = snapshot.get("unlimited").and_then(Value::as_bool) == Some(true);
            let used = match (entitlement, remaining) {
                (Some(limit), Some(left)) => Some((limit - left).max(0.0)),
                _ => None,
            };
            let reset_at = str_field(snapshot, "quota_reset_date")
                .and_then(|raw| chrono::DateTime::parse_from_rfc3339(&raw).ok())
                .map(|dt| dt.timestamp_millis());
            windows.push(AccountQuotaWindow {
                id: key.clone(),
                used,
                limit: entitlement,
                reset_at,
                label: None,
            });
            if key == "premium_interactions" {
                credits = Some(AccountQuotaCredits {
                    balance: remaining,
                    used,
                    remaining,
                    unlimited,
                    reset_credits: None,
                });
            }
        }
    }
    AccountQuotaCache {
        plan,
        windows,
        credits,
        balance: None,
        fetched_at: Some(now_ms()),
        source: Some("copilot".to_string()),
        last_error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fixture_device_start_and_poll() {
        let domain = normalize_domain("https://GitHub.Example.com/").expect("domain");
        assert_eq!(domain, "github.example.com");
        assert_ne!(client_id_for(&domain), CLIENT_ID, "GHE 域使用 GHES client id");
        assert_eq!(client_id_for("github.com"), CLIENT_ID);
        assert_eq!(device_code_url("github.com"), "https://github.com/login/device/code");
        assert_eq!(api_base("github.com"), "https://api.github.com");
        assert_eq!(api_base("ghe.example.com"), "https://ghe.example.com/api/v3");
        assert!(normalize_domain("bad domain !").is_err());

        let body = json!({
            "device_code": "gh-dev-1",
            "user_code": "WXYZ-9876",
            "verification_uri": "https://github.com/login/device",
            "expires_in": 900,
            "interval": 5
        });
        let start = parse_device_start(&body).expect("start");
        assert_eq!(start.device_code, "gh-dev-1");
        assert_eq!(start.user_code, "WXYZ-9876");
        assert_eq!(start.verify_url, "https://github.com/login/device");
        assert_eq!(start.interval_secs, 5);

        let req = device_start_request("github.com");
        assert_eq!(req.url, "https://github.com/login/device/code");
        let form = req.form.expect("form");
        assert!(form.contains(&("client_id".into(), CLIENT_ID.into())));

        let poll = device_poll_request("ghe.example.com", "gh-dev-1");
        assert_eq!(poll.url, "https://ghe.example.com/login/oauth/access_token");
        let form = poll.form.expect("form");
        assert!(form.contains(&("client_id".into(), CLIENT_ID_GHES.into())));
        assert!(form.contains(&(
            "grant_type".into(),
            "urn:ietf:params:oauth:grant-type:device_code".into()
        )));
    }

    #[test]
    fn fixture_poll_outcomes() {
        assert_eq!(
            parse_device_poll(200, &json!({ "error": "authorization_pending" })),
            DevicePoll::Pending
        );
        assert_eq!(
            parse_device_poll(200, &json!({ "error": "slow_down", "interval": 10 })),
            DevicePoll::SlowDown(5)
        );
        assert_eq!(
            parse_device_poll(200, &json!({ "error": "expired_token" })),
            DevicePoll::Expired
        );
        assert_eq!(
            parse_device_poll(200, &json!({ "error": "access_denied" })),
            DevicePoll::Denied("用户拒绝了授权".into())
        );
        assert_eq!(
            parse_device_poll(200, &json!({ "access_token": "gho_xxx", "token_type": "bearer", "scope": "read:user" })),
            DevicePoll::Authorized { access_token: "gho_xxx".into() }
        );
        assert!(matches!(parse_device_poll(500, &json!({})), DevicePoll::Failed(_)));
    }

    #[test]
    fn fixture_user_and_quota_parse() {
        let user = parse_user(&json!({ "login": "octocat", "email": "octo@example.com", "company": "ACME" }));
        assert_eq!(user.login.as_deref(), Some("octocat"));
        assert_eq!(user.org.as_deref(), Some("ACME"));

        let quota = parse_quota(&json!({
            "copilot_plan": "individual",
            "quota_snapshots": {
                "premium_interactions": {
                    "entitlement": 300,
                    "remaining": 250,
                    "unlimited": false,
                    "quota_reset_date": "2026-12-31T00:00:00Z"
                },
                "chat": { "entitlement": 1000, "remaining": 800, "unlimited": false }
            }
        }));
        assert_eq!(quota.plan.as_deref(), Some("Individual"));
        assert_eq!(quota.source.as_deref(), Some("copilot"));
        assert_eq!(quota.windows.len(), 2);
        let premium = quota.windows.iter().find(|w| w.id == "premium_interactions").unwrap();
        assert_eq!(premium.limit, Some(300.0));
        assert_eq!(premium.used, Some(50.0));
        assert!(premium.reset_at.is_some());
        let credits = quota.credits.expect("credits");
        assert_eq!(credits.remaining, Some(250.0));
        assert_eq!(credits.used, Some(50.0));
        assert!(!credits.unlimited);
    }
}