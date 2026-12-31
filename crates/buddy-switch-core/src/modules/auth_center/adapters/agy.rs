//! agy（Antigravity / Gemini CLI）授权来源 adapter：本机钥匙串收录 / 写回 + Google 额度。
//!
//! 只读参考：`D:\_refs\cc-switch\src-tauri\src\services\agy_account\{keychain.rs,mod.rs}`、
//! `D:\_refs\cc-switch\src-tauri\src\services\subscription.rs`（agy 额度块）。
//!
//! - 收录：Windows 凭据管理器里读出整条凭据 JSON（裸 JSON UTF-8 字节），解出 access /
//!   refresh token、邮箱与过期时间；整条密封进账本信封，不进网关。
//! - 写回：把信封里的完整凭据 JSON 整条覆盖写回当前槽位。
//! - 额度：access token 未过期直接查 `loadCodeAssist` → `retrieveUserQuota`；过期先用
//!   refresh token 和运行时配置的 OAuth 客户端刷新。所有 HTTP 经注入的
//!   [`HttpTransport`] 发出，单测用 `FakeTransport`，不联网、不碰真实钥匙串。

use serde_json::Value;

use super::super::http::{HttpRequest, HttpTransport};
use super::{decode_jwt_payload, now_ms, str_field};
use crate::modules::auth_center::native;
use crate::modules::upstream_accounts::{
    AccountIdentity, AccountQuotaCache, AccountQuotaCredits, AccountQuotaWindow,
};

/// Windows Credential Manager 目标名（传统槽位 `service=gemini` / `account=antigravity`）。
///
/// 参考实现里还有 Unified Google Session 槽位 `gemini:antigravity-unified`，由
/// `~/.gemini/antigravity-unified-session` 标记文件与凭据内 `unified` 字段路由。本
/// adapter 不读那个标记文件，默认写回传统槽位；凭据 JSON 原样保留 `unified` 字段，
/// 切号时不丢槽位选择。
pub const KEYCHAIN_TARGET: &str = "gemini:antigravity";

// 只在需要刷新时读取匹配原授权的客户端配置，凭据不随应用分发。
const CLIENT_ID_ENV: &str = "BUDDY_SWITCH_AGY_OAUTH_CLIENT_ID";
const CLIENT_SECRET_ENV: &str = "BUDDY_SWITCH_AGY_OAUTH_CLIENT_SECRET";

const OAUTH_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const LOAD_CODE_ASSIST_URL: &str = "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist";
const RETRIEVE_USER_QUOTA_URL: &str = "https://cloudcode-pa.googleapis.com/v1internal:retrieveUserQuota";

/// 刷新令牌的余量阈值（毫秒）：剩余不足这么久就先刷新，避免边查边过期。
const EXPIRY_MARGIN_MS: i64 = 60_000;

// ─────────────────────────── 收录（钥匙串 → NativeAccount） ───────────────────────────

/// 钥匙串读取注入点类型（抽别名只为降低签名复杂度，语义与内联写法一致）。
type KeychainRead<'a> = &'a dyn Fn(&str) -> Result<Option<Vec<u8>>, String>;
/// 钥匙串写入注入点类型。
type KeychainWrite<'a> = &'a dyn Fn(&str, &[u8]) -> Result<(), String>;

/// 钥匙串读取注入点：`read(target)` 返回条目字节，`Ok(None)` 表示无条目。
pub fn collect_native_with(
    read: KeychainRead<'_>,
) -> Result<Option<super::NativeAccount>, String> {
    let Some(bytes) = read(KEYCHAIN_TARGET)? else {
        return Ok(None);
    };
    let text = String::from_utf8(bytes)
        .map_err(|e| format!("agy 钥匙串内容不是 UTF-8: {e}"))?;
    let credential: Value = serde_json::from_str(text.trim())
        .map_err(|e| format!("agy 钥匙串内容不是 JSON: {e}"))?;
    build_native(&credential)
}

/// 生产路径：读真实 Windows 凭据管理器。
pub fn collect_native() -> Result<Option<super::NativeAccount>, String> {
    collect_native_with(&native::wincred_read)
}

