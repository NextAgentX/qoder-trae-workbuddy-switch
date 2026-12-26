//! Kimi Code（官方订阅）授权 adapter：设备码流 + 身份 + 原生收集/切换 + 额度解析。
//!
//! 常量与端点口径对齐只读参考 `cc-switch/src-tauri/src/services/kimi_oauth/` 与
//! `services/coding_plan.rs`：
//! - 国内站 OAuth `https://auth.kimi.com`，数据面 API 根 `https://api.kimi.com/coding/v1`
//!   （海外站 `auth.kimi.ai` / `api.kimi.ai/coding/v1`，本 adapter 只接国内站，与参考默认一致）；
//! - 设备码 `POST /api/oauth/device_authorization`，轮询 `POST /api/oauth/token`，
//!   `client_id = 17e5f671-d194-4dfb-9706-5516cb48c098`；
//! - 身份 `GET {api_base}/me`，额度 `GET {api_base}/usages`；
//! - 本机凭据落在 `$KIMI_CODE_HOME/credentials/kimi-code.json`（缺省 `~/.kimi-code/`，
//!   字段名 `access_token` / `refresh_token` / `expires_at`，与参考 `parse_credential` 一致）。
//!
//! 纪律：本模块只构造请求描述 + 解析 JSON；真正的出站 HTTP 由 `super::super::http::HttpTransport`
//! 发出。离线单测只喂 fixture JSON 与 `FakeTransport`，不读真实账号 / 真实 home。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::super::http::{HttpRequest, HttpTransport};
use super::{int_field, now_ms, str_field, DevicePoll, DeviceStart, NativeAccount, SwitchOutcome};
use crate::modules::auth_center::native::{env_nonempty, read_json, write_file};
use crate::modules::upstream_accounts::{
    AccountIdentity, AccountQuotaCache, AccountQuotaWindow,
};

/// OAuth 认证端点主机（国内站）。出处：参考 `kimi_oauth/mod.rs` `KimiRegion::endpoints`。
pub const OAUTH_HOST: &str = "https://auth.kimi.com";
/// Coding 数据面 API 根（国内站）。
pub const API_BASE: &str = "https://api.kimi.com/coding/v1";
/// 官方设备流 client_id。出处：参考 `kimi_oauth/mod.rs` 常量 `CLIENT_ID`。
pub const CLIENT_ID: &str = "17e5f671-d194-4dfb-9706-5516cb48c098";

const DEFAULT_EXPIRES_IN: u64 = 600;
const DEFAULT_INTERVAL: u64 = 5;
/// 凭据主文件名（对应参考 `oauth/kimi-code` 引用）。
const CREDENTIAL_FILE: &str = "kimi-code.json";

// ─────────────────────────── 本地路径 ───────────────────────────

/// 解析 Kimi 本机 home：显式 env 优先，否则回落当前进程 home 下的 `.kimi-code`。
/// 纯函数（env 由调用方传入），便于离线测试 env 分支而不碰全局环境变量。
fn resolve_home(env: Option<&str>) -> PathBuf {
    match env.filter(|value| !value.trim().is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => crate::modules::config::home_dir().join(".kimi-code"),
    }
}

/// 当前进程读到的 Kimi home（env `KIMI_CODE_HOME`，缺省 `~/.kimi-code`）。
pub fn home_dir() -> PathBuf {
    resolve_home(env_nonempty("KIMI_CODE_HOME").as_deref())
}

/// 凭据主文件路径。
fn credential_path(home: &Path) -> PathBuf {
    home.join("credentials").join(CREDENTIAL_FILE)
}

// ─────────────────────────── 设备码流 ───────────────────────────

/// 发起设备授权：POST `{oauth_host}/api/oauth/device_authorization`（form 仅 `client_id`）。
///
/// 参考还会带 `X-Msh-Device-Id`（来自本机 `device_id` 文件）；本函数是纯请求构造，
/// 不访问本地文件，故省略该设备标识头（出站由上层统一加身份头时可再补）。
pub fn device_start_request() -> HttpRequest {
    HttpRequest::post_form(
        format!("{OAUTH_HOST}/api/oauth/device_authorization"),
        vec![("client_id".to_string(), CLIENT_ID.to_string())],
    )
    .with_header("X-Msh-Platform", "kimi_code_cli")
}

