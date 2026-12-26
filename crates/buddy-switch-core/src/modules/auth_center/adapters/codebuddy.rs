//! CodeBuddy 授权来源 adapter：本机凭据文件快照收录 / 写回 + 个人 / 企业额度。
//!
//! 只读参考：`D:\_refs\cc-switch\src-tauri\src\services\codebuddy_account\{mod.rs,quota.rs}`。
//! 凭据文件为明文 JSON（`<数据目录>/CodeBuddyExtension/Data/Public/auth/` 下的
//! `Tencent-Cloud.coding-copilot.info`）。收录 / 写回都走注入点或纯路径函数，单测用
//! 临时目录 + `FakeTransport`，不联网、不碰真实凭据文件。

use serde_json::Value;
use std::path::{Path, PathBuf};

use super::super::http::{HttpRequest, HttpTransport};
use super::{now_ms, str_field};
use crate::modules::auth_center::native;
use crate::modules::config;
use crate::modules::upstream_accounts::{
    AccountIdentity, AccountQuotaCache, AccountQuotaCredits,
};

/// 凭据文件名（国内版 / 国际版共用，靠 `auth.domain` 区分）。
pub const CREDENTIAL_FILENAME: &str = "Tencent-Cloud.coding-copilot.info";
/// 覆盖凭据目录的环境变量名（测试、调试用）。
pub const AUTH_DIR_ENV: &str = "CC_SWITCH_CODEBUDDY_AUTH_DIR";

const SUMMARY_PATH: &str = "/billing/meter/get-user-resource-summary";
const ENTERPRISE_USAGE_PATH: &str = "/v2/billing/meter/get-enterprise-user-usage";

/// 只往这些站点发令牌（`auth.domain` 后缀；照抄参考 quota.rs `ALLOWED_DOMAIN_SUFFIXES`）。
const ALLOWED_DOMAIN_SUFFIXES: &[&str] = &[
    "codebuddy.cn",
    "codebuddy.ai",
    "workbuddy.cn",
    "copilot.tencent.com",
    "copilot-staging.tencent.com",
    "copilot.qq.com",
    "copilot-staging.qq.com",
];

// ─────────────────────────── 路径派生（纯函数，便于单测） ───────────────────────────

/// 凭据目录纯函数：`override_dir` 非空优先；否则按平台从 home / LOCALAPPDATA 推导。
pub fn auth_dir_for(
    home: &Path,
    local_app_data: Option<&str>,
    override_dir: Option<&str>,
) -> PathBuf {
    if let Some(dir) = override_dir
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        return PathBuf::from(dir);
    }

    #[cfg(windows)]
    {
        let base = local_app_data
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Local"));
        base.join("CodeBuddyExtension")
            .join("Data")
            .join("Public")
            .join("auth")
    }
    #[cfg(target_os = "macos")]
    {
        home.join("Library")
            .join("Application Support")
            .join("CodeBuddyExtension")
            .join("Data")
            .join("Public")
            .join("auth")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        home.join(".local")
            .join("share")
            .join("CodeBuddyExtension")
            .join("Data")
            .join("Public")
            .join("auth")
    }
}

/// 生产路径：读环境覆盖 → home / LOCALAPPDATA 推导。
pub fn auth_dir() -> PathBuf {
    let override_dir = native::env_nonempty(AUTH_DIR_ENV);
    let local_app_data = native::env_nonempty("LOCALAPPDATA");
    auth_dir_for(
        &config::home_dir(),
        local_app_data.as_deref(),
        override_dir.as_deref(),
    )
}

/// 凭据文件完整路径。
pub fn credential_path() -> PathBuf {
    auth_dir().join(CREDENTIAL_FILENAME)
}

// ─────────────────────────── 收录（凭据文件 → NativeAccount） ───────────────────────────

