//! Claude（Anthropic / Claude Code）快照 adapter：本机登录态收录、原生槽切换、终端入口、额度解析。
//!
//! 路径与键名对齐只读参考 `D:\_refs\cc-switch\src-tauri\src\services\claude_account\...`：
//! - 凭据：`<config_dir>/.credentials.json`（顶层 `claudeAiOauth` + 一组账号键）；
//! - 资料：`<home>/.claude.json` 顶层 `oauthAccount`；
//! - 账号键 / 账号缓存键清单见 [`ACCOUNT_KEYS`] / [`ACCOUNT_CACHE_KEYS`]（reference 2.1.309 复核）。
//!
//! 纪律：收录 / 切换都不联网、不刷新令牌；出站 HTTP 仅在 [`quota_refresh`] 经注入的
//! [`HttpTransport`] 发出，便于 `FakeTransport` 离线单测。

use serde_json::{Map, Value};
use std::path::PathBuf;

use super::{f64_field, now_ms, str_field, NativeAccount, SwitchOutcome};
use crate::modules::auth_center::http::{HttpRequest, HttpTransport};
use crate::modules::auth_center::native::{self, TerminalLaunch};
use crate::modules::upstream_accounts::{
    AccountIdentity, AccountQuotaCache, AccountQuotaCredits, AccountQuotaWindow,
};

/// 额度端点（reference `subscription.rs::query_claude_quota`）。
pub const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const USAGE_BETA: &str = "oauth-2025-04-20";

/// 跟账号走的凭据键：切换时整组搬走，其余键（`mcpOAuth`、`pluginSecrets` 等）留在槽位里。
/// 与 Claude Code `/login` 删除的键一致（reference `ACCOUNT_KEYS`）。
const ACCOUNT_KEYS: &[&str] = &[
    "claudeAiOauth",
    "organizationUuid",
    "trustedDeviceToken",
    "enterpriseGateway",
    "designOauth",
    "trustedDeviceEnrolledAfterRefusalAtMs",
    "cloudSessionsOauth",
];

/// 跟账号走的 `.claude.json` 缓存键：换号后由 Claude Code 重新拉取（reference
/// `ACCOUNT_CACHE_KEYS`，与 Claude Code 登出时清理的一致）。
const ACCOUNT_CACHE_KEYS: &[&str] = &[
    "additionalModelOptionsCache",
    "additionalModelOptionsAnsweredAt",
    "additionalModelCostsCache",
    "modelAccessCache",
    "orgModelDefaultCache",
    "cachedArtifactRoster",
    "artifactRosterDenied",
    "lastSeenOrgDefaultUpdatedAt",
    "clientDataCache",
    "clientDataCacheSlots",
    "autoCompactWindowsCache",
    "cachedUsageUtilization",
    "metricsStatusCache",
    "metricsStatusCacheByPrincipal",
    "githubWebConnectionStatusCache",
    "unusedLimitResetStatusCache",
    "startupPrefetchedAt",
    "cachedExtraUsageDisabledReason",
    "penguinModeOrgEnabled",
];

/// 默认 Claude 配置目录：`CLAUDE_CONFIG_DIR`（trim 非空）优先，否则 `~/.claude`。
pub fn config_dir() -> PathBuf {
    match native::env_nonempty("CLAUDE_CONFIG_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => crate::modules::config::home_dir().join(".claude"),
    }
}

/// `.claude.json` 资料文件路径（`~/.claude.json`，与配置目录相互独立）。
fn profile_path() -> PathBuf {
    crate::modules::config::home_dir().join(".claude.json")
}

/// 切换禁用判定本体（纯函数，便于单测）。
///
/// - `wsl`：登录态位于 WSL 内，本机 Windows 切换不生效；
/// - `custom_dir`：设了自定义 `CLAUDE_CONFIG_DIR`，默认槽位不在 `~/.claude`。
pub fn blocked_reason_for(wsl: bool, custom_dir: bool) -> Option<String> {
    if wsl {
        return Some("WSL 环境下不支持 Claude 原生槽切换（登录态位于 WSL 内，本机切换不生效）".to_string());
    }
    if custom_dir {
        return Some("已设置自定义 CLAUDE_CONFIG_DIR，不支持 Claude 原生槽切换（默认槽位不在 ~/.claude）".to_string());
    }
    None
}