/// 把整条凭据 JSON 构造成可落账账号。access_token 缺失时视为认不出的登录，返回 `Ok(None)`。
fn build_native(credential: &Value) -> Result<Option<super::NativeAccount>, String> {
    let token = credential.get("token").cloned().unwrap_or(Value::Null);
    let Some(access_token) = str_field(&token, "access_token") else {
        return Ok(None);
    };
    let refresh_token = str_field(&token, "refresh_token");

    // 邮箱优先解 id_token 的 JWT claim；agy 1.5 起不带 id_token，回落 id_token_email。
    let email = str_field(credential, "id_token_email")
        .or_else(|| {
            str_field(credential, "id_token")
                .as_deref()
                .and_then(decode_jwt_payload)
                .and_then(|claims| str_field(&claims, "email"))
        });

    let name = email
        .clone()
        .unwrap_or_else(|| "Antigravity 当前登录".to_string());
    let expires_at = parse_expiry(&token);

    Ok(Some(super::NativeAccount {
        name,
        identity: AccountIdentity {
            login: email,
            plan: None,
            org: None,
            edition: None,
        },
        credential: access_token,
        refresh_credential: refresh_token,
        envelope: serde_json::json!({
            "kind": "agy-keychain",
            "credential": credential,
        }),
        expires_at,
        native_slot: Some("keychain"),
        in_use: true,
        credential_kind: "oauth",
        secret_kind: "agy-keychain",
    }))
}

/// 解析 `token.expiry`：参考里它可能是 RFC3339 字符串，也可能是秒 / 毫秒时间戳；
/// 两者都认。兜底用 `expiresIn`（秒）从当前时刻推算。
fn parse_expiry(token: &Value) -> Option<i64> {
    match token.get("expiry") {
        Some(Value::String(text)) => {
            chrono::DateTime::parse_from_rfc3339(text.trim())
                .ok()
                .map(|dt| dt.timestamp_millis())
        }
        Some(Value::Number(number)) => {
            let v = number.as_f64()?;
            Some(if v >= 1e12 { v as i64 } else { (v * 1000.0) as i64 })
        }
        _ => None,
    }
    .or_else(|| {
        let expires_in = str_field(token, "expiresIn")
            .and_then(|s| s.trim().parse::<i64>().ok())
            .or_else(|| token.get("expires_in").and_then(Value::as_i64))?;
        Some(now_ms() + expires_in * 1000)
    })
}

// ─────────────────────────── 写回（NativeAccount → 钥匙串） ───────────────────────────

/// 钥匙串写入注入点：`write(target, bytes)` 整条覆盖。
pub fn switch_native_with(
    _account_id: &str,
    envelope: &Value,
    write: KeychainWrite<'_>,
) -> Result<super::SwitchOutcome, String> {
    let credential = envelope
        .get("credential")
        .ok_or_else(|| "agy 切换信封缺少 credential".to_string())?;
    let bytes = serde_json::to_vec(credential)
        .map_err(|e| format!("agy 凭据序列化失败: {e}"))?;
    write(KEYCHAIN_TARGET, &bytes)?;
    Ok(super::SwitchOutcome {
        requires_restart: false,
    })
}

/// 生产路径：写回真实 Windows 凭据管理器。
pub fn switch_native(
    _account_id: &str,
    envelope: &Value,
) -> Result<super::SwitchOutcome, String> {
    switch_native_with(_account_id, envelope, &native::wincred_write)
}

// ─────────────────────────── 额度查询 ───────────────────────────

/// 从信封凭据查 Google 额度。信封 `credential` 为收录时整条保存的凭据 JSON。
pub fn quota_refresh(
    transport: &dyn HttpTransport,
    envelope: &Value,
) -> Result<AccountQuotaCache, String> {
    quota_refresh_with(transport, envelope, native::env_nonempty)
}