/// 解析设备授权响应：`device_code` / `user_code` / 验证链接 / 有效期 / 轮询间隔。
pub fn parse_device_start(body: &Value) -> Result<DeviceStart, String> {
    let device_code = str_field(body, "device_code")
        .ok_or_else(|| "Kimi 设备码响应缺少 device_code".to_string())?;
    let user_code = str_field(body, "user_code")
        .ok_or_else(|| "Kimi 设备码响应缺少 user_code".to_string())?;
    let verify_url = str_field(body, "verification_uri_complete")
        .or_else(|| str_field(body, "verification_uri"))
        .ok_or_else(|| "Kimi 设备码响应缺少验证链接".to_string())?;
    let expires_in = int_field(body, "expires_in")
        .filter(|v| *v > 0)
        .map(|v| v as u64)
        .unwrap_or(DEFAULT_EXPIRES_IN);
    let interval_secs = int_field(body, "interval")
        .filter(|v| *v > 0)
        .map(|v| v as u64)
        .unwrap_or(DEFAULT_INTERVAL);
    Ok(DeviceStart {
        device_code,
        user_code,
        verify_url,
        expires_in,
        interval_secs,
    })
}

/// 轮询令牌：POST `{oauth_host}/api/oauth/token`（form：client_id / device_code / grant_type）。
pub fn device_poll_request(device_code: &str) -> HttpRequest {
    HttpRequest::post_form(
        format!("{OAUTH_HOST}/api/oauth/token"),
        vec![
            ("client_id".to_string(), CLIENT_ID.to_string()),
            ("device_code".to_string(), device_code.to_string()),
            (
                "grant_type".to_string(),
                "urn:ietf:params:oauth:grant-type:device_code".to_string(),
            ),
        ],
    )
    .with_header("X-Msh-Platform", "kimi_code_cli")
}

/// 解析轮询响应。错误码口径对齐参考 `kimi_oauth/mod.rs` `advance`：
/// `authorization_pending` 待授权；`slow_down` 放慢；`expired_token` 过期；
/// `access_denied` 用户拒绝；其余 4xx/错误码归为失败；200 且带 `access_token` 即授权成功。
pub fn parse_device_poll(status: u16, body: &Value) -> DevicePoll {
    match str_field(body, "error") {
        Some(code) => match code.as_str() {
            "authorization_pending" => DevicePoll::Pending,
            "slow_down" => DevicePoll::SlowDown(
                int_field(body, "interval")
                    .filter(|v| *v > 0)
                    .map(|v| v as u64)
                    .unwrap_or(DEFAULT_INTERVAL),
            ),
            "expired_token" => DevicePoll::Expired,
            "access_denied" => DevicePoll::Denied("用户拒绝了授权".to_string()),
            other => DevicePoll::Failed(format!("Kimi 设备码轮询失败: {other}")),
        },
        None => {
            if !(200..300).contains(&status) {
                return DevicePoll::Failed(format!("Kimi 设备码轮询失败: HTTP {status}"));
            }
            let Some(access_token) = str_field(body, "access_token") else {
                return DevicePoll::Failed("Kimi 令牌响应缺少 access_token".to_string());
            };
            let refresh_token = str_field(body, "refresh_token");
            let expires_at = int_field(body, "expires_in")
                .filter(|v| *v > 0)
                .map(|secs| now_ms() + secs * 1000);
            DevicePoll::Authorized {
                access_token,
                refresh_token,
                expires_at,
            }
        }
    }
}

// ─────────────────────────── 身份 ───────────────────────────

/// 身份请求：GET `{api_base}/me`，Bearer 令牌。
pub fn identity_request(access_token: &str) -> HttpRequest {
    HttpRequest::get(format!("{API_BASE}/me")).bearer(access_token)
}