/// 从指定路径收录（测试注入临时文件；生产走 [`collect_native`]）。
pub fn collect_native_at(path: &Path) -> Result<Option<super::NativeAccount>, String> {
    let Some(root) = native::read_json(path)? else {
        return Ok(None);
    };
    let Some(account) = root.get("account") else {
        return Ok(None);
    };
    let Some(auth) = root.get("auth") else {
        return Ok(None);
    };
    if !account.is_object() || !auth.is_object() {
        return Ok(None);
    }

    let Some(access_token) = str_field(auth, "accessToken") else {
        return Ok(None);
    };
    let refresh_credential = str_field(auth, "refreshToken");

    let uid = match account.get("uid") {
        Some(Value::String(uid)) if !uid.trim().is_empty() => uid.trim().to_string(),
        Some(Value::Number(uid)) => uid.to_string(),
        _ => return Ok(None),
    };
    let nickname = str_field(account, "nickname");
    let enterprise_id = str_field(account, "enterpriseId");
    let domain = str_field(auth, "domain");

    let name = nickname.clone().unwrap_or_else(|| uid.clone());
    let login = nickname.clone().unwrap_or_else(|| uid.clone());
    let expires_at = expires_at(auth);

    Ok(Some(super::NativeAccount {
        name,
        identity: AccountIdentity {
            login: Some(login),
            plan: None,
            org: enterprise_id.clone().or_else(|| domain.clone()),
            edition: domain.clone(),
        },
        credential: access_token,
        refresh_credential,
        envelope: serde_json::json!({
            "kind": "codebuddy-snapshot",
            "raw": root,
            "realm": domain,
        }),
        expires_at,
        native_slot: Some("file-set"),
        in_use: true,
        credential_kind: "snapshot",
        secret_kind: "codebuddy-snapshot",
    }))
}

/// 生产路径：读默认凭据文件。
pub fn collect_native() -> Result<Option<super::NativeAccount>, String> {
    collect_native_at(&credential_path())
}

/// 解析 access token 过期时间：`expiresAt`（毫秒）优先；兜底 `lastRefreshTime + expiresIn*1000`。
fn expires_at(auth: &Value) -> Option<i64> {
    timestamp_ms(auth.get("expiresAt")).or_else(|| {
        let refreshed = timestamp_ms(auth.get("lastRefreshTime"))?;
        let seconds = match auth.get("expiresIn") {
            Some(Value::Number(n)) => n.as_f64(),
            Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
            _ => None,
        }?;
        Some(refreshed + (seconds * 1000.0) as i64)
    })
}

/// 时间戳统一成毫秒：小于 1e12 的按秒算；也认 RFC3339 字符串。
fn timestamp_ms(value: Option<&Value>) -> Option<i64> {
    if let Some(Value::String(text)) = value {
        if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(text.trim()) {
            return Some(parsed.timestamp_millis());
        }
    }
    let number = match value {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        _ => None,
    }?;
    Some(if number < 1e12 {
        (number * 1000.0) as i64
    } else {
        number as i64
    })
}

// ─────────────────────────── 写回（NativeAccount → 凭据文件） ───────────────────────────

/// 把信封里的 `raw` 整条写回指定路径（测试注入临时文件；生产走 [`switch_native`]）。
pub fn switch_native_to(
    path: &Path,
    envelope: &Value,
) -> Result<super::SwitchOutcome, String> {
    let raw = envelope
        .get("raw")
        .ok_or_else(|| "CodeBuddy 写回失败: 信封缺少 raw".to_string())?;
    let bytes = serde_json::to_vec(raw).map_err(|e| format!("CodeBuddy 凭据序列化失败: {e}"))?;
    native::write_file(path, &bytes).map_err(|e| format!("CodeBuddy 写回失败: {e}"))?;
    Ok(super::SwitchOutcome {
        requires_restart: true,
    })
}

/// 生产路径：写回默认凭据文件。
pub fn switch_native(
    _account_id: &str,
    envelope: &Value,
) -> Result<super::SwitchOutcome, String> {
    switch_native_to(&credential_path(), envelope)
}

// ─────────────────────────── 额度查询 ───────────────────────────