fn quota_refresh_with(
    transport: &dyn HttpTransport,
    envelope: &Value,
    env_nonempty: impl Fn(&str) -> Option<String>,
) -> Result<AccountQuotaCache, String> {
    let credential = envelope
        .get("credential")
        .ok_or_else(|| "agy 额度信封缺少 credential".to_string())?;
    let token = credential.get("token").cloned().unwrap_or(Value::Null);
    let mut access_token = str_field(&token, "access_token")
        .ok_or_else(|| "agy 凭据缺少 access_token".to_string())?;
    let refresh_token = str_field(&token, "refresh_token");
    let expires_at = parse_expiry(&token);

    let now = now_ms();
    let token_expired = expires_at.map(|at| at <= now + EXPIRY_MARGIN_MS).unwrap_or(true);
    if token_expired {
        let refresh_token = refresh_token
            .ok_or_else(|| "agy access token 已过期，且缺少 refresh_token，无法刷新".to_string())?;
        access_token = refresh_oauth_token(transport, &refresh_token, env_nonempty)?;
    }

    // Step 1: loadCodeAssist 取 cloudaicompanionProject + 当前档位。
    let load_body = serde_json::json!({
        "metadata": {
            "ideType": "GEMINI_CLI",
            "pluginType": "GEMINI",
        }
    });
    let load_req = HttpRequest::post_json(LOAD_CODE_ASSIST_URL.to_string(), load_body)
        .bearer(&access_token);
    let load_resp = transport
        .send(&load_req)
        .map_err(|e| format!("agy loadCodeAssist 请求失败: {e}"))?;
    if !load_resp.is_success() {
        return Err(format!("agy loadCodeAssist 失败: HTTP {}", load_resp.status));
    }
    let load_body_json = load_resp.body;
    let project = load_body_json
        .get("cloudaicompanionProject")
        .and_then(extract_project)
        .ok_or_else(|| "agy loadCodeAssist 响应缺少 cloudaicompanionProject".to_string())?;
    let plan = extract_plan(&load_body_json);

    // Step 2: retrieveUserQuota 取按模型分桶的配额。
    let quota_req = HttpRequest::post_json(
        RETRIEVE_USER_QUOTA_URL.to_string(),
        serde_json::json!({ "project": project }),
    )
    .bearer(&access_token);
    let quota_resp = transport
        .send(&quota_req)
        .map_err(|e| format!("agy retrieveUserQuota 请求失败: {e}"))?;
    if !quota_resp.is_success() {
        return Err(format!("agy retrieveUserQuota 失败: HTTP {}", quota_resp.status));
    }

    let windows = parse_buckets(quota_resp.body.get("buckets"));
    let credits = if windows.is_empty() {
        None
    } else {
        Some(AccountQuotaCredits::default())
    };

    Ok(AccountQuotaCache {
        plan,
        windows,
        credits,
        balance: None,
        fetched_at: Some(now_ms()),
        source: Some("agy".to_string()),
        last_error: None,
    })
}

/// 用 refresh_token 换发新的 access_token（Google OAuth refresh_token 流程）。
fn refresh_oauth_token(
    transport: &dyn HttpTransport,
    refresh_token: &str,
    env_nonempty: impl Fn(&str) -> Option<String>,
) -> Result<String, String> {
    let required = |name: &str| {
        env_nonempty(name).ok_or_else(|| {
            format!("agy 额度刷新缺少 {name}，请配置匹配的 OAuth 客户端，或在官方客户端重新登录后重新收录")
        })
    };
    let form = vec![
        ("client_id".to_string(), required(CLIENT_ID_ENV)?),
        ("client_secret".to_string(), required(CLIENT_SECRET_ENV)?),
        ("refresh_token".to_string(), refresh_token.to_string()),
        ("grant_type".to_string(), "refresh_token".to_string()),
    ];
    let req = HttpRequest::post_form(OAUTH_TOKEN_URL.to_string(), form);
    let resp = transport
        .send(&req)
        .map_err(|_| "agy token 刷新请求失败".to_string())?;
    if !resp.is_success() {
        return Err(format!("agy token 刷新失败: HTTP {}", resp.status));
    }
    str_field(&resp.body, "access_token")
        .ok_or_else(|| "agy token 刷新响应缺少 access_token".to_string())
}