/// 读环境变量得出当前是否禁用原生槽切换。
pub fn blocked_reason() -> Option<String> {
    let wsl = native::env_nonempty("WSL_DISTRO_NAME").is_some();
    let custom_dir = native::env_nonempty("CLAUDE_CONFIG_DIR").is_some();
    blocked_reason_for(wsl, custom_dir)
}

/// 时间戳归一到毫秒：参考实现按「< 100_000_000_000 视为秒级」换算。
fn normalize_ms(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    let at = match value {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64))?,
        Value::String(text) => text.trim().parse::<i64>().ok()?,
        _ => return None,
    };
    Some(if at < 100_000_000_000 { at * 1000 } else { at })
}

/// RFC 3339 时间串 → Unix 毫秒；解析失败返回 `None`（不拖垮整份额度解析）。
fn parse_rfc3339_ms(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|date| date.timestamp_millis())
}

// ─────────────────────────── 收录当前登录 ───────────────────────────

/// 读本机当前 Claude 登录态，封成快照账本行所需的 [`NativeAccount`]。
///
/// - 凭据文件不存在 / `claudeAiOauth.accessToken` 为空 → `Ok(None)`；
/// - 文件存在但 JSON 解析失败 → `Err`。
pub fn collect_native() -> Result<Option<NativeAccount>, String> {
    let credentials_path = config_dir().join(".credentials.json");
    let credentials = match native::read_json(&credentials_path)? {
        Some(doc) => doc,
        None => return Ok(None),
    };
    let oauth = credentials
        .get("claudeAiOauth")
        .cloned()
        .unwrap_or(Value::Null);
    let access_token = str_field(&oauth, "accessToken").unwrap_or_default();
    if access_token.is_empty() {
        return Ok(None);
    }

    let profile = match native::read_json(&profile_path())? {
        Some(doc) => doc.get("oauthAccount").cloned().unwrap_or(Value::Null),
        None => Value::Null,
    };

    let email = str_field(&profile, "emailAddress");
    let account_uuid = str_field(&profile, "accountUuid");
    let org_uuid = str_field(&profile, "organizationUuid")
        .or_else(|| str_field(&credentials, "organizationUuid"));
    let plan = str_field(&oauth, "subscriptionType");

    let account_key = format!(
        "{}:{}",
        account_uuid.as_deref().unwrap_or(""),
        org_uuid.as_deref().unwrap_or("")
    );
    let name = email
        .clone()
        .or_else(|| account_uuid.clone())
        .unwrap_or_else(|| "Claude 当前登录".to_string());

    let expires_at = normalize_ms(oauth.get("refreshTokenExpiresAt"))
        .or_else(|| normalize_ms(oauth.get("expiresAt")));

    let envelope = serde_json::json!({
        "kind": "claude-snapshot",
        "credentials": credentials,
        "profile": profile,
        "accountKey": account_key,
    });

    Ok(Some(NativeAccount {
        name,
        identity: AccountIdentity {
            login: email,
            plan,
            org: org_uuid,
            edition: None,
        },
        credential: access_token,
        refresh_credential: str_field(&oauth, "refreshToken"),
        envelope,
        expires_at,
        native_slot: Some("file-set"),
        in_use: true,
        credential_kind: "snapshot",
        secret_kind: "claude-snapshot",
    }))
}

// ─────────────────────────── 切换原生槽 ───────────────────────────