/// 解析 `/me` 响应：昵称作 login，`user_id`（回落 `id`）作 org。
/// 字段缺失一律回退 None，不编造。
pub fn parse_identity(body: &Value) -> AccountIdentity {
    AccountIdentity {
        login: str_field(body, "nickname")
            .or_else(|| str_field(body, "email"))
            .or_else(|| str_field(body, "name")),
        plan: str_field(body, "user_level_name"),
        org: str_field(body, "user_id").or_else(|| str_field(body, "id")),
        edition: None,
    }
}

// ─────────────────────────── 落账账号 ───────────────────────────

/// 令牌集合 → 可落账的本机原生账号。
pub fn native_from_tokens(
    access_token: &str,
    refresh_token: Option<&str>,
    expires_at: Option<i64>,
    identity: AccountIdentity,
) -> NativeAccount {
    let name = identity
        .clone()
        .login
        .unwrap_or_else(|| "Kimi 当前登录".to_string());
    let envelope = json!({
        "kind": "kimi-oauth",
        "accessToken": access_token,
        "refreshToken": refresh_token,
        "expiresAt": expires_at,
    });
    NativeAccount {
        name,
        identity,
        credential: access_token.to_string(),
        refresh_credential: refresh_token.map(str::to_string),
        envelope,
        expires_at,
        native_slot: Some("file-set"),
        in_use: true,
        credential_kind: "oauth",
        secret_kind: "kimi-oauth",
    }
}

// ─────────────────────────── 原生收集 / 切换 ───────────────────────────

/// 从一份凭据 JSON 取出有效的 access_token；空令牌（登出墓碑）视为未登录。
fn valid_access_token(credential: &Value) -> Option<String> {
    let access = str_field(credential, "access_token")?;
    let refresh = str_field(credential, "refresh_token");
    if refresh.is_none() && credential.get("expires_at").and_then(Value::as_i64) == Some(0) {
        return None;
    }
    Some(access)
}

/// 读本机 Kimi CLI 凭据：主文件 `credentials/kimi-code.json`；缺失则扫 `credentials/*.json`
/// 取第一份带有效 access_token 的。`Ok(None)` 表示本机未登录。离线不请求网络，identity 留空。
pub fn collect_native() -> Result<Option<NativeAccount>, String> {
    let home = home_dir();
    let primary = credential_path(&home);
    if let Some(credential) = read_json(&primary)? {
        if let Some(access) = valid_access_token(&credential) {
            return Ok(Some(native_from_collected(&home, &credential, &access)));
        }
    }

    let dir = home.join("credentials");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(None);
    };
    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        })
        .collect();
    candidates.sort();
    for path in candidates {
        let Some(credential) = read_json(&path)? else {
            continue;
        };
        if let Some(access) = valid_access_token(&credential) {
            return Ok(Some(native_from_collected(&home, &credential, &access)));
        }
    }
    Ok(None)
}

/// 把本机凭据快照封成 NativeAccount（identity 离线留空，name 用稳定标签）。
fn native_from_collected(home: &Path, credential: &Value, access: &str) -> NativeAccount {
    let refresh = str_field(credential, "refresh_token");
    let expires_at = credential.get("expires_at").and_then(Value::as_i64);
    // 参考凭据文件里没有昵称；若 fixture 自带昵称/scope 等可读字段，可在此补上 login。
    let cached_nickname = str_field(credential, "nickname");
    let identity = AccountIdentity {
        login: cached_nickname,
        plan: None,
        org: None,
        edition: None,
    };
    let _ = home;
    native_from_tokens(access, refresh.as_deref(), expires_at, identity)
}

