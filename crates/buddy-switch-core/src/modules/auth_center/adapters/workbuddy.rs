//! WorkBuddy 授权来源 adapter：本机认证文件快照收录 / 写回 + 额度。
//!
//! 只读参考：`D:\_refs\cc-switch\src-tauri\src\services\workbuddy_account\{mod.rs,quota.rs}`。
//! 本 adapter 复用仓库既有 [`crate::modules::auth_file`] 的认证文件读写与 region 判定；
//! 额度查询走注入的 [`HttpTransport`]，单测用 `FakeTransport`，不联网、不碰真实认证文件。
//!
//! 收录顺序：CN 优先（默认槽），其次 Global；两区都没有登录态时返回 `Ok(None)`。

use serde_json::Value;

use super::super::http::{HttpRequest, HttpTransport};
use super::{now_ms, str_field};
use crate::modules::account;
use crate::modules::auth_file;
use crate::modules::region::{region_spec, Region};
use crate::modules::upstream_accounts::{
    AccountIdentity, AccountQuotaCache, AccountQuotaCredits,
};

const SUMMARY_PATH: &str = "/billing/meter/get-user-resource-summary";
const ENTERPRISE_USAGE_PATH: &str = "/v2/billing/meter/get-enterprise-user-usage";

// ─────────────────────────── 收录（认证文件 → NativeAccount） ───────────────────────────

/// 依次尝试 CN、Global 两个 region 的本机认证文件，命中即收录。
pub fn collect_native() -> Result<Option<super::NativeAccount>, String> {
    for region in [Region::Cn, Region::Global] {
        let Some(raw) = auth_file::read_auth_file_for(region) else {
            continue;
        };
        let Some(imported) = auth_file::import_from_auth_file_for(region) else {
            continue;
        };
        return Ok(Some(build_native(region, raw, imported)));
    }
    Ok(None)
}

/// 把认证文件原始根 JSON 与导入后的账号 JSON 构造成可落账快照。
fn build_native(region: Region, raw: Value, imported: Value) -> super::NativeAccount {
    let uid = str_field(&imported, "uid");
    let nickname = str_field(&imported, "nickname");
    let email = str_field(&imported, "email");
    let domain = str_field(&imported, "domain");

    let name = nickname
        .clone()
        .or_else(|| email.clone())
        .or_else(|| uid.clone())
        .unwrap_or_else(|| "WorkBuddy 当前登录".to_string());
    let login = nickname.or_else(|| email).or_else(|| uid);

    // 信封凭据（`$wbEncrypted` 对象）不取明文：主凭据允许空串，切号仍可写回。
    let credential = str_field(&imported, "access_token").unwrap_or_default();
    let refresh_credential = str_field(&imported, "refresh_token");
    let expires_at = imported
        .get("expiresAt")
        .and_then(Value::as_i64)
        .or_else(|| {
            imported
                .get("expiresAt")
                .and_then(Value::as_str)
                .and_then(|s| s.trim().parse::<i64>().ok())
        });

    super::NativeAccount {
        name,
        identity: AccountIdentity {
            login,
            plan: None,
            org: domain.clone(),
            edition: Some(region.as_str().to_string()),
        },
        credential,
        refresh_credential,
        envelope: serde_json::json!({
            "kind": "workbuddy-snapshot",
            "region": region.as_str(),
            "raw": raw,
            "imported": imported,
        }),
        expires_at,
        native_slot: Some("file-set"),
        in_use: true,
        credential_kind: "snapshot",
        secret_kind: "workbuddy-snapshot",
    }
}

// ─────────────────────────── 写回（NativeAccount → 认证文件） ───────────────────────────

/// 把信封里的 `imported` 账号写回对应 region 的认证文件（自带凭据域校验与原子写）。
pub fn switch_native(
    _account_id: &str,
    envelope: &Value,
) -> Result<super::SwitchOutcome, String> {
    let region = str_field(envelope, "region")
        .and_then(|s| Region::parse(&s))
        .ok_or_else(|| "WorkBuddy 写回失败: 信封缺少可识别的 region".to_string())?;
    let imported = envelope
        .get("imported")
        .ok_or_else(|| "WorkBuddy 写回失败: 信封缺少 imported".to_string())?;
    auth_file::write_account_to_auth_file_for(region, imported)
        .map_err(|e| format!("WorkBuddy 写回失败: {e}"))?;
    Ok(super::SwitchOutcome {
        requires_restart: true,
    })
}

// ─────────────────────────── 额度查询 ───────────────────────────