/// 把快照写回默认槽位：合并凭据账号键 + 替换资料 `oauthAccount`，保留其它本机设置。
///
/// WSL / 自定义 `CLAUDE_CONFIG_DIR` 下直接 `Err`（不碰默认槽）。
pub fn switch_native(account_id: &str, envelope: &Value) -> Result<SwitchOutcome, String> {
    if let Some(reason) = blocked_reason() {
        return Err(reason);
    }
    let _ = account_id;

    // ① 凭据：既有文件的非账号键保留，账号键整组替换为快照里的值。
    let new_credentials = envelope.get("credentials").cloned().unwrap_or(Value::Null);
    let base = match native::read_json(&config_dir().join(".credentials.json"))? {
        Some(doc) if doc.is_object() => doc,
        _ => serde_json::json!({}),
    };
    let mut merged = Map::new();
    if let Some(base_map) = base.as_object() {
        for (key, value) in base_map {
            if !ACCOUNT_KEYS.contains(&key.as_str()) {
                merged.insert(key.clone(), value.clone());
            }
        }
    }
    if let Some(new_map) = new_credentials.as_object() {
        for key in ACCOUNT_KEYS {
            if let Some(value) = new_map.get(*key) {
                merged.insert((*key).to_string(), value.clone());
            }
        }
    }
    let merged_value = Value::Object(merged);
    native::write_file(
        &config_dir().join(".credentials.json"),
        &serde_json::to_vec(&merged_value).map_err(|e| format!("序列化凭据失败: {e}"))?,
    )?;

    // ② 资料：替换 `oauthAccount`，清掉跟账号走的缓存键，其余用户设置保留。
    let profile = envelope.get("profile").cloned().unwrap_or(Value::Null);
    if !profile.is_null() {
        let mut doc = match native::read_json(&profile_path())? {
            Some(doc) if doc.is_object() => doc,
            _ => serde_json::json!({}),
        };
        if let Some(map) = doc.as_object_mut() {
            map.insert("oauthAccount".to_string(), profile);
            for key in ACCOUNT_CACHE_KEYS {
                map.remove(*key);
            }
        }
        native::write_file(
            &profile_path(),
            &serde_json::to_vec(&doc).map_err(|e| format!("序列化资料失败: {e}"))?,
        )?;
    }

    Ok(SwitchOutcome { requires_restart: true })
}

// ─────────────────────────── 终端入口 ───────────────────────────

/// 为该账号准备独立 `CLAUDE_CONFIG_DIR` 目录（只放 `.credentials.json` 与 `.claude.json`），
/// 返回交给终端启动器的 [`TerminalLaunch`]。
pub fn terminal_launch(account_id: &str, envelope: &Value) -> Result<TerminalLaunch, String> {
    // 账号键形如 `acc-1:org-1`，含 Windows 目录名非法字符 `:`；统一清洗为安全目录名。
    let safe_id: String = account_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let safe_id = if safe_id.trim_matches('_').is_empty() {
        "account".to_string()
    } else {
        safe_id
    };
    let dir = crate::modules::config::store_dir()
        .join("auth_center")
        .join("claude")
        .join(safe_id);

    let credentials = envelope.get("credentials").cloned().unwrap_or_else(|| serde_json::json!({}));
    native::write_file(
        &dir.join(".credentials.json"),
        &serde_json::to_vec(&credentials).map_err(|e| format!("序列化凭据失败: {e}"))?,
    )?;

    let profile = envelope.get("profile").cloned().unwrap_or(Value::Null);
    let profile_doc = if profile.is_null() {
        serde_json::json!({})
    } else {
        serde_json::json!({ "oauthAccount": profile })
    };
    native::write_file(
        &dir.join(".claude.json"),
        &serde_json::to_vec(&profile_doc).map_err(|e| format!("序列化资料失败: {e}"))?,
    )?;

    let dir_str = dir.to_string_lossy().into_owned();
    Ok(TerminalLaunch {
        program: "claude".into(),
        args: Vec::new(),
        env: vec![("CLAUDE_CONFIG_DIR".into(), dir_str.clone())],
        display: format!("CLAUDE_CONFIG_DIR={} claude", dir_str),
    })
}

// ─────────────────────────── 额度刷新 ───────────────────────────