/// 把信封里的令牌写回 Kimi CLI 凭据主文件。返回无需重启客户端。
///
/// 保留既有文件里的其它字段（`token_type` / `scope` 等），只覆盖令牌与有效期；
/// 信封字段名 `accessToken` / `refreshToken` / `expiresAt` 对应本地文件的蛇形字段。
pub fn switch_native(_account_id: &str, envelope: &Value) -> Result<SwitchOutcome, String> {
    let access = str_field(envelope, "accessToken")
        .ok_or_else(|| "Kimi 切换信封缺少 accessToken".to_string())?;
    let refresh = str_field(envelope, "refreshToken");
    let expires_at = envelope.get("expiresAt").and_then(Value::as_i64);

    let home = home_dir();
    let path = credential_path(&home);
    let mut document = read_json(&path)?.unwrap_or_else(|| json!({}));
    document["access_token"] = json!(access);
    document["refresh_token"] = json!(refresh);
    document["expires_at"] = json!(expires_at.unwrap_or(0));

    let bytes = serde_json::to_vec_pretty(&document)
        .map_err(|error| format!("序列化 Kimi 凭据失败: {error}"))?;
    write_file(&path, &bytes)?;
    Ok(SwitchOutcome {
        requires_restart: false,
    })
}

// ─────────────────────────── 额度 ───────────────────────────

/// 额度请求：GET `{api_base}/usages`，Bearer 令牌。
pub fn quota_request(access_token: &str) -> HttpRequest {
    HttpRequest::get(format!("{API_BASE}/usages")).bearer(access_token)
}

/// 解析 RFC3339 / 秒或毫秒时间戳为毫秒；无法解析返回 None。
fn parse_reset_at(value: Option<&Value>) -> Option<i64> {
    let Some(value) = value else { return None };
    if let Some(text) = value.as_str() {
        return chrono::DateTime::parse_from_rfc3339(text)
            .ok()
            .map(|dt| dt.timestamp_millis());
    }
    let n = value.as_i64()?;
    if n <= 0 {
        return None;
    }
    Some(if n < 1_000_000_000_000 { n * 1000 } else { n })
}

fn quota_number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// 解析 `/usages` 响应为额度缓存。
///
/// 兼容两种响应形态（出处：参考 `coding_plan.rs` `query_kimi_at`）：
/// - 新套餐：`usages.limit_5h` / `limit_7d` 带 `used_ratio`（0–1），used = ratio×100、limit = 100；
/// - 旧套餐：`limits[].detail` 或 `usage` 带 `limit` / `remaining` / `resetTime`。
pub fn parse_quota(body: &Value) -> AccountQuotaCache {
    let mut windows: Vec<AccountQuotaWindow> = Vec::new();

    // 新套餐：比例字段。
    if let Some(usages) = body.get("usages") {
        for (field, id, label) in [
            ("limit_5h", "five_hour", "5 小时窗口"),
            ("limit_7d", "weekly_limit", "7 天窗口"),
        ] {
            let Some(entry) = usages.get(field) else { continue };
            let Some(ratio) = entry.get("used_ratio").and_then(|v| v.as_f64()) else {
                continue;
            };
            if !ratio.is_finite() || ratio < 0.0 {
                continue;
            }
            windows.push(AccountQuotaWindow {
                id: id.to_string(),
                used: Some(ratio * 100.0),
                limit: Some(100.0),
                reset_at: parse_reset_at(entry.get("reset_time")),
                label: Some(label.to_string()),
            });
        }
    }

    // 旧套餐：`limits[].detail`。
    if let Some(limits) = body.get("limits").and_then(Value::as_array) {
        for limit_item in limits {
            let Some(detail) = limit_item.get("detail") else { continue };
            let limit = quota_number(detail.get("limit")).unwrap_or(1.0);
            let remaining = quota_number(detail.get("remaining")).unwrap_or(0.0);
            let used = (limit - remaining).max(0.0);
            windows.push(AccountQuotaWindow {
                id: "five_hour".to_string(),
                used: Some(used),
                limit: Some(limit),
                reset_at: parse_reset_at(detail.get("resetTime")),
                label: Some("5 小时窗口".to_string()),
            });
        }
    }

    // 旧套餐：`usage`（周限额）。
    if let Some(usage) = body.get("usage") {
        let limit = quota_number(usage.get("limit")).unwrap_or(1.0);
        let remaining = quota_number(usage.get("remaining")).unwrap_or(0.0);
        let used = (limit - remaining).max(0.0);
        windows.push(AccountQuotaWindow {
            id: "weekly_limit".to_string(),
            used: Some(used),
            limit: Some(limit),
            reset_at: parse_reset_at(usage.get("resetTime")),
            label: Some("7 天窗口".to_string()),
        });
    }

    AccountQuotaCache {
        plan: str_field(body, "user_level_name"),
        windows,
        credits: None,
        balance: None,
        fetched_at: Some(now_ms()),
        source: Some("kimi".to_string()),
        last_error: None,
    }
}