/// 从快照信封查额度：个人号查资源汇总，企业号（带 `enterpriseId`）查企业用量。
pub fn quota_refresh(
    transport: &dyn HttpTransport,
    envelope: &Value,
) -> Result<AccountQuotaCache, String> {
    let raw = envelope
        .get("raw")
        .ok_or_else(|| "CodeBuddy 额度信封缺少 raw".to_string())?;
    let account = raw.get("account");
    let auth = raw.get("auth");

    let access_token = auth
        .and_then(|a| str_field(a, "accessToken"))
        .ok_or_else(|| "CodeBuddy 凭据为空，无法查询额度".to_string())?;
    let uid = account
        .and_then(|a| match a.get("uid") {
            Some(Value::String(uid)) if !uid.trim().is_empty() => Some(uid.trim().to_string()),
            Some(Value::Number(uid)) => Some(uid.to_string()),
            _ => None,
        })
        .ok_or_else(|| "CodeBuddy 凭据缺少 uid".to_string())?;
    let domain = auth.and_then(|a| str_field(a, "domain"));
    let enterprise_id = account.and_then(|a| str_field(a, "enterpriseId"));
    let is_enterprise = enterprise_id.is_some();

    let base = base_url(domain.as_deref())?;
    let path = if is_enterprise {
        ENTERPRISE_USAGE_PATH
    } else {
        SUMMARY_PATH
    };
    let url = format!("{base}{path}");

    let mut headers = vec![
        ("Authorization".to_string(), format!("Bearer {access_token}")),
        ("X-User-Id".to_string(), uid),
        ("X-Product".to_string(), "SaaS".to_string()),
        ("Accept".to_string(), "application/json".to_string()),
    ];
    if let Some(domain) = domain.as_deref() {
        headers.push(("X-Domain".to_string(), domain.to_string()));
    }
    if let Some(enterprise_id) = enterprise_id.as_deref() {
        headers.push(("X-Enterprise-Id".to_string(), enterprise_id.to_string()));
        headers.push(("X-Tenant-Id".to_string(), enterprise_id.to_string()));
    }

    let mut req = HttpRequest::post_json(url, serde_json::json!({}));
    req.headers = headers;

    let resp = transport
        .send(&req)
        .map_err(|e| format!("CodeBuddy 额度请求失败: {e}"))?;
    if resp.status == 401 {
        return Err("CodeBuddy 登录已失效，请重新登录".to_string());
    }
    if !resp.is_success() {
        return Err(format!("CodeBuddy 额度查询失败: HTTP {}", resp.status));
    }

    let data = parse_billing_envelope(&resp.body)?;
    if is_enterprise {
        parse_enterprise(&data)
    } else {
        parse_personal(&data)
    }
}

/// `auth.domain` → 站点根地址；不在白名单内的域名不发令牌。
fn base_url(domain: Option<&str>) -> Result<String, String> {
    let host = domain
        .ok_or_else(|| "CodeBuddy 凭据缺少 domain，没有查询额度".to_string())?
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let valid = host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    if host.is_empty() || !valid {
        return Err(format!("CodeBuddy 认不出这个站点: {domain:?}"));
    }
    let allowed = ALLOWED_DOMAIN_SUFFIXES
        .iter()
        .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")));
    if !allowed {
        return Err(format!("CodeBuddy 站点不在额度白名单: {host}"));
    }
    Ok(format!("https://{host}"))
}

/// 拆开 `{code, msg, data}`：`code != 0` 视为业务拒绝。
fn parse_billing_envelope(body: &Value) -> Result<Value, String> {
    let code = body.get("code").and_then(Value::as_i64).unwrap_or(0);
    if code != 0 {
        let message = body
            .get("msg")
            .or_else(|| body.get("message"))
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("code {code}"));
        return Err(format!("CodeBuddy 额度被拒: {message}"));
    }
    match body.get("data") {
        Some(data) if data.is_object() => Ok(data.clone()),
        _ => Err("CodeBuddy 额度响应缺少 data".to_string()),
    }
}

/// 个人号：`Packages[]` 各包总量 / 剩余 / 已用相加，套餐名取 `SubscriptionPackageName`。
fn parse_personal(data: &Value) -> Result<AccountQuotaCache, String> {
    let mut remaining = 0.0;
    let mut used = 0.0;
    for package in data
        .get("Packages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        remaining += amount(package.get("CycleRemainCapacity"));
        used += amount(package.get("CycleUsedCapacity"));
    }
    let plan = data
        .get("SubscriptionPackageName")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string);

    Ok(AccountQuotaCache {
        plan,
        windows: Vec::new(),
        credits: Some(AccountQuotaCredits {
            balance: Some(remaining),
            used: Some(used),
            remaining: Some(remaining),
            unlimited: false,
            reset_credits: None,
        }),
        balance: Some(remaining),
        fetched_at: Some(now_ms()),
        source: Some("codebuddy".to_string()),
        last_error: None,
    })
}

