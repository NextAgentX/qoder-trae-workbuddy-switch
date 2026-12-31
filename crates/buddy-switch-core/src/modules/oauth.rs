//! OAuth 扫码登录采集（复刻 cockpit 流程）。
//!
//! 对照 server.py `oauth_start` / `oauth_poll`。
//!
//! **region 化**：新增 `oauth_start_for` / `oauth_poll_for`；旧 CN 签名保留为薄包装。

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::modules::account;
use crate::modules::config::{
    http_request, norm_ts, now_ms, now_secs, OAUTH_TIMEOUT_SECONDS, WORKBUDDY_API_PREFIX,
};
use crate::modules::region::{region_spec, Region};

#[derive(Default)]
struct OAuthInfo {
    region: Region,
    state: String,
    expires_at: i64,
    done: bool,
    result: Option<Value>,
    error: Option<String>,
    pending: Option<account::PendingLogin>,
}

impl OAuthInfo {
    fn status(&mut self) -> Value {
        if now_secs() >= self.expires_at && self.result.is_none() {
            self.pending = None;
            self.done = true;
            self.error = Some("登录超时".into());
        }
        if self.pending.is_some() {
            return json!({"done": true, "restoreRequired": true});
        }
        json!({"done": self.done, "result": self.result, "error": self.error})
    }
}

static OAUTH_STATES: OnceLock<Mutex<HashMap<String, OAuthInfo>>> = OnceLock::new();

fn oauth_states() -> &'static Mutex<HashMap<String, OAuthInfo>> {
    OAUTH_STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 发起 CN 登录。
pub async fn oauth_start() -> Result<Value, String> {
    oauth_start_for(Region::Cn).await
}

/// 发起指定 region 的登录：向官方申请 state，返回 loginId / verificationUri / expiresIn。
pub async fn oauth_start_for(region: Region) -> Result<Value, String> {
    let spec = region_spec(region);
    let base = spec.billing_base;
    let platform = spec.platform;
    let login_id = format!("wb_{}", uuid::Uuid::new_v4().simple());
    let url = format!("{base}{WORKBUDDY_API_PREFIX}/auth/state?platform={platform}");
    let resp = http_request(&url, "POST", Some(json!({})), None).await;
    let data = resp.get("data").cloned().unwrap_or_else(|| json!({}));
    let state = data
        .get("state")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if state.is_empty() {
        return Err("auth/state 响应缺少 state".into());
    }
    let auth_url = data
        .get("authUrl")
        .and_then(|v| v.as_str())
        .or_else(|| data.get("auth_url").and_then(|v| v.as_str()))
        .or_else(|| data.get("url").and_then(|v| v.as_str()))
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{base}/login?state={state}"));

    let mut map = oauth_states().lock().unwrap();
    map.insert(
        login_id.clone(),
        OAuthInfo {
            region,
            state,
            expires_at: now_secs() + OAUTH_TIMEOUT_SECONDS,
            ..Default::default()
        },
    );
    drop(map);

    // 即便浏览器直接关闭，也不让未确认的登录结果常驻内存。
    let cleanup_id = login_id.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(OAUTH_TIMEOUT_SECONDS as u64)).await;
        oauth_states().lock().unwrap().remove(&cleanup_id);
    });

    Ok(json!({
        "loginId": login_id,
        "verificationUri": auth_url,
        "expiresIn": OAUTH_TIMEOUT_SECONDS,
    }))
}

/// 轮询一次 CN 官方 token 接口。
pub async fn oauth_poll(login_id: &str) -> Value {
    oauth_poll_for(Region::Cn, login_id).await
}