/// 经出站 transport 拉取额度；信封取 `accessToken`，仅 2xx 才解析，失败返回 Err。
pub fn quota_refresh(
    transport: &dyn HttpTransport,
    envelope: &Value,
) -> Result<AccountQuotaCache, String> {
    let token = str_field(envelope, "accessToken")
        .ok_or_else(|| "Kimi 额度刷新信封缺少 accessToken".to_string())?;
    let response = transport.send(&quota_request(&token))?;
    if !response.is_success() {
        return Err(format!("Kimi 额度刷新失败: HTTP {}", response.status));
    }
    Ok(parse_quota(&response.body))
}

// ─────────────────────────── 离线单测 ───────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::auth_center::http::{FakeTransport, HttpResponse};
    use serde_json::json;

    #[test]
    fn parse_device_start_fixture() {
        let start = parse_device_start(&json!({
            "device_code": "kimi-dev-1",
            "user_code": "ABCD-EFGH",
            "verification_uri_complete": "https://auth.kimi.com/verify?user_code=ABCD-EFGH",
            "expires_in": 600,
            "interval": 1
        }))
        .expect("device start");
        assert_eq!(start.device_code, "kimi-dev-1");
        assert_eq!(start.user_code, "ABCD-EFGH");
        assert_eq!(
            start.verify_url,
            "https://auth.kimi.com/verify?user_code=ABCD-EFGH"
        );
        assert_eq!(start.expires_in, 600);
        assert_eq!(start.interval_secs, 1);

        // 缺 verification_uri_complete 时回落 verification_uri。
        let fallback = parse_device_start(&json!({
            "device_code": "d2", "user_code": "X-1", "verification_uri": "https://auth.kimi.com/device"
        }))
        .expect("fallback");
        assert_eq!(fallback.verify_url, "https://auth.kimi.com/device");
        assert_eq!(fallback.expires_in, DEFAULT_EXPIRES_IN);
        assert_eq!(fallback.interval_secs, DEFAULT_INTERVAL);
    }

    #[test]
    fn device_poll_request_shape() {
        let req = device_poll_request("kimi-dev-1");
        assert_eq!(req.url, format!("{OAUTH_HOST}/api/oauth/token"));
        let form = req.form.expect("form");
        assert!(form.contains(&("client_id".to_string(), CLIENT_ID.to_string())));
        assert!(form.contains(&("device_code".to_string(), "kimi-dev-1".to_string())));
        assert!(form.contains(&(
            "grant_type".to_string(),
            "urn:ietf:params:oauth:grant-type:device_code".to_string()
        )));
    }

    #[test]
    fn parse_device_poll_covers_all_branches() {
        assert!(matches!(
            parse_device_poll(400, &json!({ "error": "authorization_pending" })),
            DevicePoll::Pending
        ));
        assert!(matches!(
            parse_device_poll(429, &json!({ "error": "slow_down", "interval": 10 })),
            DevicePoll::SlowDown(10)
        ));
        assert!(matches!(
            parse_device_poll(400, &json!({ "error": "expired_token" })),
            DevicePoll::Expired
        ));
        match parse_device_poll(403, &json!({ "error": "access_denied" })) {
            DevicePoll::Denied(message) => assert!(!message.is_empty()),
            DevicePoll::Pending | DevicePoll::SlowDown(_) | DevicePoll::Expired
            | DevicePoll::Failed(_) | DevicePoll::Authorized { .. } => {
                panic!("expected Denied")
            }
        }
        match parse_device_poll(400, &json!({ "error": "invalid_grant" })) {
            DevicePoll::Failed(message) => assert!(message.contains("invalid_grant")),
            DevicePoll::Pending | DevicePoll::SlowDown(_) | DevicePoll::Expired
            | DevicePoll::Denied(_) | DevicePoll::Authorized { .. } => {
                panic!("expected Failed")
            }
        }
        match parse_device_poll(500, &json!({ "raw": "oops" })) {
            DevicePoll::Failed(message) => assert!(message.contains("500")),
            DevicePoll::Pending | DevicePoll::SlowDown(_) | DevicePoll::Expired
            | DevicePoll::Denied(_) | DevicePoll::Authorized { .. } => {
                panic!("expected Failed")
            }
        }
        match parse_device_poll(
            200,
            &json!({
                "access_token": "kimi-at",
                "refresh_token": "kimi-rt",
                "expires_in": 3600
            }),
        ) {
            DevicePoll::Authorized {
                access_token,
                refresh_token,
                expires_at,
            } => {
                assert_eq!(access_token, "kimi-at");
                assert_eq!(refresh_token.as_deref(), Some("kimi-rt"));
                assert!(expires_at.unwrap() > now_ms());
            }
            DevicePoll::Pending | DevicePoll::SlowDown(_) | DevicePoll::Expired
            | DevicePoll::Denied(_) | DevicePoll::Failed(_) => {
                panic!("expected Authorized")
            }
        }
        // 200 但缺 access_token → Failed。
        assert!(matches!(
            parse_device_poll(200, &json!({ "refresh_token": "x" })),
            DevicePoll::Failed(_)
        ));
    }

    #[test]
    fn parse_identity_maps_nickname_and_user_id() {
        let identity = parse_identity(&json!({
            "user_id": "user-1",
            "nickname": "登月者9287",
            "user_level_name": "Allegretto"
        }));
        assert_eq!(identity.login.as_deref(), Some("登月者9287"));
        assert_eq!(identity.org.as_deref(), Some("user-1"));
        assert_eq!(identity.plan.as_deref(), Some("Allegretto"));

        let missing = parse_identity(&json!({ "id": "u-2" }));
        assert_eq!(missing.login, None);
        assert_eq!(missing.org.as_deref(), Some("u-2"));
    }

    #[test]
    fn parse_quota_new_plan_ratio_and_legacy_usage() {
        let quota = parse_quota(&json!({
            "usages": {
                "limit_5h": { "used_ratio": 0.42, "reset_time": "2030-01-01T00:00:00Z" },
                "limit_7d": { "used_ratio": 0.10 }
            }
        }));
        assert_eq!(quota.source.as_deref(), Some("kimi"));
        assert_eq!(quota.windows.len(), 2);
        let five = &quota.windows[0];
        assert_eq!(five.id, "five_hour");
        assert_eq!(five.used, Some(42.0));
        assert_eq!(five.limit, Some(100.0));
        assert!(five.reset_at.is_some());
        let weekly = &quota.windows[1];
        assert_eq!(weekly.used, Some(10.0));
        assert_eq!(weekly.limit, Some(100.0));

        // 旧套餐：usage limit/remaining/resetTime。
        let legacy = parse_quota(&json!({
            "usage": { "limit": "100", "remaining": "40", "resetTime": "2030-02-01T00:00:00Z" }
        }));
        assert_eq!(legacy.windows.len(), 1);
        assert_eq!(legacy.windows[0].used, Some(60.0));
        assert_eq!(legacy.windows[0].limit, Some(100.0));
    }

    #[test]
    fn quota_refresh_succeeds_on_fake_and_errors_on_failure() {
        let ok = FakeTransport::new(vec![Ok(HttpResponse {
            status: 200,
            body: json!({ "usages": { "limit_5h": { "used_ratio": 0.25 } } }),
            ..Default::default()
        })]);
        let quota = quota_refresh(&ok, &json!({ "accessToken": "kimi-at" })).expect("ok");
        assert_eq!(quota.windows[0].used, Some(25.0));
        let reqs = ok.take_requests();
        assert_eq!(reqs.len(), 1);
        assert!(reqs[0].url.ends_with("/usages"));

        let bad = FakeTransport::new(vec![Ok(HttpResponse {
            status: 500,
            body: json!({ "raw": "oops" }),
            ..Default::default()
        })]);
        assert!(quota_refresh(&bad, &json!({ "accessToken": "kimi-at" })).is_err());

        // 信封缺令牌 → Err（不发请求）。
        let empty = FakeTransport::new(vec![]);
        assert!(quota_refresh(&empty, &json!({})).is_err());
    }

    #[test]
    fn collect_native_returns_none_without_credential_file() {
        let _lock = super::super::env_test_lock();
        let dir = tempfile::tempdir().expect("tmp");
        let _home = crate::modules::config::HomeOverrideGuard::set(dir.path());
        assert!(collect_native().expect("collect").is_none());
    }

    #[test]
    fn collect_native_reads_fixture_credential() {
        let _lock = super::super::env_test_lock();
        let dir = tempfile::tempdir().expect("tmp");
        let _home = crate::modules::config::HomeOverrideGuard::set(dir.path());

        let credential_dir = dir.path().join(".kimi-code").join("credentials");
        std::fs::create_dir_all(&credential_dir).expect("dir");
        let credential_path = credential_dir.join(CREDENTIAL_FILE);
        std::fs::write(
            &credential_path,
            json!({
                "access_token": "kimi-native-at",
                "refresh_token": "kimi-native-rt",
                "expires_at": 4_102_444_800i64,
                "token_type": "Bearer"
            })
            .to_string(),
        )
        .expect("write fixture");

        let account = collect_native().expect("collect").expect("some");
        assert_eq!(account.credential, "kimi-native-at");
        assert_eq!(account.refresh_credential.as_deref(), Some("kimi-native-rt"));
        assert_eq!(account.secret_kind, "kimi-oauth");
        assert_eq!(account.credential_kind, "oauth");
        assert_eq!(account.native_slot, Some("file-set"));
        assert!(account.in_use);
        assert_eq!(account.expires_at, Some(4_102_444_800i64));
        assert_eq!(account.envelope["accessToken"], "kimi-native-at");

        // 登出墓碑（双空令牌）→ 未登录。
        std::fs::write(
            &credential_path,
            json!({ "access_token": "", "refresh_token": "", "expires_at": 0 }).to_string(),
        )
        .expect("write tombstone");
        assert!(collect_native().expect("collect").is_none());
    }

    #[test]
    fn switch_native_writes_back_credential_file() {
        let _lock = super::super::env_test_lock();
        let dir = tempfile::tempdir().expect("tmp");
        let _home = crate::modules::config::HomeOverrideGuard::set(dir.path());

        let credential_dir = dir.path().join(".kimi-code").join("credentials");
        std::fs::create_dir_all(&credential_dir).expect("dir");
        let credential_path = credential_dir.join(CREDENTIAL_FILE);
        std::fs::write(
            &credential_path,
            json!({ "access_token": "old", "refresh_token": "old-rt", "token_type": "Bearer" })
                .to_string(),
        )
        .expect("write fixture");

        let outcome = switch_native(
            "ignored",
            &json!({
                "kind": "kimi-oauth",
                "accessToken": "new-at",
                "refreshToken": "new-rt",
                "expiresAt": 4_102_444_800i64
            }),
        )
        .expect("switch");
        assert!(!outcome.requires_restart);

        let saved = read_json(&credential_path).expect("read").expect("saved");
        assert_eq!(saved["access_token"], "new-at");
        assert_eq!(saved["refresh_token"], "new-rt");
        assert_eq!(saved["expires_at"], 4_102_444_800i64);
        // 既有字段保留。
        assert_eq!(saved["token_type"], "Bearer");
    }
}