/// `cloudaicompanionProject` 可能是字符串，也可能是带 `id` / `projectId` 的对象。
fn extract_project(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Object(obj) => obj
            .get("id")
            .or_else(|| obj.get("projectId"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string),
        _ => None,
    }
}

/// 当前档位名：`currentTier` 可能是字符串，也可能是带 `name` / `title` 的对象。
fn extract_plan(load_body: &Value) -> Option<String> {
    match load_body.get("currentTier") {
        Some(Value::String(s)) => (!s.trim().is_empty()).then(|| s.trim().to_string()),
        Some(Value::Object(obj)) => obj
            .get("name")
            .or_else(|| obj.get("title"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string),
        _ => None,
    }
}

/// 把 buckets 归一为额度窗口：`used = 100 - remainingFraction*100`，上限 100，
/// 重置时间解析 `resetTime` RFC3339 → 毫秒。
fn parse_buckets(buckets: Option<&Value>) -> Vec<AccountQuotaWindow> {
    let Some(array) = buckets.and_then(Value::as_array) else {
        return Vec::new();
    };
    array
        .iter()
        .map(|bucket| {
            let model_id = bucket
                .get("modelId")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string();
            let remaining = bucket
                .get("remainingFraction")
                .and_then(Value::as_f64)
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            let used = (1.0 - remaining) * 100.0;
            let reset_at = bucket
                .get("resetTime")
                .and_then(Value::as_str)
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s.trim()).ok())
                .map(|dt| dt.timestamp_millis());
            let category = classify_model(&model_id);
            AccountQuotaWindow {
                id: category.to_string(),
                used: Some(used),
                limit: Some(100.0),
                reset_at,
                label: Some(model_id),
            }
        })
        .collect()
}