/// 从快照信封查额度：个人号查资源汇总，企业号（带 `enterpriseId`）查企业用量。
pub fn quota_refresh(
    transport: &dyn HttpTransport,
    envelope: &Value,
) -> Result<AccountQuotaCache, String> {
    let imported = envelope
        .get("imported")
        .ok_or_else(|| "WorkBuddy 额度信封缺少 imported".to_string())?;
    let region = str_field(envelope, "region")
        .and_then(|s| Region::parse(&s))
        .unwrap_or(Region::Cn);

    let access_token = str_field(imported, "access_token")
        .ok_or_else(|| "WorkBuddy 凭据为空，无法查询额度".to_string())?;
    let enterprise_id = str_field(imported, "enterpriseId");
    let is_enterprise = enterprise_id.is_some();

    let base = region_spec(region).billing_base;
    let path = if is_enterprise {
        ENTERPRISE_USAGE_PATH
    } else {
        SUMMARY_PATH
    };
    let url = format!("{base}{path}");

    let mut headers = account::build_auth_headers(imported);
    headers.insert("X-Product".to_string(), "SaaS".to_string());
    headers.insert("Accept".to_string(), "application/json".to_string());
    headers.insert("X-Client-Platform".to_string(), "web".to_string());
    headers.insert("Origin".to_string(), base.to_string());
    headers.insert(
        "Referer".to_string(),
        format!("{base}/profile/plans-usage"),
    );

    let mut req = HttpRequest::post_json(url, serde_json::json!({}));
    req.headers = headers
        .into_iter()
        .map(|(k, v)| (k, v))
        .collect();
    let _ = access_token; // Authorization 已由 build_auth_headers 带上

    let resp = transport
        .send(&req)
        .map_err(|e| format!("WorkBuddy 额度请求失败: {e}"))?;
    if !resp.is_success() {
        return Err(format!("WorkBuddy 额度查询失败: HTTP {}", resp.status));
    }

    let data = parse_billing_envelope(&resp.body)?;
    if is_enterprise {
        parse_enterprise(&data)
    } else {
        parse_personal(&data)
    }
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
        return Err(format!("WorkBuddy 额度被拒: {message}"));
    }
    match body.get("data") {
        Some(data) if data.is_object() => Ok(data.clone()),
        _ => Err("WorkBuddy 额度响应缺少 data".to_string()),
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
        source: Some("workbuddy".to_string()),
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
        source: Some("workbuddy".to_string()),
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
    use crate::modules::config::HomeOverrideGuard;
    use crate::modules::region::region_spec;
    use serde_json::json;
    use std::path::PathBuf;

    /// 隔离环境：home 与 `WORKBUDDY_CONFIG_DIR` 都指向临时目录，drop 时还原。
    struct Fixture {
        _home: HomeOverrideGuard,
        home: PathBuf,
        config_dir: PathBuf,
        previous_config_dir: Option<std::ffi::OsString>,
        /// 最后声明 → 最后释放：先还原 env、清临时目录，再放掉跨模块测试锁。
        _env_lock: std::sync::MutexGuard<'static, ()>,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let env_lock = super::super::env_test_lock();
            let home = std::env::temp_dir().join(format!(
                "buddy-switch-wb-{tag}-{}",
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::create_dir_all(&home).expect("create isolated home");
            let guard = HomeOverrideGuard::set(&home);
            let previous_config_dir = std::env::var_os("WORKBUDDY_CONFIG_DIR");
            let config_dir = home.join("wb-config");
            std::fs::create_dir_all(&config_dir).expect("create config dir");
            std::env::set_var("WORKBUDDY_CONFIG_DIR", &config_dir);
            Self {
                _home: guard,
                home,
                config_dir,
                previous_config_dir,
                _env_lock: env_lock,
            }
        }

        /// 5.13.0 起的认证文件落点（`<配置根>/auth/<filename>`）。
        fn relocated(&self, region: Region) -> PathBuf {
            self.config_dir
                .join("auth")
                .join(region_spec(region).auth_filename)
        }

        fn write(&self, path: &std::path::Path, body: &str) {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create parent dir");
            }
            std::fs::write(path, body).expect("write fixture file");
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            match self.previous_config_dir.take() {
                Some(value) => std::env::set_var("WORKBUDDY_CONFIG_DIR", value),
                None => std::env::remove_var("WORKBUDDY_CONFIG_DIR"),
            }
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }

    fn fixture_root() -> Value {
        json!({
            "account": { "uid": "u-1", "nickname": "小明", "email": "a@b.c" },
            "auth": {
                "accessToken": "AT-1",
                "refreshToken": "RT-1",
                "tokenType": "Bearer",
                "domain": "www.codebuddy.cn",
                "expiresAt": 1_791_912_333_558i64,
            },
            "domain": "www.codebuddy.cn",
        })
    }

    #[test]
    fn collect_reads_cn_auth_file_fixture() {
        let fx = Fixture::new("collect");
        fx.write(&fx.relocated(Region::Cn), &serde_json::to_string_pretty(&fixture_root()).unwrap());

        // NativeAccount 未实现 Debug，不能用 unwrap/expect 消费携带它的 Result。
        let account = match collect_native() {
            Ok(Some(account)) => account,
            _ => panic!("应有收录账号"),
        };
        assert_eq!(account.name, "小明");
        assert_eq!(account.identity.login.as_deref(), Some("小明"));
        assert_eq!(account.identity.org.as_deref(), Some("www.codebuddy.cn"));
        assert_eq!(account.identity.edition.as_deref(), Some("cn"));
        assert_eq!(account.credential, "AT-1");
        assert_eq!(account.refresh_credential.as_deref(), Some("RT-1"));
        assert_eq!(account.expires_at, Some(1_791_912_333_558i64));
        assert_eq!(account.native_slot, Some("file-set"));
        assert_eq!(account.credential_kind, "snapshot");
        assert_eq!(account.secret_kind, "workbuddy-snapshot");
        assert_eq!(account.envelope["region"], "cn");
        assert_eq!(account.envelope["imported"]["uid"], "u-1");
    }

    #[test]
    fn collect_missing_auth_file_is_none() {
        let _fx = Fixture::new("missing");
        match collect_native() {
            Ok(None) => {}
            _ => panic!("缺认证文件应返回 Ok(None)"),
        }
    }

    #[test]
    fn switch_writes_account_back_to_auth_file() {
        let fx = Fixture::new("switch");
        fx.write(&fx.relocated(Region::Cn), &serde_json::to_string_pretty(&fixture_root()).unwrap());

        let collected = match collect_native() {
            Ok(Some(account)) => account,
            _ => panic!("收录失败"),
        };
        let outcome = match switch_native("u-1", &collected.envelope) {
            Ok(outcome) => outcome,
            _ => panic!("写回失败"),
        };
        assert!(outcome.requires_restart);

        let written = auth_file::read_auth_file_for(Region::Cn).expect("写回后应能读回");
        assert_eq!(written["auth"]["accessToken"], "AT-1");
        assert_eq!(written["account"]["uid"], "u-1");
    }

    #[test]
    fn quota_personal_success() {
        let imported = json!({
            "uid": "u-1",
            "access_token": "at-1",
            "domain": "www.codebuddy.cn",
        });
        let envelope = json!({ "region": "cn", "imported": imported });
        let fake = FakeTransport::new(vec![Ok(HttpResponse::ok(json!({
            "code": 0,
            "data": {
                "SubscriptionPackageName": "体验版",
                "Packages": [
                    { "CycleTotalCapacity": 1000.0, "CycleRemainCapacity": 600.0, "CycleUsedCapacity": 400.0 },
                    { "CycleTotalCapacity": 500.0, "CycleRemainCapacity": 200.0, "CycleUsedCapacity": 300.0 }
                ]
            }
        })))]);
        let quota = quota_refresh(&fake, &envelope).unwrap();
        assert_eq!(quota.source.as_deref(), Some("workbuddy"));
        assert_eq!(quota.plan.as_deref(), Some("体验版"));
        let credits = quota.credits.expect("应有 credits");
        assert_eq!(credits.remaining, Some(800.0));
        assert_eq!(credits.used, Some(700.0));
        assert_eq!(quota.balance, Some(800.0));

        let requests = fake.take_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, "https://www.codebuddy.cn/billing/meter/get-user-resource-summary");
        assert!(requests[0].headers.iter().any(|(k, v)| k == "X-Product" && v == "SaaS"));
    }

    #[test]
    fn quota_enterprise_usage() {
        let imported = json!({
            "uid": "u-1",
            "access_token": "at-1",
            "domain": "www.codebuddy.cn",
            "enterpriseId": "ent-9",
        });
        let envelope = json!({ "region": "cn", "imported": imported });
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
    }

    #[test]
    fn quota_rejected_when_code_nonzero() {
        let imported = json!({ "uid": "u-1", "access_token": "at-1" });
        let envelope = json!({ "region": "cn", "imported": imported });
        let fake = FakeTransport::new(vec![Ok(HttpResponse::ok(json!({
            "code": 1001, "msg": "token 无效"
        })))]);
        let err = quota_refresh(&fake, &envelope).unwrap_err();
        assert!(err.contains("token 无效"));
    }

    #[test]
    fn quota_http_failure_is_err() {
        let imported = json!({ "uid": "u-1", "access_token": "at-1" });
        let envelope = json!({ "region": "cn", "imported": imported });
        let fake = FakeTransport::new(vec![Ok(HttpResponse {
            status: 401,
            body: json!({}),
            ..Default::default()
        })]);
        let err = quota_refresh(&fake, &envelope).unwrap_err();
        assert!(err.contains("401"));
    }
}