/// 轮询一次指定 region 的官方 token 接口。成功则拉取账号信息并入库。
pub async fn oauth_poll_for(region: Region, login_id: &str) -> Value {
    let base = region_spec(region).billing_base;
    let state = {
        let mut map = oauth_states().lock().unwrap();
        let Some(info) = map.get_mut(login_id) else {
            return json!({"done": true, "error": "登录请求不存在"});
        };
        // 登录会话在发起时绑定 region；用其他 region 轮询同一 loginId 属调用方错误，
        // 直接拒绝，避免把 CN 的登录态写进国际版账号库（反之亦然）。
        if info.region != region {
            return json!({"done": true, "error": "登录请求与目标版本不匹配"});
        }
        if info.done || now_secs() >= info.expires_at {
            return info.status();
        }
        info.state.clone()
    };

    let url = format!("{base}{WORKBUDDY_API_PREFIX}/auth/token?state={state}");
    let resp = http_request(&url, "GET", None, None).await;
    let code = resp.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    if code != 0 && code != 200 {
        return json!({"done": false});
    }
    let data = resp.get("data").cloned().unwrap_or_else(|| json!({}));
    let access_token = data
        .get("accessToken")
        .and_then(|v| v.as_str())
        .or_else(|| data.get("access_token").and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    if access_token.is_empty() {
        return json!({"done": false});
    }

    // 拉取账号信息
    let account_url = format!("{base}{WORKBUDDY_API_PREFIX}/login/account?state={state}");
    let mut headers = HashMap::new();
    headers.insert(
        "Authorization".to_string(),
        format!("Bearer {access_token}"),
    );
    let domain = data.get("domain").and_then(|v| v.as_str()).unwrap_or("");
    if !domain.is_empty() {
        headers.insert("X-Domain".to_string(), domain.to_string());
    }
    let acc_resp = http_request(&account_url, "GET", None, Some(&headers)).await;
    let acc_data = acc_resp.get("data").cloned().unwrap_or_else(|| json!({}));

    let uid = acc_data
        .get("uid")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let nickname = acc_data
        .get("nickname")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let email = oauth_profile_email(&acc_data);

    let expires_at = norm_ts(data.get("expiresAt").or_else(|| data.get("expires_at")));
    let expires_at = match expires_at {
        Some(v) => Some(v),
        None => data
            .get("expiresIn")
            .and_then(|v| v.as_i64())
            .map(|e| now_ms() + e * 1000),
    };
    let refresh_expires_at = norm_ts(
        data.get("refreshExpiresAt")
            .or_else(|| data.get("refresh_expires_at")),
    );
    let refresh_expires_at = match refresh_expires_at {
        Some(v) => Some(v),
        None => data
            .get("refreshExpiresIn")
            .and_then(|v| v.as_i64())
            .map(|e| now_ms() + e * 1000),
    };

    let account = json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "uid": uid,
        "nickname": nickname,
        "email": email,
        "enterpriseName": acc_data.get("enterpriseName"),
        "enterpriseId": acc_data.get("enterpriseId"),
        "access_token": access_token,
        "refresh_token": data.get("refreshToken").and_then(|v| v.as_str())
            .or_else(|| data.get("refresh_token").and_then(|v| v.as_str()))
            .map(|s| s.to_string()),
        "token_type": data.get("tokenType").and_then(|v| v.as_str())
            .or_else(|| data.get("token_type").and_then(|v| v.as_str()))
            .unwrap_or("Bearer")
            .to_string(),
        "domain": domain.to_string(),
        "expiresAt": expires_at,
        "refreshExpiresAt": refresh_expires_at,
        "auth_raw": data,
        "profile_raw": acc_data,
        "createdAt": now_ms(),
    });

    finish_login(region, login_id, account)
}

fn finish_login(region: Region, login_id: &str, collected: Value) -> Value {
    // 网络等待期间可能已取消，或另一个轮询已完成。检查与写入必须串行。
    let mut map = oauth_states().lock().unwrap();
    let Some(info) = map.get_mut(login_id).filter(|info| info.region == region) else {
        return json!({"done": true, "error": "登录请求已失效"});
    };
    if !info.done && now_secs() < info.expires_at {
        info.done = true;
        match account::save_login_for(region, collected, None, info.expires_at) {
            Ok(account::LoginSave::Saved(saved)) => {
                info.result = Some(account::account_meta_for(region, &saved));
            }
            Ok(account::LoginSave::Pending(pending)) => info.pending = Some(pending),
            Err(_) => info.error = Some("保存失败，请检查账号库及回收站后重新登录".into()),
        }
    }
    info.status()
}