/// 企业号：`limit_num`（-1 不限量）与 `used_num`；老字段 `limitNum` / `credit` 也认。
fn parse_enterprise(data: &Value) -> Result<AccountQuotaCache, String> {
    let raw_limit = data
        .get("limit_num")
        .or_else(|| data.get("limitNum"))
        .map(|v| amount(Some(v)));
    let unlimited = raw_limit.is_some_and(|limit| limit < 0.0);
    let total = if unlimited { 0.0 } else { raw_limit.unwrap_or(0.0) };
    let used = amount(data.get("used_num").or_else(|| data.get("credit")));
    let remaining = if unlimited { 0.0 } else { (total - used).max(0.0) };

    Ok(AccountQuotaCache {
        plan: None,
        windows: Vec::new(),
        credits: Some(AccountQuotaCredits {
            balance: Some(remaining),
            used: Some(used),
            remaining: Some(remaining),
            unlimited,
            reset_credits: None,
        }),
        balance: Some(remaining),
        fetched_at: Some(now_ms()),
        source: Some("codebuddy".to_string()),
        last_error: None,
    })
}

/// 数字或数字字符串（后端积分可能是 `"123.45"`）；认不出按 0。
fn amount(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
    .filter(|n| n.is_finite() && *n > 0.0)
    .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::auth_center::http::{FakeTransport, HttpResponse};
    use serde_json::json;

    fn fixture_root() -> Value {
        json!({
            "account": {
                "uid": "u-9",
                "nickname": "小码",
                "enterpriseId": "",
            },
            "auth": {
                "accessToken": "cb-at-1",
                "refreshToken": "cb-rt-1",
                "domain": "www.codebuddy.cn",
                "expiresAt": 1_791_912_333_558i64,
                "lastRefreshTime": 1_791_900_000_000i64,
                "expiresIn": 3600,
            },
        })
    }

    fn write_fixture(dir: &Path, root: &Value) -> PathBuf {
        let path = dir.join(CREDENTIAL_FILENAME);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent dir");
        }
        std::fs::write(&path, serde_json::to_vec(root).unwrap()).expect("write fixture");
        path
    }

    #[test]
    fn collect_reads_fixture_file() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-cb-collect-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = write_fixture(&dir, &fixture_root());

        // NativeAccount 未实现 Debug，不能用 unwrap/expect 消费携带它的 Result。
        let account = match collect_native_at(&path) {
            Ok(Some(account)) => account,
            _ => panic!("应有收录账号"),
        };
        assert_eq!(account.name, "小码");
        assert_eq!(account.identity.login.as_deref(), Some("小码"));
        assert_eq!(account.identity.org.as_deref(), Some("www.codebuddy.cn"));
        assert_eq!(account.identity.edition.as_deref(), Some("www.codebuddy.cn"));
        assert_eq!(account.credential, "cb-at-1");
        assert_eq!(account.refresh_credential.as_deref(), Some("cb-rt-1"));
        assert_eq!(account.expires_at, Some(1_791_912_333_558i64));
        assert_eq!(account.native_slot, Some("file-set"));
        assert_eq!(account.credential_kind, "snapshot");
        assert_eq!(account.secret_kind, "codebuddy-snapshot");
        assert_eq!(account.envelope["raw"], fixture_root());
        let _ = &dir;
    }

    #[test]
    fn collect_missing_file_is_none() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-cb-missing-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let path = dir.join(CREDENTIAL_FILENAME);
        match collect_native_at(&path) {
            Ok(None) => {}
            _ => panic!("缺凭据文件应返回 Ok(None)"),
        }
    }

    #[test]
    fn collect_empty_access_token_is_none() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-cb-empty-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut root = fixture_root();
        root["auth"]["accessToken"] = json!("");
        let path = write_fixture(&dir, &root);
        match collect_native_at(&path) {
            Ok(None) => {}
            _ => panic!("空 accessToken 应返回 Ok(None)"),
        }
    }

    #[test]
    fn switch_writes_raw_and_reads_back() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-cb-switch-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = write_fixture(&dir, &fixture_root());

        let account = match collect_native_at(&path) {
            Ok(Some(account)) => account,
            _ => panic!("收录失败"),
        };
        let outcome = match switch_native_to(&path, &account.envelope) {
            Ok(outcome) => outcome,
            _ => panic!("写回失败"),
        };
        assert!(outcome.requires_restart);

        let written = match collect_native_at(&path) {
            Ok(Some(account)) => account,
            _ => panic!("读回失败"),
        };
        assert_eq!(written.credential, "cb-at-1");
        assert_eq!(written.envelope["raw"], fixture_root());
    }

    #[test]
    fn auth_dir_for_prefers_override() {
        let home = Path::new("/home/user");
        let p = auth_dir_for(home, Some("C:/data/local"), Some("/opt/override/auth"));
        assert_eq!(p, PathBuf::from("/opt/override/auth"));
    }

    #[test]
    #[cfg(windows)]
    fn auth_dir_for_windows_uses_local_app_data() {
        let home = Path::new("C:/Users/Jackey");
        let p = auth_dir_for(home, Some("D:/Local"), None);
        assert!(p.to_string_lossy().replace('\\', "/").contains("D:/Local/CodeBuddyExtension/Data/Public/auth"));
        let fallback = auth_dir_for(home, None, None);
        assert!(fallback
            .to_string_lossy()
            .replace('\\', "/")
            .contains("C:/Users/Jackey/AppData/Local/CodeBuddyExtension/Data/Public/auth"));
    }

    #[test]
    fn quota_personal_success() {
        let envelope = json!({ "raw": fixture_root() });
        let fake = FakeTransport::new(vec![Ok(HttpResponse::ok(json!({
            "code": 0,
            "data": {
                "SubscriptionPackageName": "专业版",
                "Packages": [
                    { "CycleTotalCapacity": 1000.0, "CycleRemainCapacity": 600.0, "CycleUsedCapacity": 400.0 }
                ]
            }
        })))]);
        let quota = quota_refresh(&fake, &envelope).unwrap();
        assert_eq!(quota.source.as_deref(), Some("codebuddy"));
        assert_eq!(quota.plan.as_deref(), Some("专业版"));
        let credits = quota.credits.expect("应有 credits");
        assert_eq!(credits.remaining, Some(600.0));
        assert_eq!(credits.used, Some(400.0));
        assert_eq!(quota.balance, Some(600.0));

        let requests = fake.take_requests();
        assert_eq!(requests[0].url, "https://www.codebuddy.cn/billing/meter/get-user-resource-summary");
        assert!(requests[0].headers.iter().any(|(k, v)| k == "X-User-Id" && v == "u-9"));
    }

    #[test]
    fn quota_enterprise_usage() {
        let mut root = fixture_root();
        root["account"]["enterpriseId"] = json!("ent-9");
        let envelope = json!({ "raw": root });
        let fake = FakeTransport::new(vec![Ok(HttpResponse::ok(json!({
            "code": 0,
            "data": { "limit_num": 1000.0, "used_num": 250.0 }
        })))]);
        let quota = quota_refresh(&fake, &envelope).unwrap();
        let credits = quota.credits.expect("应有 credits");
        assert_eq!(credits.used, Some(250.0));
        assert_eq!(credits.remaining, Some(750.0));
        let requests = fake.take_requests();
        assert_eq!(requests[0].url, "https://www.codebuddy.cn/v2/billing/meter/get-enterprise-user-usage");
        assert!(requests[0].headers.iter().any(|(k, v)| k == "X-Enterprise-Id" && v == "ent-9"));
    }

    #[test]
    fn quota_rejected_when_code_nonzero() {
        let envelope = json!({ "raw": fixture_root() });
        let fake = FakeTransport::new(vec![Ok(HttpResponse::ok(json!({
            "code": 1001, "msg": "无权限"
        })))]);
        let err = quota_refresh(&fake, &envelope).unwrap_err();
        assert!(err.contains("无权限"));
    }

    #[test]
    fn quota_unauthorized_is_err() {
        let envelope = json!({ "raw": fixture_root() });
        let fake = FakeTransport::new(vec![Ok(HttpResponse {
            status: 401,
            body: json!({}),
            ..Default::default()
        })]);
        let err = quota_refresh(&fake, &envelope).unwrap_err();
        assert!(err.contains("已失效"));
    }

    #[test]
    fn quota_rejects_unwhitelisted_domain() {
        let mut root = fixture_root();
        root["auth"]["domain"] = json!("evil.example.com");
        let envelope = json!({ "raw": root });
        let fake = FakeTransport::new(vec![]);
        let err = quota_refresh(&fake, &envelope).unwrap_err();
        assert!(err.contains("白名单"));
    }
}
