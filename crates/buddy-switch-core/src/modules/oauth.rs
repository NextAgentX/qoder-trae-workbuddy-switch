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
    /// 命中回收站守卫时暂存的本次采集账号（含新凭据）。
    ///
    /// 随登录会话同生命周期：会话超时 / 关闭时一并清除，不留悬挂明文副本（issue #271）。
    pending_account: Option<Value>,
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
        let snippet = serde_json::to_string(&resp)
            .unwrap_or_default()
            .chars()
            .take(300)
            .collect::<String>();
        return Err(format!("auth/state 响应缺少 state: {snippet}"));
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
        if info.done {
            return json!({
                "done": true,
                "result": info.result.clone(),
                "error": info.error.clone(),
                "trashPending": info.pending_account.is_some(),
            });
        }
        if now_secs() > info.expires_at {
            info.done = true;
            info.pending_account = None;
            info.error = Some("登录超时".to_string());
            return json!({"done": true, "error": "登录超时"});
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
        // ★ issue #335：刚扫码登录拿到的代次同样受「最小自动刷新间隔」保护
        //   （`refresh::recently_refreshed` 只认 `refreshedAt`）。缺这个字段时，
        //   默认 keepalive_days=0 的保活会把刚登录的账号当成「从没刷新过」，
        //   立刻拿这枚全新的 refresh token 再轮换一次 —— 官方客户端手里的同族旧代
        //   随即失效并被整族吊销（刚登录就 401）。
        "refreshedAt": now_ms(),
        "credentialUpdatedAt": now_ms(),
        "credentialSource": "oauth",
    });

    let account = match account::save_collected_account_for(region, account.clone()) {
        Ok(saved) => saved,
        Err(error) => {
            // 回收站守卫拦截：本次采集的凭据先暂存到会话上，不随错误丢弃；
            // 小窗里用户点「移出并更新凭据」走显式恢复命令（issue #271）。
            let trash_blocked = error.to_string().contains("回收站");
            let error = format!("保存账号失败: {error}");
            let mut map = oauth_states().lock().unwrap();
            if let Some(info) = map.get_mut(login_id) {
                if trash_blocked {
                    info.pending_account = Some(account.clone());
                } else {
                    info.pending_account = None;
                }
                info.done = true;
                info.error = Some(error.clone());
            }
            return json!({"done": true, "error": error, "trashPending": trash_blocked});
        }
    };

    let result = account::account_meta_for(region, &account);
    let mut map = oauth_states().lock().unwrap();
    if let Some(info) = map.get_mut(login_id) {
        info.done = true;
        info.result = Some(result.clone());
    }
    drop(map);

    json!({"done": true, "result": result})
}

/// 显式恢复：把会话上暂存的回收站账号取出并用新凭据覆盖（issue #271）。
///
/// 仅由登录小窗的「移出并更新凭据」按钮触发；自动导入 / 刷新回写 / switch 回捕等
/// 非显式路径不经过这里，回收站守卫仍在账号库侧保留。
pub async fn oauth_restore_pending_for(region: Region, login_id: &str) -> Result<Value, String> {
    let staged = {
        let mut map = oauth_states().lock().unwrap();
        let Some(info) = map.get_mut(login_id) else {
            return Err("登录请求不存在或已过期".to_string());
        };
        if info.region != region {
            return Err("登录请求与目标版本不匹配".to_string());
        }
        let Some(staged) = info.pending_account.take() else {
            return Err("暂存凭据不存在或已过期，请重新授权".to_string());
        };
        staged
    };

    let saved = account::restore_and_overwrite_account_for(region, staged)?;
    let meta = account::account_meta_for(region, &saved);

    let mut map = oauth_states().lock().unwrap();
    if let Some(info) = map.get_mut(login_id) {
        info.done = true;
        info.result = Some(meta.clone());
        info.error = None;
    }
    drop(map);

    Ok(meta)
}

/// CN 包装：显式恢复暂存账号。
pub async fn oauth_restore_pending(login_id: &str) -> Result<Value, String> {
    oauth_restore_pending_for(Region::Cn, login_id).await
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

    /// ★ issue #271：回收站拦截时暂存在会话上的凭据，经显式恢复命令落库；
    /// 暂存取出后会话即清空，重复调用必须报错（不产生悬挂明文副本）。
    #[tokio::test]
    async fn restore_pending_writes_staged_credentials_and_clears_session() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-oauth-restore-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        // 回收站先有同 uid 旧账号（旧凭据 + 本地标注）。
        let old = json!({
            "id": "trash-id",
            "uid": "u1",
            "nickname": "旧昵称",
            "access_token": "old-at",
            "remark": "线下备注",
        });
        account::save_accounts_for(Region::Cn, &[old]).expect("seed");
        account::delete_account_for(Region::Cn, "u1").expect("进回收站");

        let login_id = format!("wb_test_{}", uuid::Uuid::new_v4().simple());
        {
            let mut map = oauth_states().lock().unwrap();
            map.insert(
                login_id.clone(),
                OAuthInfo {
                    region: Region::Cn,
                    state: "state".to_string(),
                    expires_at: now_secs() + OAUTH_TIMEOUT_SECONDS,
                    pending_account: Some(json!({
                        "uid": "u1",
                        "nickname": "新昵称",
                        "email": "new@example.com",
                        "access_token": "new-at",
                        "refresh_token": "new-rt",
                    })),
                    ..Default::default()
                },
            );
        }

        let meta = oauth_restore_pending_for(Region::Cn, &login_id)
            .await
            .expect("显式恢复应成功");
        assert_eq!(meta["uid"], json!("u1"));

        let live = account::load_accounts_for(Region::Cn);
        assert_eq!(live.len(), 1);
        assert_eq!(live[0]["access_token"], "new-at");
        assert_eq!(live[0]["remark"], "线下备注", "本地标注保留");
        assert!(account::load_trash_for(Region::Cn).is_empty());

        // 暂存已被取走：再次恢复必须报错，且不重新写库。
        let second = oauth_restore_pending_for(Region::Cn, &login_id).await;
        assert!(second.is_err(), "暂存清空后重复调用应报错");
        assert_eq!(account::load_accounts_for(Region::Cn).len(), 1);

        let mut map = oauth_states().lock().unwrap();
        map.remove(&login_id);
        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