/// 取消也接受仍在轮询的会话。确认只消费一次，失败也不得重试旧结果。
pub fn oauth_decision_for(region: Region, login_id: &str, restore: bool) -> Value {
    let mut map = oauth_states().lock().unwrap();
    let invalid = || json!({"done": true, "error": "登录请求已失效，请重新登录"});
    let Some(info) = map.get(login_id).filter(|info| info.region == region) else {
        return invalid();
    };
    if restore && info.pending.is_none() {
        return invalid();
    }
    let info = map.remove(login_id).unwrap();
    drop(map);
    if !restore {
        return json!({"done": true, "cancelled": true});
    }
    let Some(account::PendingLogin { collected, target }) = info.pending else {
        return invalid();
    };
    if now_secs() >= info.expires_at {
        return invalid();
    }
    match account::save_login_for(region, collected, Some(target), info.expires_at) {
        Ok(account::LoginSave::Saved(saved)) => {
            json!({"done": true, "result": account::account_meta_for(region, &saved)})
        }
        _ => json!({"done": true, "error": "恢复失败，请检查账号库及回收站后重新登录"}),
    }
}

fn oauth_profile_email(profile: &Value) -> Option<String> {
    profile
        .get("email")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_login() -> String {
        let id = uuid::Uuid::new_v4().to_string();
        oauth_states().lock().unwrap().insert(
            id.clone(),
            OAuthInfo {
                region: Region::Cn,
                expires_at: now_secs() + 60,
                ..Default::default()
            },
        );
        id
    }

    fn fake_login() -> Value {
        json!({"id":"new", "uid":"fixture", "nickname":"test", "access_token":"fake-new",
            "auth_raw":{"marker":"not-public"}, "profile_raw":{"marker":"not-public"}})
    }

    fn seed_trash() {
        let old = json!({"id":"stable", "uid":"fixture", "remark":"original", "access_token":"fake-old"});
        account::save_accounts_for(Region::Cn, &[old]).unwrap();
        account::trash_account_for(Region::Cn, "stable").unwrap();
    }

    #[test]
    fn oauth_normal_login_keeps_local_id_and_rejects_missing_identity() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(dir.path());
        let cn = Region::Cn;
        let mut incoming = fake_login();
        incoming["uid"] = Value::Null;
        let login = |account: Value| {
            let id = seed_login();
            let result = finish_login(cn, &id, account);
            oauth_states().lock().unwrap().remove(&id);
            result
        };
        assert!(login(incoming.clone())["error"].is_string());
        assert!(account::load_accounts_for(cn).is_empty());
        incoming["email"] = json!("Fixture@example.invalid");
        assert_eq!(login(incoming.clone())["result"]["id"], "new");
        incoming["id"] = json!("another");
        incoming["email"] = json!("fixture@example.invalid");
        assert_eq!(login(incoming)["result"]["id"], "new");
        assert_eq!(account::load_accounts_for(cn).len(), 1);
        assert!(account::load_trash_for(cn).is_empty());
    }

    #[test]
    fn oauth_restore_requires_explicit_same_region_decision_once() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(dir.path());
        let cn = Region::Cn;
        seed_trash();
        let id = seed_login();
        let pending = json!({"done":true,"restoreRequired":true});
        assert_eq!(finish_login(cn, &id, fake_login()), pending);
        assert_eq!(finish_login(cn, &id, json!({})), pending);
        assert!(oauth_decision_for(Region::Global, &id, true)["error"].is_string());
        assert!(account::load_accounts_for(cn).is_empty());
        assert_eq!(account::load_trash_for(cn)[0].account["access_token"], "fake-old");
        let response = oauth_decision_for(cn, &id, true);
        assert_eq!(response["result"]["id"], "stable");
        assert!(!response.to_string().contains("fake-new"));
        assert!(!response.to_string().contains("not-public"));
        assert!(oauth_decision_for(cn, &id, true)["error"].is_string());
        assert!(finish_login(cn, &id, fake_login())["error"].is_string());
        let live = account::load_accounts_for(cn);
        assert_eq!(live.len(), 1);
        assert_eq!(live[0]["remark"], "original");
        assert_eq!(live[0]["access_token"], "fake-new");
        assert!(account::load_trash_for(cn).is_empty());
    }

    #[test]
    fn oauth_restore_rejects_cancel_expiry_conflict_and_cleared_trash() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(dir.path());
        let cn = Region::Cn;
        seed_trash();
        let late = seed_login();
        oauth_decision_for(cn, &late, false);
        assert!(finish_login(cn, &late, fake_login())["error"].is_string());
        for scenario in ["cancel", "expired", "conflict", "cleared"] {
            let id = seed_login();
            assert_eq!(finish_login(cn, &id, fake_login())["restoreRequired"], true);
            match scenario {
                "cancel" => assert_eq!(oauth_decision_for(cn, &id, false)["cancelled"], true),
                "expired" => oauth_states().lock().unwrap().get_mut(&id).unwrap().expires_at = now_secs(),
                "conflict" => account::save_accounts_for(cn, &[json!({"id":"other","uid":"fixture"})]).unwrap(),
                _ => assert_eq!(account::clear_trash_for(cn), 1),
            }
            let before = account::load_accounts_for(cn);
            assert!(oauth_decision_for(cn, &id, true)["error"].is_string());
            assert_eq!(account::load_accounts_for(cn), before);
            if scenario == "conflict" {
                account::save_accounts_for(cn, &[]).unwrap();
            }
        }
    }

    #[test]
    fn oauth_restore_never_picks_between_duplicate_tombstones() {
        let dir = tempfile::tempdir().unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(dir.path());
        let cn = Region::Cn;
        seed_trash();
        account::save_accounts_for(cn, &[json!({"id":"second","uid":"fixture"})]).unwrap();
        account::trash_account_for(cn, "second").unwrap();
        let id = seed_login();
        assert!(finish_login(cn, &id, fake_login())["error"].is_string());
        oauth_decision_for(cn, &id, false);
        assert_eq!(account::load_trash_for(cn).len(), 2);
        assert!(account::load_accounts_for(cn).is_empty());
    }

    #[test]
    fn oauth_profile_without_email_does_not_use_nickname_or_uid() {
        let profile = json!({"uid": "u-1", "nickname": "同名用户"});
        assert_eq!(oauth_profile_email(&profile), None);
    }

    #[test]
    fn oauth_profile_keeps_factual_email() {
        let profile = json!({"email": " user@example.com "});
        assert_eq!(
            oauth_profile_email(&profile).as_deref(),
            Some("user@example.com")
        );
    }

    /// 轮询必须校验 loginId 绑定的 region（PRD G1）：用另一版轮询同一 loginId
    /// 必须在任何 HTTP 请求**之前**被拒绝，否则会把 CN 的登录态写进国际版账号库
    /// （反之亦然）。
    ///
    /// 这里直接往 `OAUTH_STATES` 里种一条记录来构造交错，因此不依赖网络，
    /// 也不会真的发起请求。用完清理，避免污染其它用例。
    #[tokio::test]
    async fn poll_rejects_login_id_bound_to_other_region() {
        let cn_login = format!("wb_test_{}", uuid::Uuid::new_v4().simple());
        let global_login = format!("wb_test_{}", uuid::Uuid::new_v4().simple());
        let unbound = "wb_test_never_inserted";

        {
            let mut map = oauth_states().lock().unwrap();
            map.insert(
                cn_login.clone(),
                OAuthInfo {
                    region: Region::Cn,
                    state: "state-cn".to_string(),
                    expires_at: now_secs() + OAUTH_TIMEOUT_SECONDS,
                    ..Default::default()
                },
            );
            map.insert(
                global_login.clone(),
                OAuthInfo {
                    region: Region::Global,
                    state: "state-global".to_string(),
                    expires_at: now_secs() + OAUTH_TIMEOUT_SECONDS,
                    ..Default::default()
                },
            );
        }

        // Global 轮询 CN 发起的 loginId → 拒绝。
        let crossed = oauth_poll_for(Region::Global, &cn_login).await;
        assert_eq!(crossed["done"], json!(true));
        assert_eq!(crossed["error"], json!("登录请求与目标版本不匹配"));

        // 反向：CN 轮询 Global 发起的 loginId → 同样拒绝。
        let crossed_rev = oauth_poll_for(Region::Cn, &global_login).await;
        assert_eq!(crossed_rev["done"], json!(true));
        assert_eq!(crossed_rev["error"], json!("登录请求与目标版本不匹配"));

        // 未知 loginId → 登录请求不存在（同样在 I/O 之前返回）。
        let unknown = oauth_poll_for(Region::Cn, unbound).await;
        assert_eq!(unknown["done"], json!(true));
        assert_eq!(unknown["error"], json!("登录请求不存在"));

        let mut map = oauth_states().lock().unwrap();
        map.remove(&cn_login);
        map.remove(&global_login);
    }
}