/// 查询 Claude 账号额度：从快照信封取访问令牌，走注入 transport 调 `/api/oauth/usage`。
///
/// - 访问令牌为空 → `Err`；
/// - 非 2xx → `Err`（含状态码）；
/// - 响应无法解析出任何窗口 → `Err`。
pub fn quota_refresh(
    transport: &dyn HttpTransport,
    envelope: &Value,
) -> Result<AccountQuotaCache, String> {
    let oauth = envelope
        .get("credentials")
        .and_then(|credentials| credentials.get("claudeAiOauth"))
        .cloned()
        .unwrap_or(Value::Null);
    let access_token = str_field(&oauth, "accessToken").unwrap_or_default();
    if access_token.is_empty() {
        return Err("缺少 Claude 访问令牌（accessToken 为空）".to_string());
    }
    let plan = str_field(&oauth, "subscriptionType");

    let request = HttpRequest::get(USAGE_URL)
        .bearer(&access_token)
        .with_header("anthropic-beta", USAGE_BETA)
        .with_header("accept", "application/json");

    let response = transport.send(&request)?;
    if !response.is_success() {
        return Err(format!("Claude 额度查询失败（HTTP {}）", response.status));
    }
    let body = &response.body;

    let mut windows = Vec::new();
    for (key, id) in [("five_hour", "5h"), ("seven_day", "7d")] {
        let Some(window) = body.get(key).filter(|value| value.is_object()) else {
            continue;
        };
        let reset_at = window
            .get("resets_at")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339_ms);
        windows.push(AccountQuotaWindow {
            id: id.to_string(),
            used: f64_field(window, "utilization"),
            limit: Some(100.0),
            reset_at,
            label: None,
        });
    }
    if windows.is_empty() {
        return Err("Claude 额度响应无法解析（缺少 five_hour / seven_day 窗口）".to_string());
    }

    let credits = body
        .get("extra_usage")
        .filter(|value| value.is_object())
        .map(|extra| {
            let balance = f64_field(extra, "monthly_limit");
            let used = f64_field(extra, "used_credits");
            let remaining = match (balance, used) {
                (Some(limit), Some(used)) => Some(limit - used),
                _ => None,
            };
            AccountQuotaCredits {
                balance,
                used,
                remaining,
                unlimited: extra.get("is_enabled").and_then(Value::as_bool) != Some(true),
                reset_credits: None,
            }
        });

    Ok(AccountQuotaCache {
        plan,
        windows,
        credits,
        balance: None,
        fetched_at: Some(now_ms()),
        source: Some("claude".to_string()),
        last_error: None,
    })
}