/// 按模型 ID 归一档位（Pro / Flash / Flash Lite），认不出就原样保留。
fn classify_model(model_id: &str) -> &str {
    if model_id.contains("flash-lite") {
        "flash-lite"
    } else if model_id.contains("flash") {
        "flash"
    } else if model_id.contains("pro") {
        "pro"
    } else {
        model_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::auth_center::http::{FakeTransport, HttpResponse};
    use serde_json::json;

    fn fixture_credential(expiry: i64) -> Value {
        //  {"email":"alice@example.com","sub":"1"}
        let id_token = "hdr.eyJlbWFpbCI6ImFsaWNlQGV4YW1wbGUuY29tIiwic3ViIjoiMSJ9.sig";
        json!({
            "token": {
                "access_token": "agy-at-1",
                "token_type": "Bearer",
                "refresh_token": "agy-rt-1",
                "expiry": expiry,
                "expires_in": 3599,
            },
            "auth_method": "consumer",
            "id_token": id_token,
        })
    }

    #[test]
    fn collect_reads_keychain_fixture() {
        let credential = fixture_credential(now_ms() + 3_600_000);
        let bytes = serde_json::to_vec(&credential).unwrap();
        // NativeAccount 未实现 Debug，不能用 unwrap/expect 消费携带它的 Result。
        let account = match collect_native_with(&|_| Ok(Some(bytes.clone()))) {
            Ok(Some(account)) => account,
            _ => panic!("应有收录账号"),
        };
        assert_eq!(account.name, "alice@example.com");
        assert_eq!(account.identity.login.as_deref(), Some("alice@example.com"));
        assert_eq!(account.credential, "agy-at-1");
        assert_eq!(account.refresh_credential.as_deref(), Some("agy-rt-1"));
        assert_eq!(account.native_slot, Some("keychain"));
        assert!(account.in_use);
        assert_eq!(account.credential_kind, "oauth");
        assert_eq!(account.secret_kind, "agy-keychain");
        assert_eq!(account.envelope["credential"], credential);
        assert!(account.expires_at.is_some());
    }

    #[test]
    fn collect_missing_entry_is_none() {
        match collect_native_with(&|_| Ok(None)) {
            Ok(None) => {}
            _ => panic!("应返回 Ok(None)"),
        }
    }

    #[test]
    fn collect_read_error_propagates() {
        let Err(err) = collect_native_with(&|_| Err("keychain locked".to_string())) else {
            panic!("应返回 Err");
        };
        assert!(err.contains("keychain locked"));
    }

    #[test]
    fn collect_missing_access_token_is_none() {
        let credential = json!({ "token": { "refresh_token": "rt" } });
        let bytes = serde_json::to_vec(&credential).unwrap();
        match collect_native_with(&|_| Ok(Some(bytes.clone()))) {
            Ok(None) => {}
            _ => panic!("缺 access_token 应返回 Ok(None)"),
        }
    }

    #[test]
    fn switch_writes_full_credential_to_target() {
        let credential = fixture_credential(now_ms() + 3_600_000);
        let envelope = json!({ "kind": "agy-keychain", "credential": credential.clone() });
        let written = std::sync::Mutex::new(Vec::<(String, Vec<u8>)>::new());
        let outcome = match switch_native_with("ignored", &envelope, &|target, bytes| {
            written
                .lock()
                .unwrap()
                .push((target.to_string(), bytes.to_vec()));
            Ok(())
        }) {
            Ok(outcome) => outcome,
            _ => panic!("切换应成功"),
        };
        assert!(!outcome.requires_restart);
        let written = written.lock().unwrap();
        assert_eq!(written.len(), 1);
        assert_eq!(written[0].0, KEYCHAIN_TARGET);
        let parsed: Value = serde_json::from_slice(&written[0].1).unwrap();
        assert_eq!(parsed, credential);
    }

    #[test]
    fn quota_success_direct_when_token_fresh() {
        let credential = fixture_credential(now_ms() + 3_600_000);
        let envelope = json!({ "credential": credential });
        let fake = FakeTransport::new(vec![
            Ok(HttpResponse::ok(json!({
                "cloudaicompanionProject": { "id": "proj-1" },
                "currentTier": "Pro",
            }))),
            Ok(HttpResponse::ok(json!({
                "buckets": [
                    {
                        "modelId": "gemini-2.5-pro",
                        "remainingFraction": 0.3,
                        "resetTime": "2026-12-27T00:00:00+08:00",
                    },
                    {
                        "modelId": "gemini-2.5-flash",
                        "remainingFraction": 0.8,
                        "resetTime": "2026-12-27T00:00:00+08:00",
                    },
                ]
            }))),
        ]);
        let quota = quota_refresh_with(&fake, &envelope, |_| panic!("有效令牌不应读取客户端配置"))
            .unwrap();
        assert_eq!(quota.source.as_deref(), Some("agy"));
        assert_eq!(quota.plan.as_deref(), Some("Pro"));
        assert_eq!(quota.windows.len(), 2);
        let pro = &quota.windows[0];
        assert_eq!(pro.id, "pro");
        assert_eq!(pro.label.as_deref(), Some("gemini-2.5-pro"));
        assert_eq!(pro.used, Some(70.0));
        assert_eq!(pro.limit, Some(100.0));
        assert!(pro.reset_at.is_some());

        let requests = fake.take_requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].url, LOAD_CODE_ASSIST_URL);
        assert_eq!(requests[1].url, RETRIEVE_USER_QUOTA_URL);
    }

    #[test]
    fn quota_missing_oauth_config_stops_before_sending() {
        let envelope = json!({ "credential": fixture_credential(now_ms() + 30_000) });
        for missing in [CLIENT_ID_ENV, CLIENT_SECRET_ENV] {
            let fake = FakeTransport::new(vec![]);
            let err = quota_refresh_with(&fake, &envelope, |name| {
                (name != missing).then(|| "fixture-only".to_string())
            })
            .unwrap_err();
            assert!(err.contains(missing));
            assert!(!err.contains("fixture-only"));
            assert!(fake.take_requests().is_empty());
        }
    }

    #[test]
    fn quota_refreshes_token_when_expired_then_queries() {
        let credential = fixture_credential(now_ms() - 3_600_000);
        let envelope = json!({ "credential": credential });
        let fake = FakeTransport::new(vec![
            Ok(HttpResponse::ok(json!({ "access_token": "new-at" }))),
            Ok(HttpResponse::ok(json!({
                "cloudaicompanionProject": "proj-2",
                "currentTier": { "name": "Flash" },
            }))),
            Ok(HttpResponse::ok(json!({ "buckets": [] }))),
        ]);
        let quota = quota_refresh_with(&fake, &envelope, |name| match name {
            "BUDDY_SWITCH_AGY_OAUTH_CLIENT_ID" => Some("fixture-client".to_string()),
            "BUDDY_SWITCH_AGY_OAUTH_CLIENT_SECRET" => Some("fixture-secret".to_string()),
            _ => None,
        })
        .unwrap();
        assert_eq!(quota.plan.as_deref(), Some("Flash"));
        let requests = fake.take_requests();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[0].url, OAUTH_TOKEN_URL);
        let form = requests[0].form.as_ref().unwrap();
        for (key, value) in [
            ("client_id", "fixture-client"),
            ("client_secret", "fixture-secret"),
            ("grant_type", "refresh_token"),
            ("refresh_token", "agy-rt-1"),
        ] {
            assert!(form.iter().any(|(k, v)| k == key && v == value));
        }
        assert!(requests[1]
            .headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer new-at"));
    }

    #[test]
    fn quota_load_failure_is_err() {
        let credential = fixture_credential(now_ms() + 3_600_000);
        let envelope = json!({ "credential": credential });
        let fake = FakeTransport::new(vec![Ok(HttpResponse {
            status: 401,
            body: json!({ "error": "unauthorized" }),
            ..Default::default()
        })]);
        let err = quota_refresh(&fake, &envelope).unwrap_err();
        assert!(err.contains("loadCodeAssist") && err.contains("401"));
    }

    #[test]
    fn quota_missing_project_is_err() {
        let credential = fixture_credential(now_ms() + 3_600_000);
        let envelope = json!({ "credential": credential });
        let fake = FakeTransport::new(vec![Ok(HttpResponse::ok(json!({ "currentTier": "Pro" })))]);
        let err = quota_refresh(&fake, &envelope).unwrap_err();
        assert!(err.contains("cloudaicompanionProject"));
    }

    /// 真机 Windows 凭据管理器往返：把 agy 的写入 / 读取注入点改道到**唯一测试 target**
    /// （**不碰真实 `gemini:antigravity` 槽位**），验证整条凭据 JSON 经系统钥匙串
    /// 写回 → 收录后字段无损还原。
    #[cfg(windows)]
    #[test]
    #[ignore = "真实 WinCred 往返，仅在一次性 Windows 测试用户中显式执行"]
    fn real_windows_keychain_roundtrip_redirected_to_unique_target() {
        use crate::modules::auth_center::native;

        let target = format!("buddy-switch:test:agy:{}", uuid::Uuid::new_v4());
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = native::wincred_delete(&self.0);
            }
        }
        let _cleanup = Cleanup(target.clone());

        let credential = fixture_credential(now_ms() + 3_600_000);
        let envelope = json!({ "kind": "agy-keychain", "credential": credential.clone() });
        // 写入闭包忽略传入的真实 target 名，改写到唯一测试 target。
        switch_native_with("ignored", &envelope, &|_target, bytes| {
            native::wincred_write(&target, bytes)
        })
        .expect("写回真机钥匙串（唯一测试 target）");

        let collected = match collect_native_with(&|_target| native::wincred_read(&target)) {
            Ok(Some(account)) => account,
            _ => panic!("应从真机钥匙串收录回账号"),
        };
        assert_eq!(collected.name, "alice@example.com");
        assert_eq!(collected.credential, "agy-at-1");
        assert_eq!(collected.refresh_credential.as_deref(), Some("agy-rt-1"));
        assert_eq!(collected.envelope["credential"], credential);
        assert_eq!(collected.credential_kind, "oauth");

        native::wincred_delete(&target).expect("清理测试凭据");
        assert!(native::wincred_read(&target).expect("读空").is_none());
    }
}