// ─────────────────────────── 单测（离线 fixture） ───────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::auth_center::http::{FakeTransport, HttpResponse};
    use crate::modules::config::HomeOverrideGuard;
    use serde_json::json;

    /// 本模块测试都读写进程级 home / 环境变量，必须与其它 adapter 测试串行。
    fn lock() -> std::sync::MutexGuard<'static, ()> {
        super::super::env_test_lock()
    }

    fn credentials_fixture() -> Value {
        json!({
            "claudeAiOauth": {
                "accessToken": "at-claude-1",
                "refreshToken": "rt-claude-1",
                "expiresAt": 1700003600,
                "refreshTokenExpiresAt": 1700090000,
                "subscriptionType": "pro",
                "scopes": ["openid", "profile"]
            },
            "organizationUuid": "org-1",
            "trustedDeviceToken": "td-1"
        })
    }

    fn profile_fixture() -> Value {
        json!({
            "oauthAccount": {
                "emailAddress": "me@example.com",
                "accountUuid": "acc-1",
                "organizationUuid": "org-1",
                "organizationName": "Acme"
            }
        })
    }

    #[test]
    fn collect_native_reads_snapshot_fixture() {
        let _g = lock();
        let dir = tempfile::tempdir().unwrap();
        let _home = HomeOverrideGuard::set(dir.path());

        std::fs::create_dir_all(config_dir()).unwrap();
        std::fs::write(
            config_dir().join(".credentials.json"),
            serde_json::to_vec(&credentials_fixture()).unwrap(),
        )
        .unwrap();
        std::fs::write(profile_path(), serde_json::to_vec(&profile_fixture()).unwrap()).unwrap();

        let account = collect_native().unwrap().expect("snapshot");
        assert_eq!(account.name, "me@example.com");
        assert_eq!(account.identity.login.as_deref(), Some("me@example.com"));
        assert_eq!(account.identity.plan.as_deref(), Some("pro"));
        assert_eq!(account.identity.org.as_deref(), Some("org-1"));
        assert_eq!(account.identity.edition, None);
        assert_eq!(account.credential, "at-claude-1");
        assert_eq!(account.refresh_credential.as_deref(), Some("rt-claude-1"));
        assert_eq!(account.expires_at, Some(1_700_090_000_000));
        assert_eq!(account.native_slot, Some("file-set"));
        assert!(account.in_use);
        assert_eq!(account.credential_kind, "snapshot");
        assert_eq!(account.secret_kind, "claude-snapshot");

        let envelope = &account.envelope;
        assert_eq!(envelope["kind"], "claude-snapshot");
        assert_eq!(envelope["credentials"], credentials_fixture());
        assert_eq!(envelope["profile"], profile_fixture()["oauthAccount"]);
        assert_eq!(envelope["accountKey"], "acc-1:org-1");
    }

    #[test]
    fn collect_native_missing_files_returns_none() {
        let _g = lock();
        let dir = tempfile::tempdir().unwrap();
        let _home = HomeOverrideGuard::set(dir.path());
        assert!(collect_native().unwrap().is_none());
    }

    #[test]
    fn collect_native_bad_json_errors() {
        let _g = lock();
        let dir = tempfile::tempdir().unwrap();
        let _home = HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(config_dir()).unwrap();
        std::fs::write(config_dir().join(".credentials.json"), "{broken").unwrap();
        assert!(collect_native().is_err());
    }

    #[test]
    fn switch_native_writes_credentials_and_profile_keeps_other_keys() {
        let _g = lock();
        let dir = tempfile::tempdir().unwrap();
        let _home = HomeOverrideGuard::set(dir.path());
        // 避免进程级环境变量影响禁用判定。
        std::env::remove_var("WSL_DISTRO_NAME");
        std::env::remove_var("CLAUDE_CONFIG_DIR");

        let old_credentials = json!({
            "mcpOAuth": { "someServer": "keep-me" },
            "claudeAiOauth": { "accessToken": "old-at", "refreshToken": "old-rt" },
            "organizationUuid": "old-org",
            "trustedDeviceToken": "old-td"
        });
        let old_profile = json!({
            "oauthAccount": { "accountUuid": "old-acc", "organizationUuid": "old-org" },
            "modelAccessCache": { "stale": true },
            "theme": "dark"
        });
        std::fs::create_dir_all(config_dir()).unwrap();
        std::fs::write(
            config_dir().join(".credentials.json"),
            serde_json::to_vec(&old_credentials).unwrap(),
        )
        .unwrap();
        std::fs::write(profile_path(), serde_json::to_vec(&old_profile).unwrap()).unwrap();

        let envelope = json!({
            "kind": "claude-snapshot",
            "credentials": credentials_fixture(),
            "profile": profile_fixture()["oauthAccount"],
            "accountKey": "acc-1:org-1"
        });
        let outcome = switch_native("acc-1:org-1", &envelope).unwrap();
        assert!(outcome.requires_restart);

        let saved_credentials: Value =
            serde_json::from_slice(&std::fs::read(config_dir().join(".credentials.json")).unwrap())
                .unwrap();
        assert_eq!(saved_credentials["mcpOAuth"], json!({ "someServer": "keep-me" }));
        assert_eq!(saved_credentials["claudeAiOauth"]["accessToken"], "at-claude-1");
        assert_eq!(saved_credentials["claudeAiOauth"]["refreshToken"], "rt-claude-1");
        assert_eq!(saved_credentials["organizationUuid"], "org-1");
        assert_eq!(saved_credentials["trustedDeviceToken"], "td-1");
        assert!(saved_credentials.get("enterpriseGateway").is_none());

        let saved_profile: Value =
            serde_json::from_slice(&std::fs::read(profile_path()).unwrap()).unwrap();
        assert_eq!(saved_profile["oauthAccount"], profile_fixture()["oauthAccount"]);
        assert!(saved_profile.get("modelAccessCache").is_none());
        assert_eq!(saved_profile["theme"], "dark");
    }

    #[test]
    fn blocked_reason_for_marks_wsl_and_custom_dir() {
        let wsl = blocked_reason_for(true, false).expect("wsl blocked");
        assert!(wsl.contains("不支持"), "msg={wsl}");
        let custom = blocked_reason_for(false, true).expect("custom dir blocked");
        assert!(custom.contains("不支持"), "msg={custom}");
        assert!(blocked_reason_for(false, false).is_none());
    }

    #[test]
    fn terminal_launch_writes_account_dir_and_env() {
        let _g = lock();
        let dir = tempfile::tempdir().unwrap();
        let _home = HomeOverrideGuard::set(dir.path());

        let envelope = json!({
            "credentials": credentials_fixture(),
            "profile": profile_fixture()["oauthAccount"]
        });
        let launch = terminal_launch("acc-1:org-1", &envelope).unwrap();
        assert_eq!(launch.program, "claude");
        assert!(launch.args.is_empty());

        let expected_dir = crate::modules::config::store_dir()
            .join("auth_center")
            .join("claude")
            .join("acc-1_org-1");
        let expected_dir_str = expected_dir.to_string_lossy().into_owned();
        assert_eq!(
            launch.env,
            vec![("CLAUDE_CONFIG_DIR".to_string(), expected_dir_str.clone())]
        );
        assert_eq!(launch.display, format!("CLAUDE_CONFIG_DIR={} claude", expected_dir_str));

        let saved_credentials: Value =
            serde_json::from_slice(&std::fs::read(expected_dir.join(".credentials.json")).unwrap())
                .unwrap();
        assert_eq!(saved_credentials, credentials_fixture());
        let saved_profile: Value =
            serde_json::from_slice(&std::fs::read(expected_dir.join(".claude.json")).unwrap())
                .unwrap();
        assert_eq!(saved_profile["oauthAccount"], profile_fixture()["oauthAccount"]);
    }

    #[test]
    fn quota_refresh_parses_windows_and_extra_usage() {
        let _g = lock();
        let envelope = json!({
            "credentials": {
                "claudeAiOauth": { "accessToken": "at-1", "subscriptionType": "pro" }
            }
        });
        let body = json!({
            "five_hour": { "utilization": 42.5, "resets_at": "2026-12-27T00:00:00+08:00" },
            "seven_day": { "utilization": 18.0, "resets_at": "2026-12-28T12:00:00+08:00" },
            "extra_usage": { "is_enabled": true, "monthly_limit": 100.0, "used_credits": 30.0 }
        });
        let fake = FakeTransport::new(vec![Ok(HttpResponse::ok(body))]);
        let quota = quota_refresh(&fake, &envelope).unwrap();

        assert_eq!(quota.plan.as_deref(), Some("pro"));
        assert_eq!(quota.source.as_deref(), Some("claude"));
        assert!(quota.fetched_at.is_some());
        assert!(quota.last_error.is_none());
        assert_eq!(quota.windows.len(), 2);
        assert_eq!(quota.windows[0].id, "5h");
        assert_eq!(quota.windows[0].used, Some(42.5));
        assert_eq!(quota.windows[0].limit, Some(100.0));
        assert!(quota.windows[0].reset_at.is_some());
        assert_eq!(quota.windows[1].id, "7d");
        assert_eq!(quota.windows[1].used, Some(18.0));
        let credits = quota.credits.expect("extra_usage credits");
        assert_eq!(credits.balance, Some(100.0));
        assert_eq!(credits.used, Some(30.0));
        assert_eq!(credits.remaining, Some(70.0));

        let requests = fake.take_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, USAGE_URL);
        assert!(requests[0]
            .headers
            .contains(&("Authorization".to_string(), "Bearer at-1".to_string())));
        assert!(requests[0]
            .headers
            .contains(&("anthropic-beta".to_string(), USAGE_BETA.to_string())));
    }

    #[test]
    fn quota_refresh_errors_on_http_failure_bad_body_and_empty_token() {
        let _g = lock();
        let envelope = json!({ "credentials": { "claudeAiOauth": { "accessToken": "at-1" } } });

        let failing = FakeTransport::new(vec![Ok(HttpResponse {
            status: 500,
            body: json!({}),
            ..Default::default()
        })]);
        let err = quota_refresh(&failing, &envelope).unwrap_err();
        assert!(err.contains("500"), "err={err}");

        let bad = FakeTransport::new(vec![Ok(HttpResponse::ok(json!({ "foo": "bar" })))]);
        assert!(quota_refresh(&bad, &envelope).is_err());

        let empty_token = json!({ "credentials": { "claudeAiOauth": {} } });
        let fake = FakeTransport::new(vec![]);
        assert!(quota_refresh(&fake, &empty_token).is_err());
    }
}
