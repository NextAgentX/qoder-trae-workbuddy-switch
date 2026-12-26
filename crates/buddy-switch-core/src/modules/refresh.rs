//! Token 刷新与保活。
//!
//! 对照 server.py `refresh_account_token` / `ensure_fresh_token` /
//! `run_keepalive_cycle`。
//!
//! **region 化**：新增 `*_for(region, …)` 变体；旧 CN 签名保留为薄包装。

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use crate::modules::account::{
    build_auth_headers, envelope_refresh_error, load_accounts_for,
    update_refresh_result_if_unchanged_for,
};
use crate::modules::config::{
    atomic_write, ensure_private_dir, http_request, load_checkin_config, norm_ts, now_ms,
    store_dir, RunFlagGuard, WORKBUDDY_API_PREFIX,
};
use crate::modules::credential_health;
use crate::modules::region::{region_spec, Region};

// 保活运行标志按 region 独立：CN / Global 都会真正执行保活，若共用一个全局标志，
// 一版的保活周期会把另一版误报为 skipped/already_running（违反 PRD G1「两版互不污染」）。
static KEEPALIVE_RUNNING_CN: AtomicBool = AtomicBool::new(false);
static KEEPALIVE_RUNNING_GLOBAL: AtomicBool = AtomicBool::new(false);

/// 同一账号两次自动刷新（启动补跑 / 保活 / 惰性刷新）的最小间隔：20 小时。
///
/// issue #313：`keepalive_days` 默认 0 时每次启动都会无条件刷新全部账号；一天重启
/// 几次 = 把所有 refresh_token 轮换几次，而同一账号同时还在 CodeBuddy IDE / VS Code
/// 扩展 / WorkBuddy 客户端里被独立轮换 ⇒ 服务端 reuse detection ⇒ `12153` 整会话吊销。
/// 20h 间隔让「1 小时内连续重启 3 次」最多只刷新 1 次，同时仍能保证每天至少一次保活。
const MIN_AUTO_REFRESH_INTERVAL_MS: i64 = 20 * 3600 * 1000;

/// 毫秒级时间戳阈值：小于该值视为秒级，统一换算成毫秒。
const EPOCH_MS_THRESHOLD: i64 = 10_000_000_000;

/// 该账号是否在最小自动刷新间隔内刚刷新过（`refreshedAt` 由刷新成功/回捕客户端代次写入）。
fn recently_refreshed(account: &Value, now: i64) -> bool {
    let Some(refreshed_at) = account.get("refreshedAt").and_then(Value::as_i64) else {
        return false;
    };
    if refreshed_at <= 0 {
        return false;
    }
    let elapsed = now.saturating_sub(refreshed_at);
    if elapsed < 0 || elapsed >= MIN_AUTO_REFRESH_INTERVAL_MS {
        return false;
    }
    // 令牌真的过期了（或 1 分钟内到期）则不管间隔，仍按原逻辑刷新；
    // 缺 expiresAt 时按「刚刷新过」处理，等间隔过去后由原逻辑重试。
    account
        .get("expiresAt")
        .and_then(Value::as_i64)
        .map(|expires| expires > now + 60_000)
        .unwrap_or(true)
}

/// 把客户端 / 账号库里的时间字段归一成毫秒 epoch；缺失与脏值返回 `None`。
fn epoch_ms(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    let raw = value
        .as_i64()
        .or_else(|| value.as_f64().map(|number| number as i64))
        .or_else(|| {
            value
                .as_str()
                .and_then(|text| text.trim().parse::<i64>().ok())
        })?;
    if raw <= 0 {
        return None;
    }
    Some(if raw < EPOCH_MS_THRESHOLD {
        raw.saturating_mul(1000)
    } else {
        raw
    })
}

/// 从 JWT 的 `exp`（秒）推一个毫秒级到期时间；不是 JWT / 解析失败返回 `None`。
fn jwt_exp_ms(token: &str) -> Option<i64> {
    let token = token.trim();
    let token = token.strip_prefix("Cloud-IDE-JWT ").unwrap_or(token).trim();
    let payload = token.split('.').nth(1)?;
    let decoded = base64::Engine::decode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        payload.trim_end_matches('='),
    )
    .ok()?;
    let value: Value = serde_json::from_slice(&decoded).ok()?;
    epoch_ms(value.get("exp"))
}

/// 本地客户端（WorkBuddy 客户端 / CodeBuddy IDE / VS Code 扩展）里观察到的一代凭据。
#[derive(Debug, Clone, PartialEq, Eq)]
struct ClientCredential {
    /// 来源标签（只用于日志 / 诊断）。
    source: &'static str,
    access_token: String,
    refresh_token: String,
    /// 该代 access_token 的到期时间（毫秒 epoch）。
    expires_at: i64,
}

/// 从 WorkBuddy 客户端认证文件导入结果提取一代凭据。
fn client_credential_from_account(
    candidate: &Value,
    source: &'static str,
) -> Option<ClientCredential> {
    let access_token = candidate
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())?
        .to_string();
    let refresh_token = candidate
        .get("refresh_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())?
        .to_string();
    let expires_at = epoch_ms(candidate.get("expiresAt")).or_else(|| jwt_exp_ms(&access_token))?;
    Some(ClientCredential {
        source,
        access_token,
        refresh_token,
        expires_at,
    })
}

/// 从 CodeBuddy IDE / VS Code 扩展的 secret JSON（明文）提取一代凭据。
///
/// 只接受 **uid 与目标账号一致** 的 secret；uid 不一致一律返回 `None`（绝不串号）。
fn client_credential_from_secret(
    secret: &str,
    expected_uid: &str,
    source: &'static str,
) -> Option<ClientCredential> {
    let value: Value = serde_json::from_str(secret.trim()).ok()?;
    let raw_access = value
        .get("token")
        .or_else(|| value.get("access_token"))
        .or_else(|| value.get("accessToken"))
        .or_else(|| value.pointer("/auth/accessToken"))
        .or_else(|| value.pointer("/account/accessToken"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())?;
    let mut uid = value
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|uid| !uid.is_empty())
        .map(str::to_string)
        .or_else(|| {
            value
                .pointer("/account/uid")
                .or_else(|| value.pointer("/account/id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|uid| !uid.is_empty())
                .map(str::to_string)
        });
    // `accessToken` 可能是 `uid+token`（扩展 / IDE 注入格式）。
    let access_token = if let Some((prefix, suffix)) = raw_access.split_once('+') {
        let suffix = suffix.trim();
        if !suffix.is_empty() {
            if uid.is_none() {
                let prefix = prefix.trim();
                if !prefix.is_empty() {
                    uid = Some(prefix.to_string());
                }
            }
            suffix.to_string()
        } else {
            raw_access.to_string()
        }
    } else {
        raw_access.to_string()
    };
    if uid.as_deref() != Some(expected_uid.trim()) {
        return None;
    }
    let refresh_token = value
        .get("refreshToken")
        .or_else(|| value.get("refresh_token"))
        .or_else(|| value.pointer("/auth/refreshToken"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())?
        .to_string();
    let expires_at = epoch_ms(value.get("expiresAt"))
        .or_else(|| epoch_ms(value.pointer("/auth/expiresAt")))
        .or_else(|| jwt_exp_ms(&access_token))?;
    Some(ClientCredential {
        source,
        access_token,
        refresh_token,
        expires_at,
    })
}

/// 读取本机各客户端当前登录态里属于该账号的**最新一代**凭据。
///
/// 读取失败 / 客户端未安装 / 未登录一律静默跳过（凭据回捕是锦上添花，不能阻断刷新）。
fn latest_client_credential_for(region: Region, account: &Value) -> Option<ClientCredential> {
    let uid = account
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|uid| !uid.is_empty())?;
    let mut best: Option<ClientCredential> = None;
    let mut consider = |candidate: Option<ClientCredential>| {
        if let Some(candidate) = candidate {
            if best
                .as_ref()
                .map(|current| candidate.expires_at > current.expires_at)
                .unwrap_or(true)
            {
                best = Some(candidate);
            }
        }
    };

    // 1) WorkBuddy 客户端认证文件。
    if let Some(current) = crate::modules::auth_file::import_from_auth_file_for(region) {
        let current_uid = current
            .get("uid")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if current_uid == uid {
            consider(client_credential_from_account(&current, "workbuddy-client"));
        }
    }

    // 2) CodeBuddy IDE（CN / 国际版按 region 对应）。
    let flavor = match region {
        Region::Cn => crate::modules::vscode_cn_inject::CodeBuddyIdeFlavor::Cn,
        Region::Global => crate::modules::vscode_cn_inject::CodeBuddyIdeFlavor::Intl,
    };
    if let Ok(Some(secret)) =
        crate::modules::vscode_cn_inject::read_codebuddy_ide_secret(flavor, None)
    {
        consider(client_credential_from_secret(&secret, uid, "codebuddy-ide"));
    }

    // 3) VS Code CodeBuddy 扩展（仅 CN 账号令牌域）。
    if region == Region::Cn {
        if let Ok(Some(secret)) = crate::modules::vscode_ext::read_secret_for_reconcile() {
            consider(client_credential_from_secret(&secret, uid, "vscode-ext"));
        }
    }

    best
}

/// 若客户端持有**更新一代**凭据（到期更晚且令牌确实不同），把它合并进账号记录。
///
/// 返回 `None` 表示客户端没有更新代次（或 uid 不匹配 / 到期未更晚）—— 调用方按原逻辑刷新。
/// 纯函数，不发网络、不落盘，便于单测钉住「不串号 / 不降级」。
fn adopt_newer_client_credential(account: &Value, candidate: &ClientCredential) -> Option<Value> {
    let current_exp = epoch_ms(account.get("expiresAt"))
        .or_else(|| {
            account
                .get("access_token")
                .and_then(Value::as_str)
                .and_then(jwt_exp_ms)
        })
        .unwrap_or(0);
    // 必须严格晚于当前代次（留 1 秒容差防亚秒抖动），否则视为客户端还没刷新，保持账号库不动。
    if candidate.expires_at <= current_exp.saturating_add(1000) {
        return None;
    }
    let same_access = account.get("access_token").and_then(Value::as_str)
        == Some(candidate.access_token.as_str());
    let same_refresh = account.get("refresh_token").and_then(Value::as_str)
        == Some(candidate.refresh_token.as_str());
    if same_access && same_refresh {
        return None;
    }
    let mut updated = account.clone();
    let map = updated.as_object_mut()?;
    map.insert("access_token".to_string(), json!(candidate.access_token));
    map.insert("refresh_token".to_string(), json!(candidate.refresh_token));
    map.insert("expiresAt".to_string(), json!(candidate.expires_at));
    // 回捕即视为一次「已取得最新代次」：刷新时间写现在，让最小间隔闸门生效。
    map.insert("refreshedAt".to_string(), json!(now_ms()));
    map.remove("needs_relogin");
    map.remove("needs_relogin_reason");
    map.remove("refresh_transient_error");
    Some(updated)
}

/// 刷新前先回捕本机客户端（WorkBuddy / CodeBuddy IDE / VS Code 扩展）里同一 uid 的更新代次。
///
/// 返回 `Some(updated_account)` 时调用方应直接落盘并**跳过本次网络刷新**。
fn reconcile_latest_client_credentials_for(region: Region, account: &Value) -> Option<Value> {
    let candidate = latest_client_credential_for(region, account)?;
    let updated = adopt_newer_client_credential(account, &candidate)?;
    eprintln!(
        "[refresh] 回捕本地客户端更新代次 region={} account={} source={} expiresAt={}",
        region.as_str(),
        account
            .get("uid")
            .and_then(Value::as_str)
            .unwrap_or("<no-uid>"),
        candidate.source,
        candidate.expires_at
    );
    Some(updated)
}

// ---------------------------------------------------------------------------
// 吊销退避（issue #317）：同一枚作废 rt 不在退避窗口内被反复打上游
// ---------------------------------------------------------------------------

/// 业务拒绝（12153 / 401 / 403）后，同一枚作废 refresh_token 的退避时长：6 小时。
///
/// 现场（#317）：被吊销账号每约 30 分钟被积分 / 网关链路拿同一枚旧 rt 重试一次，
/// 单账号累计 59~64 条 revoked 事件。退避期内自动链路不再发刷新请求；客户端重新
/// 登录换了令牌（rt 指纹变了）或退避到期后，才允许再试。
const REVOCATION_BACKOFF_MS: i64 = 6 * 3600 * 1000;

/// 退避台账文件名（`store_dir()` 下）。只存令牌指纹与截止时刻，不存令牌原文。
const BACKOFF_STORE_FILE: &str = "revocation_backoff.json";

fn backoff_store_path() -> PathBuf {
    store_dir().join(BACKOFF_STORE_FILE)
}

fn backoff_key(region: Region, account: &Value) -> String {
    format!("{}:{}", region.as_str(), account_identity(account))
}

fn load_backoff_entries() -> BTreeMap<String, Value> {
    let Ok(text) = std::fs::read_to_string(backoff_store_path()) else {
        return BTreeMap::new();
    };
    let root: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    let Some(entries) = root.get("entries").and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    entries
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn save_backoff_entries(entries: &BTreeMap<String, Value>) {
    let root = json!({ "entries": entries });
    if let Ok(text) = serde_json::to_string_pretty(&root) {
        let _ = ensure_private_dir(&store_dir());
        let _ = atomic_write(&backoff_store_path(), &text);
    }
}

/// 若账号仍处于吊销退避窗口、且当前持有被吊销的那一枚 rt，返回退避截止时刻（毫秒）。
///
/// 令牌指纹已变（客户端重新登录 / 已回捕新代）⇒ 不再属于「同一枚旧 rt」，放行。
fn revocation_backoff_until(region: Region, account: &Value, now: i64) -> Option<i64> {
    let key = backoff_key(region, account);
    let entry = load_backoff_entries().get(&key)?.clone();
    let until = entry.get("coolingUntilMs").and_then(Value::as_i64)?;
    if now >= until {
        return None;
    }
    let revoked_fp = entry.get("rtFp").and_then(Value::as_str)?;
    let current_rt = account
        .get("refresh_token")
        .and_then(Value::as_str)
        .unwrap_or("");
    if token_fingerprint(current_rt) != revoked_fp {
        return None;
    }
    Some(until)
}

/// 记一次吊销退避：记录被吊销令牌的指纹与截止时刻。
fn mark_revocation_backoff(region: Region, account: &Value, revoked_rt_fp: &str, now: i64) {
    if revoked_rt_fp.is_empty() || revoked_rt_fp == "<empty>" {
        return;
    }
    let key = backoff_key(region, account);
    let mut entries = load_backoff_entries();
    entries.insert(
        key,
        json!({
            "revokedAt": now,
            "coolingUntilMs": now.saturating_add(REVOCATION_BACKOFF_MS),
            "rtFp": revoked_rt_fp,
        }),
    );
    save_backoff_entries(&entries);
}

/// 刷新成功后清掉该账号的吊销退避（凭据已恢复）。
fn clear_revocation_backoff(region: Region, account: &Value) {
    let key = backoff_key(region, account);
    let mut entries = load_backoff_entries();
    if entries.remove(&key).is_some() {
        save_backoff_entries(&entries);
    }
}

// ---------------------------------------------------------------------------
// 反方向凭据回写（issue #313 A84493）：轮换成功后同步给未运行的官方客户端
// ---------------------------------------------------------------------------

/// 客户端认证文件与目标账号是否同 uid 且仍是旧代（需要回写）。纯判定，便于单测。
///
/// ★ issue #335：除了「同 uid + 不同 rt」，还要求**我方这一代并不比客户端旧**。
/// 只看 rt 是否相同是不够的 —— 若客户端文件里已经是**更新一代**（并发轮换 / 已回捕），
/// 把手里这一代写回去等于让客户端回退到被轮换掉的旧代，它下一次续期就会触发
/// reuse detection，把整族令牌吊销（「刚登录就 401，然后凭据被服务端拒绝」）。
fn client_auth_needs_writeback(account: &Value, current: &Value) -> bool {
    let current_uid = current
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let Some(uid) = account.get("uid").and_then(Value::as_str).map(str::trim) else {
        return false;
    };
    if current_uid.is_empty() || current_uid != uid {
        return false;
    }
    let current_rt = current
        .get("refresh_token")
        .and_then(Value::as_str)
        .unwrap_or("");
    let fresh_rt = account
        .get("refresh_token")
        .and_then(Value::as_str)
        .unwrap_or("");
    if fresh_rt.is_empty() || current_rt == fresh_rt {
        return false;
    }
    // 客户端文件里的代次明显更新（access 到期更晚）⇒ 绝不回写覆盖，避免降级回退。
    if let (Some(fresh_exp), Some(current_exp)) = (
        epoch_ms(account.get("expiresAt")),
        epoch_ms(current.get("expiresAt")),
    ) {
        if current_exp > fresh_exp {
            return false;
        }
    }
    true
}

/// 账号与「客户端当前登录态」是否指向**同一个 uid**（同一条令牌族的共同持有人）。
fn shares_client_account(account: &Value, current: Option<&Value>) -> bool {
    let Some(current) = current else {
        return false;
    };
    let uid = account
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if uid.is_empty() {
        return false;
    }
    current
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .map(|current_uid| current_uid == uid)
        .unwrap_or(false)
}

/// 官方 WorkBuddy 客户端**正在运行**，且其认证文件里登录的是**同一个 uid**。
///
/// ★ issue #335（「刚登录的账号直接弹出 401 认证失败，然后账号就凭据被服务端拒绝」）：
/// 上游 refresh token 一次性轮换 + reuse detection（整族吊销）。客户端运行期间只把
/// 当前代次放在内存里，磁盘认证文件要等它自己刷新才更新；此时 BuddySwitch 再提交
/// refresh token 完成一次轮换，客户端手里的旧代立刻变成「已被用过的旧代」——它下一次
/// 请求 401 → 自己拿旧代续期 401 → 主动 logout，把**整族**吊销，BuddySwitch 刚拿到
/// 的新代也一起被 12153。写回磁盘对它无效（内存态读不到）；唯一安全的做法是本轮
/// **不轮换**：等客户端自己轮换（落盘后由 `reconcile_latest_client_credentials_for`
/// 回捕），或客户端退出后再由 `sync_fresh_credentials_to_client` 反向回写。
///
/// 进程探测失败按「在跑」处理 —— 与写前守卫同一条保守纪律。
fn client_owns_live_generation_for(region: Region, account: &Value) -> bool {
    if account
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .is_empty()
    {
        return false;
    }
    if !crate::modules::process::is_workbuddy_running_for_session_write(region) {
        return false;
    }
    let current = crate::modules::auth_file::import_from_auth_file_for(region);
    shares_client_account(account, current.as_ref())
}

/// 刷新成功后，把新代凭据回写到**未运行**的 WorkBuddy 客户端认证文件。
///
/// 背景（#313 最后一条评论）：BuddySwitch 先轮换 RT，随后启动的 WorkBuddy 5.13.2
/// 客户端仍加载旧代 RT；旧代刷新 401 后客户端主动调 logout 吊销整族，连 BuddySwitch
/// 手里的新代一起被 12153。仅当以下条件全部满足才回写：
/// ① 客户端进程未运行（运行中不覆盖其内存态 / 并发写文件）；
/// ② 认证文件存在、同 uid；③ 文件里仍是旧代 rt。
/// 任一步不满足或写失败都只告警，不阻断刷新主流程。
fn sync_fresh_credentials_to_client(region: Region, account: &Value) {
    // 写前进程守卫：探测失败按「仍在运行」处理，拒绝写入（与会话写同一条纪律）。
    if crate::modules::process::is_workbuddy_running_for_session_write(region) {
        return;
    }
    let Some(current) = crate::modules::auth_file::import_from_auth_file_for(region) else {
        return;
    };
    if !client_auth_needs_writeback(account, &current) {
        return;
    }
    if let Err(error) = crate::modules::auth_file::write_account_to_auth_file_for(region, account) {
        eprintln!("[refresh] 回写客户端认证文件失败（不阻断续期）：{error}");
    } else {
        eprintln!(
            "[refresh] 已把新代凭据回写客户端认证文件 region={} uid={}",
            region.as_str(),
            account
                .get("uid")
                .and_then(Value::as_str)
                .unwrap_or("<no-uid>")
        );
    }
}

/// 取该 region 独立的保活运行标志。
fn keepalive_running_flag(region: Region) -> &'static AtomicBool {
    match region {
        Region::Cn => &KEEPALIVE_RUNNING_CN,
        Region::Global => &KEEPALIVE_RUNNING_GLOBAL,
    }
}

/// `expiresIn` / `refreshExpiresIn`（相对秒）的合理上界：10 年。
///
/// 官方接口在正常情况下回一个正数秒数；但**缺字段与脏值是两种不同的情况**，
/// 且都必须与「合法值」区分开：
///
/// · **缺字段** ⇒ 调用方保留旧到期时间（不臆测）；
/// · **越界值**（负数、0、荒谬的大数）⇒ 同样保留旧值。
///
/// 若不设上界就照写，一个脏值会把 `expiresAt` 写成过去或几百年后 ——
/// 面板上的有效期进度条与倒计时会跟着显示误导信息，而刷新本身是成功的，
/// 用户完全看不出问题出在哪个字段。
///
/// 依据：上游参照实现与 `ithtelab/workbuddy-manager` 的刷新实现都做同一件事
/// （后者注释写明「expiresIn 缺省时**保留旧到期时间** —— 拿不到就不要乱写」，
/// 并显式排除了 `bool` 与越界值）。
const MAX_RELATIVE_EXPIRY_SECONDS: i64 = 10 * 365 * 86400;

/// 从响应字段里取一个**可信**的相对秒数；缺失或越界一律返回 `None`。
///
/// `serde_json` 里 `true` 不是 number，故 `as_i64()` 对布尔已自然返回 `None`，
/// 不需要额外判 `is_boolean`。
fn sane_relative_seconds(value: Option<&Value>) -> Option<i64> {
    let seconds = value?.as_i64()?;
    (0 < seconds && seconds < MAX_RELATIVE_EXPIRY_SECONDS).then_some(seconds)
}

/// 刷新触发来源（issue #332）：决定「暂停自动任务」的账号能否被提交 refresh token。
///
/// `automationPausedAt` 的语义是「后台自动化不再碰它」（issue #259），但 #259 只在
/// 网关余额取数器 / 保活周期 / 签到三个**入口**各加了一次 `automation_paused` 判断，
/// 底层的刷新原语并不知道调用方是谁 —— 余额查询等自动链路照样会提交暂停账号的
/// refresh token。暂停账号的库内代次往往落后于客户端活会话（#313 的回捕缺口），
/// 一旦提交旧代就会触发 `12153 invalid_grant: refresh token revoked`（reuse detection
/// 作用域是整个令牌族）⇒ 客户端里的活会话也被一起判死。
///
/// 把「自动 / 手动」变成一个**编译期必填**的参数，每个调用点都必须明确表态，
/// 不再依赖「记得在入口加判断」：
/// - [`RefreshTrigger::Automatic`]：自动链路（后台周期、余额查询、统计取数…）遇到
///   暂停账号直接原样返回 —— 不提交 refresh token、不落盘、不记凭据台账；
/// - [`RefreshTrigger::Manual`]：用户显式操作（界面「刷新 Token」/ 手动签到）与
///   网关路由 401 兜底，按 #259 的设计**不受** pause 约束。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshTrigger {
    Automatic,
    Manual,
}

/// 自动/手动触发是否允许对这条账号记录提交 refresh token（issue #332）。
///
/// 抽成纯函数便于单测直接钉住「暂停账号只拦自动链路」这条契约。
fn trigger_allows_refresh(trigger: RefreshTrigger, account: &Value) -> bool {
    trigger == RefreshTrigger::Manual || !crate::modules::account::automation_paused(account)
}

/// 刷新单账号 token（CN）。
pub async fn refresh_account_token(account: Value, trigger: RefreshTrigger) -> Value {
    refresh_account_token_for(Region::Cn, account, trigger).await
}

/// 尽力解开 at-rest 信封凭据（`access_token` / `refresh_token` / `nickname`）。
///
/// 失败**只打日志、原样返回**：解锁是「锦上添花」，不该让刷新这个动作整体失败。
/// 没装客户端 / 客户端换了加密实现 / 取钥超时，都会退回「信封态」的老行为。
fn try_unlock(region: Region, account: Value) -> Value {
    if !crate::modules::at_rest::is_unlockable(&account) {
        return account;
    }
    match crate::modules::at_rest::unlock_account_for(region, &account) {
        Ok(Some(unlocked)) => unlocked,
        Ok(None) => account,
        Err(error) => {
            eprintln!("[at-rest] 信封凭据未解锁（{}）：{error}", error.code());
            account
        }
    }
}

/// 刷新失败是否属于「暂时性」：网络层错误（-1）/ HTTP 5xx 错误页（body 不可解析 ⇒
/// `http_request` 把 status 当 code）都**不能证明凭据坏了**。业务拒绝码（12153
/// invalid_grant、401/403）不在此列 —— 那些才是需要重新登录的信号。
///
/// 契约见 `config::http_request`：网络错误 `{"code": -1}`，HTTP 错误且 body 不可解析
/// `{"code": <status>}`，服务端业务响应则原样返回 body 的 `code`。
fn is_transient_refresh_failure(code: i64) -> bool {
    code < 0 || (500..=599).contains(&code)
}

/// 把一次刷新失败写进账号返回值；返回**是否落了** `needs_relogin`（保活三态判据）。
///
/// ★ 暂时性失败**只挂返回值**（`refresh_transient_error`），不动标记语义、不落盘临时字段；
///   业务拒绝码照旧落 `needs_relogin` + 原因。抽成纯函数是为了让「断网 / 5xx 不误标」
///   能被单测直接断言，不必起网络（issue #171）。
fn apply_refresh_failure(account: &mut Value, code: i64, message: &str) -> bool {
    let reason = format!("换取新凭据失败(code={code}): {message}");
    if is_transient_refresh_failure(code) {
        account["refresh_transient_error"] = json!(reason);
        false
    } else {
        account["needs_relogin"] = json!(true);
        account["needs_relogin_reason"] = json!(reason);
        true
    }
}

/// 保活单账号结果的三态判据：`transient` 优先于 `failed`（账号可能带着历史误标，
/// 但这一轮只是断网 / 5xx，不该再被记成「凭据被拒」）。抽成纯函数供单测直接断言。
fn refresh_result_status(fresh: &Value) -> &'static str {
    if fresh
        .get("refresh_transient_error")
        .and_then(|v| v.as_str())
        .is_some()
    {
        "transient"
    } else if fresh.get("needs_relogin").and_then(|v| v.as_bool()) == Some(true) {
        "failed"
    } else {
        "ok"
    }
}

/// 单账号刷新的**串行闸门**（2026-12-01 事故后加）。
///
/// ## 为什么必须有它（真实事故）
///
/// 上游的 refresh_token 是**一次性轮换**的：刷一次，旧的那枚立即被判
/// `invalid_grant: refresh token revoked`。而本应用有**多条**会刷新同一个账号的路径
/// ——启动状态、每日保活、额度查询遇 401、手动刷新。它们之间**没有任何互斥**：
/// [`crate::modules::risk_control::admit_platform_request`] 只做「最小间隔」限速，
/// 间隔一到第二路照样拿到许可。
///
/// 于是两路可能几乎同时拿着**同一枚旧 rt** 去刷：
///
/// ```text
/// A: POST refresh(rt_old) → 成功，上游把 rt_old 换成 rt_new
/// B: POST refresh(rt_old) → 上游判定「已用过的 rt 又被使用」⇒ 整族吊销
/// ```
///
/// 真正的杀伤来自第二点：B 不但自己失败，还会**把 A 刚拿到的 rt_new 一起作废**
/// （reuse detection 的作用域是令牌族）。结果是账号彻底不可用、只能重新登录。
///
/// ## 闸门怎么工作
///
/// 按 `region + 账号身份` 取一把异步互斥量：同一账号同一时刻**只有一个**刷新在飞。
/// 后来的那一路会等它做完，然后**重读账号库**拿到已经轮换过的 rt_new（见
/// [`freshest_account`]），于是它做的是**一次合法的轮换**，而不是复用旧令牌。
///
/// ⚠️ 闸门只是把「同一进程内的并发」收敛掉。**跨进程**（官方客户端自己也在轮换同一
/// 枚令牌）仍然会互相踩 —— 那种情况只能靠「以客户端为准、重新导入」来解决，
/// 不是本闸门能覆盖的，见 `docs/specs/` 中关于客户端登录态回捕的说明。
static ACCOUNT_REFRESH_GATES: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>,
> = std::sync::OnceLock::new();

/// 账号在账号库里的**稳定身份**（优先 `id`，回落 `uid`）。
///
/// 刷新、闸门、重读三处必须用同一个键，否则闸门形同虚设（A 用 id 加锁、
/// B 用 uid 加锁 ⇒ 两把不同的锁）。
fn account_identity(account: &Value) -> String {
    let id = account
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !id.is_empty() {
        return id.to_string();
    }
    account
        .get("uid")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

/// 取该账号的刷新闸门（不存在则创建）。
fn refresh_gate(region: Region, identity: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    let map = ACCOUNT_REFRESH_GATES
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let key = format!("{}:{}", region.as_str(), identity);
    let mut guard = map.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    guard
        .entry(key)
        .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

/// 令牌指纹：只用于**日志关联**，不可反推原文。
///
/// 取 `sha256` 前 8 个十六进制字符 —— 同一枚令牌在两条日志里指纹相同，
/// 不同令牌几乎必然不同，足够回答「这次用的是不是刚轮换掉的那一枚」。
fn token_fingerprint(token: &str) -> String {
    if token.trim().is_empty() {
        return "<empty>".to_string();
    }
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(token.as_bytes());
    digest[..4].iter().map(|b| format!("{b:02x}")).collect()
}

/// 重读账号库里**最新**的那条记录（拿不到就退回调用方给的快照）。
///
/// ★ 这是本修复的另一半：`refresh_account_token_for` 的 `account` 参数是调用方
/// 早先读出来的**快照**。若在它读到快照之后、真正发请求之前，另一条路径已经把
/// 令牌轮换掉了，那么快照里的 `refresh_token` 就是**已作废的那一枚** —— 拿它去刷
/// 必然触发上游的 reuse detection，把新令牌一起弄死。
///
/// 所以必须在**拿到闸门之后**重读一次。
///
/// 解 at-rest 信封的活交给调用方（本函数只负责「读最新」）——
/// `try_unlock` 可能要拉起客户端取钥，不该在两条路径上各做一遍。
fn freshest_account(region: Region, snapshot: &Value) -> Value {
    let identity = account_identity(snapshot);
    if identity.is_empty() {
        return snapshot.clone();
    }
    load_accounts_for(region)
        .into_iter()
        .find(|candidate| account_identity(candidate) == identity)
        .unwrap_or_else(|| snapshot.clone())
}

fn persist_refresh_result(region: Region, account: &mut Value, expected: &Value, on_disk: &Value) {
    if let Some(object) = account.as_object_mut() {
        object.remove("refresh_store_error");
    }
    if let Err(error) = update_refresh_result_if_unchanged_for(region, expected, on_disk) {
        account["refresh_store_error"] = json!(format!("续期结果未能保存到账号库：{error}"));
    }
}

/// 刷新单账号 token（POST `{billing_base}/v2/plugin/auth/token/refresh`），成功则落盘并返回新账号。
///
/// 刷新失败按「暂时性 / 凭据被拒」分流（见 [`apply_refresh_failure`]）：只有后者
/// 给账号标记 needs_relogin，避免网络抖动把健康账号判死、徽章一挂一整天（issue #171）。
///
/// ## 串行与重读（2026-12-01）
///
/// 进入临界区前先按账号取[闸门](ACCOUNT_REFRESH_GATES)，拿到后用
/// [`freshest_account`] 重读最新凭据。两者缺一不可：只重读不串行，两路仍会读到
/// 同一枚旧令牌；只串行不重读，等待者醒来后照旧用自己快照里的旧令牌。
///
/// ## 暂停自动任务的账号（issue #332）
///
/// `trigger == Automatic` 时，拿到闸门、重读最新记录**之后**再看一次
/// [`account::automation_paused`](crate::modules::account::automation_paused)：
/// 暂停账号直接原样返回。放在重读之后而不是入口，是因为用户可能在调用方读快照
/// **之后**才点「暂停自动任务」—— 只判快照就挡不住这条竞态。
pub async fn refresh_account_token_for(
    region: Region,
    account: Value,
    trigger: RefreshTrigger,
) -> Value {
    // 闸门键取**调用方快照**里的身份（此刻账号库可能还没写入该账号）。
    let identity = account_identity(&account);
    let gate = refresh_gate(region, &identity);
    let _serialized = gate.lock().await;

    // ★ 拿到闸门后重读：等待期间别人可能已经轮换过令牌。
    let mut account = freshest_account(region, &account);
    // ★ issue #332：自动链路遇到暂停账号立即短路 —— 不提交 refresh token、
    //   不落盘、不记凭据台账、也不触发客户端回捕，严格「后台自动化不再碰它」。
    if !trigger_allows_refresh(trigger, &account) {
        return account;
    }
    let refresh_snapshot = account.clone();

    // ★ 先解锁再判空：信封是**对象**，`as_str()` 取不到值。不先解锁就会把
    //   「已加密」当成「缺少 refresh token」——用户照着「去补导入」查也查不出东西
    //   （东西一直都在，只是解不开）。
    //
    //   解锁本身**不落盘**（见 `at_rest::unlock_account_for`）；明文能保住，是因为
    //   下面每条返回路径都会尝试将刷新结果更新到现有账号记录，而 `account`
    //   此刻已经是解锁后的值 —— 所以网络刷新失败也不会把解出来的明文丢掉。
    account = try_unlock(region, account);
    // ★ issue #313：刷新前先看本机客户端（WorkBuddy / CodeBuddy IDE / VS Code 扩展）
    //   是否已为同一 uid 轮换出更新一代。有就直接回捕并落盘，不再拿旧代 refresh_token 打上游
    //   （同机多端共用一条令牌族，任何一端多刷一次都可能触发 reuse detection → 12153）。
    if let Some(reconciled) = reconcile_latest_client_credentials_for(region, &account) {
        let mut reconciled = reconciled;
        let on_disk = reconciled.clone();
        persist_refresh_result(region, &mut reconciled, &refresh_snapshot, &on_disk);
        // issue #353：本机客户端代次回捕此前静默返回，运行日志看不到这条成功路径。
        let reconciled_uid = reconciled
            .get("uid")
            .and_then(Value::as_str)
            .unwrap_or("<no-uid>");
        crate::modules::runtime_log::info(
            "credential",
            format!(
                "账号 {reconciled_uid} 已从本机客户端回捕到更新一代凭据（region={}）",
                region.as_str()
            ),
        );
        return reconciled;
    }
    // ★ issue #317：已被上游吊销、且仍持有同一枚作废 rt 的账号，在退避窗口内不再拿
    //   同一枚旧 rt 反复打上游（现场为每 30 分钟重试一次、单账号 59~64 条 revoked）。
    //   退避只挂临时错误标记、不改写 needs_relogin 语义；令牌换掉或到期后自然放行。
    if let Some(until) = revocation_backoff_until(region, &account, now_ms()) {
        account["refresh_transient_error"] = json!(format!(
            "凭据已被服务端吊销，退避至 {} 后再试（同一枚 refresh_token 不再重复请求）",
            until
        ));
        return account;
    }
    let previous_access_token = account
        .get("access_token")
        .and_then(|value| value.as_str())
        .map(str::to_string);
    let rt = account
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_default();
    let account_id_owned = account
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if rt.is_empty() {
        account["needs_relogin"] = json!(true);
        // ★ 先问「是不是加密信封」，再问「是不是真的没有」：信封是**对象**，
        //   `as_str()` 取不到值，不先判就会把「已加密」报成「**缺少** refresh token」
        //   （2026-09-24 用户截图）。两类原因的可读文案与修法都不同，
        //   见 `account::envelope_refresh_error`。
        account["needs_relogin_reason"] = json!(envelope_refresh_error(&account)
            .unwrap_or_else(|| "缺少 refresh_token，无法换取新凭据，需重新登录".to_string()));
        let on_disk = account.clone();
        persist_refresh_result(region, &mut account, &refresh_snapshot, &on_disk);
        return account;
    }
    // ★ issue #335：官方 WorkBuddy 客户端正在运行、且登录的就是同一个 uid ⇒ 本轮
    //   不提交 refresh token。运行中的客户端只把当前代次放在内存里，BuddySwitch
    //   一旦轮换，它手上的旧代在下一个请求/续期时就被判失效 → 客户端主动 logout
    //   吊销整族（现象：刚登录的账号直接 401，随后「该账号的登录凭据被服务端拒绝」）。
    //   不落 needs_relogin、不记吊销退避：等客户端自己轮换（回捕新代）或退出（反向回写）。
    if client_owns_live_generation_for(region, &account) {
        account["refresh_transient_error"] = json!(
            "官方 WorkBuddy 客户端正在运行并登录同一账号，本轮不轮换 refresh token（避免旧代失效导致整族被吊销）；客户端刷新后会自动回捕新代"
        );
        return account;
    }
    let uid = account.get("uid").and_then(Value::as_str).unwrap_or("");
    // 供「凭据被拒」日志与凭据健康台账使用：`uid` 借用了 `account`，而下面要可变借用它。
    let uid_owned = if uid.is_empty() {
        "<no-uid>".to_string()
    } else {
        uid.to_string()
    };
    // 刷新前这枚 refresh-token 的指纹：吊销时用它区分「复用旧令牌」与「外部作废」。
    let rt_fp_before = token_fingerprint(&rt);
    let _risk_permit = match crate::modules::risk_control::admit_platform_request(
        "workbuddy",
        region.as_str(),
        uid,
    )
    .await
    {
        Ok(permit) => permit,
        Err(error) => {
            account["refresh_transient_error"] = json!(format!("风控准入拦截：{error}"));
            return account;
        }
    };

    let mut headers = build_auth_headers(&account);
    headers.insert("X-Refresh-Token".to_string(), rt.clone());
    // ⚠️ 本路径**不发** `X-Auth-Refresh-Source`，而 `upstream::refresh_token`
    // （server 侧同款实现）发 `workbuddy` —— 两处形态不一致，必有一端不像官方客户端。
    // 该头的取值本身也未定案（详见 `upstream::refresh_token` 里的长注释：
    // 本仓取值无出处，外部实测记录称官方客户端发 `plugin`）。
    //
    // 这里**刻意不动**：给一条正在正常工作的刷新请求加头，是收益未证的 wire 变更。
    // 要动就两端一起动，且先抓包。两处实现按仓库约定互指，见 `upstream::refresh_token`。
    let url = format!(
        "{}{WORKBUDDY_API_PREFIX}/auth/token/refresh",
        region_spec(region).billing_base
    );
    let resp = http_request(&url, "POST", Some(json!({})), Some(&headers)).await;
    let code = resp.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    let reason = resp
        .get("message")
        .or_else(|| resp.get("msg"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let _ = crate::modules::risk_control::record_platform_response(
        "workbuddy",
        region.as_str(),
        uid,
        code,
        reason,
    );
    if code != 0 && code != 200 {
        let message = resp
            .get("message")
            .or_else(|| resp.get("msg"))
            .and_then(|v| v.as_str())
            .unwrap_or("未知错误");
        let transient = !apply_refresh_failure(&mut account, code, message);
        // ★ issue #340：业务拒绝（12153 / 401 / 403）时，若该账号绑定了网页登录态，
        //   先用官方插件协议静默重登换发新令牌族；不走旧 refresh 端点，也不在这里提交
        //   已被拒绝的旧 refresh token。自动链路仍受 automationPausedAt 拦截。
        if !transient
            && matches!(code, 12153 | 401 | 403)
            && !account_id_owned.is_empty()
            && crate::modules::web_session::has_bound_session(region, &account_id_owned)
        {
            // ★ #340：静默重登属于自动动作，必须尊重 automationPausedAt —— 即使本次
            //   刷新来自网关 401 兜底（RefreshTrigger::Manual），也不得为暂停账号生成新会话族；
            //   用户显式点击「用网页登录态恢复」走 web_session::recover_account(manual=true)。
            match crate::modules::web_session::silent_relogin(region, &account, false).await {
                Ok(saved) => {
                    let healed = saved;
                    clear_revocation_backoff(region, &healed);
                    if uid_owned != "<no-uid>" {
                        let rt_fp_after = healed
                            .get("refresh_token")
                            .and_then(Value::as_str)
                            .map(token_fingerprint)
                            .unwrap_or_default();
                        credential_health::record_refresh_success(
                            "workbuddy",
                            region.as_str(),
                            &uid_owned,
                            Some(&rt_fp_before),
                            Some(&rt_fp_after),
                        );
                        if let Err(error) = crate::modules::risk_control::recover_platform_account(
                            "workbuddy",
                            region.as_str(),
                            &uid_owned,
                        ) {
                            crate::modules::runtime_log::warn(
                                "credential",
                                format!(
                                    "网页登录态恢复成功后解除账号暂停失败（{uid_owned}）：{error}"
                                ),
                            );
                        }
                    }
                    eprintln!(
                        "[refresh] 网页登录态静默重登成功 region={} account={} code={code}",
                        region.as_str(),
                        uid_owned
                    );
                    if cfg!(windows) && healed.get("refresh_store_error").is_none() {
                        let _ = crate::modules::codebuddy_cli::sync_windows_env_for_account(
                            &healed,
                            previous_access_token.as_deref(),
                        );
                    }
                    sync_fresh_credentials_to_client(region, &healed);
                    return healed;
                }
                Err(error) => {
                    let original = account
                        .get("needs_relogin_reason")
                        .and_then(Value::as_str)
                        .unwrap_or("凭据被服务端拒绝")
                        .to_string();
                    account["needs_relogin_reason"] =
                        json!(format!("{original}；网页登录态静默重登失败：{error}"));
                }
            }
        }
        // ★ 凭据被拒时必须留痕（2026-12-01 事故）：
        //
        // 那次事故里 6 个账号同时被上游判 `invalid_grant: refresh token revoked`，
        // 但**没有任何日志记下「这次用的是哪一枚令牌」**，于是无法回答那个唯一有用的
        // 问题：是我们自己拿旧令牌复用（reuse detection），还是官方客户端在另一处
        // 轮换掉了它？
        //
        // 现在把**指纹**打出来（`sha256` 前 8 位，不可反推原文）。下次再发生，
        // 只要比对「本次指纹」与「该账号上一次成功轮换后的指纹」，就能立刻定性：
        // 相同 ⇒ 我们复用了已作废的令牌；不同 ⇒ 是外部（客户端 / 上游）吊销。
        if !transient {
            // ★ issue #317：记入吊销退避，避免下一轮自动链路又拿同一枚旧 rt 打上游。
            mark_revocation_backoff(region, &account, &rt_fp_before, now_ms());
            eprintln!(
                "[refresh] 凭据被拒 region={} account={} code={code} rt_fp={} at_fp={} msg={}",
                region.as_str(),
                uid_owned,
                rt_fp_before,
                token_fingerprint(previous_access_token.as_deref().unwrap_or("")),
                message.chars().take(120).collect::<String>(),
            );
            // ★ issue #259：把「刷新成功 → 被吊销」的时间线落到凭据台账。
            //   台账只记账、不参与可用性判定；写入失败由模块自己吞掉并记运行日志。
            if uid_owned != "<no-uid>" {
                if let Some(insight) = credential_health::record_revocation(
                    "workbuddy",
                    region.as_str(),
                    &uid_owned,
                    Some(code),
                    Some(&rt_fp_before),
                    "refresh",
                    message,
                ) {
                    if insight.within_hours(24) {
                        let minutes = insight.ms_since_refresh.unwrap_or(0) / 60_000;
                        crate::modules::runtime_log::warn(
                            "credential",
                            format!(
                                "账号 {} 在刷新后 {} 分钟被上游吊销（判定：{}，code={code}）",
                                uid_owned, minutes, insight.verdict
                            ),
                        );
                    }
                }
            }
        }
        // 失败详情只挂返回值：落盘副本先摘掉临时字段；仍要 upsert，否则
        // `try_unlock` 解出的明文白解了（见函数头注释）。暂时性分支不动标记语义。
        let mut on_disk = account.clone();
        if transient {
            on_disk
                .as_object_mut()
                .unwrap()
                .remove("refresh_transient_error");
        }
        persist_refresh_result(region, &mut account, &refresh_snapshot, &on_disk);
        return account;
    }

    let data = resp.get("data").cloned().unwrap_or_else(|| json!({}));
    let new_at = data
        .get("accessToken")
        .and_then(|v| v.as_str())
        .or_else(|| data.get("access_token").and_then(|v| v.as_str()))
        .map(|s| s.to_string());
    let Some(new_at) = new_at else {
        account["needs_relogin"] = json!(true);
        account["needs_relogin_reason"] = json!("换取新凭据的响应缺少 accessToken");
        let on_disk = account.clone();
        persist_refresh_result(region, &mut account, &refresh_snapshot, &on_disk);
        return account;
    };

    account["access_token"] = json!(new_at);
    if let Some(new_rt) = data
        .get("refreshToken")
        .and_then(|v| v.as_str())
        .or_else(|| data.get("refresh_token").and_then(|v| v.as_str()))
    {
        account["refresh_token"] = json!(new_rt);
    }
    // 官方接口只返回相对 expiresIn（秒），需换算为绝对时间戳。
    // 缺字段或越界值都**不动** `expiresAt`（保留旧值），见 `sane_relative_seconds`。
    let new_exp = norm_ts(data.get("expiresAt").or_else(|| data.get("expires_at")));
    let new_exp = match new_exp {
        Some(v) => Some(v),
        None => sane_relative_seconds(data.get("expiresIn")).map(|e| now_ms() + e * 1000),
    };
    if let Some(v) = new_exp {
        account["expiresAt"] = json!(v);
    }
    let fallback_rt_exp = norm_ts(
        account
            .get("auth_raw")
            .and_then(|a| a.get("refreshExpiresAt")),
    );
    let mut new_rt_exp = norm_ts(
        data.get("refreshExpiresAt")
            .or_else(|| data.get("refresh_expires_at")),
    );
    if new_rt_exp.is_none() {
        new_rt_exp = fallback_rt_exp;
    }
    let new_rt_exp = match new_rt_exp {
        Some(v) => Some(v),
        None => sane_relative_seconds(data.get("refreshExpiresIn")).map(|e| now_ms() + e * 1000),
    };
    if let Some(v) = new_rt_exp {
        account["refreshExpiresAt"] = json!(v);
    }
    account["refreshedAt"] = json!(now_ms());
    let map = account.as_object_mut().unwrap();
    map.remove("needs_relogin");
    map.remove("needs_relogin_reason");
    // 成功时顺手清掉返回值上的临时字段，防止调用方复用返回值落盘时残留。
    map.remove("refresh_transient_error");
    // ★ issue #259：刷新成功是「账号凭据已恢复」的最强证据 ——
    //   1) 落一条 refreshOk 到凭据台账，供「刷新后多久被吊销」聚合；
    //   2) 清掉该账号可能存在的持久化暂停，否则重登后仍会被旧暂停
    //      挡在网关选号之外（表现是「重登了还说没有可用账号」）。
    if uid_owned != "<no-uid>" {
        let rt_fp_after = account
            .get("refresh_token")
            .and_then(Value::as_str)
            .map(token_fingerprint)
            .unwrap_or_default();
        credential_health::record_refresh_success(
            "workbuddy",
            region.as_str(),
            &uid_owned,
            Some(&rt_fp_before),
            Some(&rt_fp_after),
        );
        if let Err(error) = crate::modules::risk_control::recover_platform_account(
            "workbuddy",
            region.as_str(),
            &uid_owned,
        ) {
            crate::modules::runtime_log::warn(
                "credential",
                format!("换取新凭据成功后解除账号暂停失败（{uid_owned}）：{error}"),
            );
        }
    }
    // 凭据已恢复：清掉之前记的吊销退避。
    clear_revocation_backoff(region, &account);
    // issue #353：刷新成功此前只落台账、不写运行日志，成功链路在运行日志里不可见。
    if uid_owned != "<no-uid>" {
        crate::modules::runtime_log::info(
            "credential",
            format!(
                "账号 {uid_owned} 刷新凭据成功（region={}）",
                region.as_str()
            ),
        );
    }
    let on_disk = account.clone();
    persist_refresh_result(region, &mut account, &refresh_snapshot, &on_disk);
    // Windows 不执行 apiKeyHelper；当前 CLI 账号刷新后同步 settings env。
    // 同步失败不阻断 WorkBuddy 保活；状态接口会根据 settings 与账号库是否
    // 一致显示“待同步”，避免把认证配置错误混入账号数据。
    if cfg!(windows) && account.get("refresh_store_error").is_none() {
        let _ = crate::modules::codebuddy_cli::sync_windows_env_for_account(
            &account,
            previous_access_token.as_deref(),
        );
    }
    // ★ issue #313：轮换成功后，把新代凭据回写给未运行的官方客户端，避免客户端拿
    //   旧代刷新 401 后主动 logout 吊销整族。失败只告警，不阻断刷新。
    sync_fresh_credentials_to_client(region, &account);
    account
}

/// 惰性刷新（CN）：expiresAt 缺失或剩余 < lazy_refresh_hours 则刷新。返回最新账号。
pub async fn ensure_fresh_token(account: Value, cfg: &Value, trigger: RefreshTrigger) -> Value {
    ensure_fresh_token_for(Region::Cn, account, cfg, trigger).await
}

/// 按 region 惰性刷新：expiresAt 缺失或剩余 < lazy_refresh_hours 则刷新。
///
/// `trigger == Automatic` 时，暂停自动任务的账号**直接原样返回**（issue #332）：
/// 既不惰性换票，也不做 #317 的客户端代次回捕 —— 后台自动化不再碰它。
pub async fn ensure_fresh_token_for(
    region: Region,
    mut account: Value,
    cfg: &Value,
    trigger: RefreshTrigger,
) -> Value {
    // ★ issue #332：暂停账号在自动链路里连「只读回捕」都不做（回捕会落盘账号库）。
    if !trigger_allows_refresh(trigger, &account) {
        return account;
    }
    // ★ issue #317：已被上游吊销（needs_relogin）的账号，自动链路不再反复拿同一枚
    //   作废 refresh_token 去重试（那只会持续产生 12153 噪音）；只尝试从本机客户端
    //   回捕重新登录后的更新代次，没有就原样返回，等用户在界面上手动刷新 / 重新登录。
    if account.get("needs_relogin").and_then(Value::as_bool) == Some(true) {
        if let Some(reconciled) = reconcile_latest_client_credentials_for(region, &account) {
            let expected = account.clone();
            let mut reconciled = reconciled;
            let on_disk = reconciled.clone();
            persist_refresh_result(region, &mut reconciled, &expected, &on_disk);
            return reconciled;
        }
        return account;
    }
    let lazy_h = cfg
        .get("lazy_refresh_hours")
        .and_then(|v| v.as_i64())
        .unwrap_or(24);
    let exp = account.get("expiresAt").and_then(|v| v.as_i64());
    let stale = match exp {
        Some(e) => now_ms() >= e || e - now_ms() < lazy_h * 3600 * 1000,
        None => true,
    };
    let has_rt = !account
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .is_empty();
    if stale && has_rt {
        account = refresh_account_token_for(region, account, trigger).await;
    }
    account
}

/// 保活检查（CN）：每天由后台循环调用一次。
pub async fn run_keepalive_cycle() -> Value {
    run_keepalive_cycle_for(Region::Cn).await
}

/// 按 region 保活检查：每天由后台循环调用一次，默认（keepalive_days <= 0）无条件刷新
/// 全部带 refresh token 的账号；keepalive_days > 0 时仅刷新剩余不足该天数的账号。
///
/// 高频保活是为了避免官方服务端清理闲置的 refresh 会话——曾出现闲置数天后
/// 刷新返回 12153 invalid_grant（Session doesn't have required client）导致
/// 账号被迫重新登录。
pub async fn run_keepalive_cycle_for(region: Region) -> Value {
    run_keepalive_cycle_for_filtered(region, None).await
}

/// 带账号过滤的保活周期（issue #308：按账号独立抖动时只执行到点账号）。
pub async fn run_keepalive_cycle_for_filtered(
    region: Region,
    only: Option<&std::collections::HashSet<String>>,
) -> Value {
    let Some(_guard) = RunFlagGuard::try_acquire(keepalive_running_flag(region)) else {
        return json!({"skipped": "already_running"});
    };
    let cfg = load_checkin_config();
    let keep_days = cfg
        .get("keepalive_days")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let accounts = load_accounts_for(region);
    let total = accounts.len();
    let mut results: Vec<Value> = Vec::new();
    for mut acc in accounts {
        if !crate::modules::account::included_in_schedule_filter(&acc, only) {
            continue;
        }
        // issue #259：账号级「暂停自动任务」只拦后台轮次，不拦手动刷新。
        // ⚠️ 暂停期间不会保活，refresh-token 可能因闲置被上游作废 ——
        // 界面文案必须如实说明，不能让用户以为「暂停后随时回来都还能用」。
        if crate::modules::account::automation_paused(&acc) {
            results.push(json!({
                "email": crate::modules::account::account_display_name(&acc),
                "status": "paused",
                "error": Value::Null,
            }));
            continue;
        }
        // ★ issue #313：最小自动刷新间隔。启动补跑 / 每日保活都走这里，1 小时内重启
        //   3 次最多只刷新 1 次；否则频繁轮换 refresh_token 会与客户端互相踩成 12153。
        let now = now_ms();
        if recently_refreshed(&acc, now) {
            continue;
        }
        // 同 `refresh_account_token_for`：先解锁，再回捕客户端代次 / 判「有没有 refresh token」。
        let stored_snapshot = acc.clone();
        acc = try_unlock(region, acc);
        // ★ issue #313：账号库的代次可能落后于同机客户端（CodeBuddy IDE / VS Code 扩展 /
        //   WorkBuddy 客户端）。刷新前先回捕更新代次并落盘，跳过本次网络刷新。
        if let Some(reconciled) = reconcile_latest_client_credentials_for(region, &acc) {
            let mut reconciled = reconciled;
            let on_disk = reconciled.clone();
            persist_refresh_result(region, &mut reconciled, &stored_snapshot, &on_disk);
            let store_error = reconciled
                .get("refresh_store_error")
                .and_then(Value::as_str)
                .map(str::to_string);
            results.push(json!({
                "email": crate::modules::account::account_display_name(&reconciled),
                "status": if store_error.is_some() { "storage_error" } else { "reconciled" },
                "error": store_error,
            }));
            continue;
        }
        // ★ issue #317：已判定吊销（needs_relogin）的账号不再每天拿同一枚作废令牌重试；
        //   等用户手动刷新或本机客户端重新登录后由上面的回捕路径自动恢复。
        if acc.get("needs_relogin").and_then(Value::as_bool) == Some(true) {
            results.push(json!({
                "email": crate::modules::account::account_display_name(&acc),
                "status": "skipped",
                "error": acc.get("needs_relogin_reason").cloned().unwrap_or(Value::Null),
            }));
            continue;
        }
        let exp = acc.get("expiresAt").and_then(|v| v.as_i64());
        let stale = keep_days <= 0
            || match exp {
                Some(e) => now >= e || e - now < keep_days * 24 * 3600 * 1000,
                None => true,
            };
        if !stale {
            continue;
        }
        if acc
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .is_empty()
        {
            // 与 `refresh_account_token_for` 同一条判据：**信封 ≠ 缺失**。
            // 保活结果里的 `status` 也跟着分家 —— 它会被排程日志记下来，
            // 把信封记成 `missing_rt` 会让排障顺着「没导入进来」查错方向。
            let envelope = envelope_refresh_error(&acc);
            let reason = envelope
                .clone()
                .unwrap_or_else(|| "缺少 refresh_token，无法续期，需重新登录".to_string());
            // ★ 已带同一条标记的账号：链条没变，别每晚重写一次 accounts.json、
            //   也别往排程日志里塞一条长得一模一样的失败。标记与原因都没变才跳过；
            //   原因变了（例如「刷新失败」变成「信封解不开」）仍要落盘更新。
            //   有明文 refresh_token 的账号不在此列 —— 那类失败可能只是上游临时抖动，
            //   保活继续试，刷新成功时 `refresh_account_token_for` 会清掉标记。
            let already_flagged = acc.get("needs_relogin").and_then(|v| v.as_bool()) == Some(true)
                && acc.get("needs_relogin_reason").and_then(|v| v.as_str())
                    == Some(reason.as_str());
            if !already_flagged {
                acc["needs_relogin"] = json!(true);
                acc["needs_relogin_reason"] = json!(reason.clone());
                if let Err(error) =
                    update_refresh_result_if_unchanged_for(region, &stored_snapshot, &acc)
                {
                    acc["refresh_store_error"] =
                        json!(format!("续期状态未能保存到账号库：{error}"));
                }
            }
            let store_error = acc
                .get("refresh_store_error")
                .and_then(Value::as_str)
                .map(str::to_string);
            results.push(json!({
                "email": crate::modules::account::account_display_name(&acc),
                "status": if store_error.is_some() {
                    "storage_error"
                } else if already_flagged {
                    "skipped"
                } else if envelope.is_some() {
                    "envelope_rt"
                } else {
                    "missing_rt"
                },
                // 带上原因：排程日志里只看到 `envelope_rt` 是没法排障的，
                // 且这条与上面 `failed` 分支的字段形状保持一致。
                "error": store_error.unwrap_or(reason),
            }));
            continue;
        }
        let fresh = refresh_account_token_for(region, acc, RefreshTrigger::Automatic).await;
        // ★ 三态（issue #171）：暂时性失败优先于 `failed` —— 账号可能带着历史误标，
        //   但这一轮只是断网 / 5xx，不该再被记成「凭据被拒」。
        let transient = fresh
            .get("refresh_transient_error")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let failed = fresh.get("needs_relogin").and_then(|v| v.as_bool()) == Some(true);
        let store_error = fresh
            .get("refresh_store_error")
            .and_then(Value::as_str)
            .map(str::to_string);
        results.push(json!({
            "email": crate::modules::account::account_display_name(&fresh),
            "status": if store_error.is_some() { "storage_error" } else { refresh_result_status(&fresh) },
            "error": if let Some(reason) = store_error {
                Some(reason)
            } else if let Some(reason) = transient {
                Some(reason)
            } else if failed {
                fresh.get("needs_relogin_reason").and_then(|v| v.as_str()).map(|s| s.to_string())
            } else {
                None
            },
        }));
    }
    json!({"checked": total, "refreshed": results})
}

#[cfg(test)]
mod tests {
    // 测试串行锁（`lock_*()`）会被**故意**持有到用例结束：它防的是多个用例同时抢占
    // 同一个回调端口 / 全局状态。`#[tokio::test]` 默认是 current-thread 运行时，
    // 不存在「持锁跨线程唤醒」的风险；clippy 的 await_holding_lock 在这里是误报。
    #![allow(clippy::await_holding_lock)]
    use super::*;

    /// 触及保活全局状态的用例必须**串行**：`KEEPALIVE_RUNNING_CN` 是**进程级**全局标志，
    /// cargo test 默认并行时，一个用例持有它会让另一个拿到 `skipped/already_running`
    /// ——「单独跑必绿、全量随机红」的假失败（同 `checkin` 的既有处置）。
    static KEEPALIVE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn keepalive_lock() -> std::sync::MutexGuard<'static, ()> {
        // 吞掉中毒：单个用例 panic 不该连带其它用例全红。
        KEEPALIVE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// `expiresIn` 只接受「正数且不超过 10 年」；缺失、0、负数、荒谬大数一律拒绝。
    ///
    /// 拒绝的语义是**保留旧到期时间**（调用方只在 `Some` 时才写 `expiresAt`），
    /// 所以「拒绝」与「缺失」必须走同一条路 —— 若这里放行一个脏值，
    /// 面板上的有效期与倒计时会显示误导信息，而刷新本身是成功的，很难归因。
    #[test]
    fn relative_expiry_seconds_rejects_missing_and_out_of_range() {
        // 合法：正常时长
        assert_eq!(sane_relative_seconds(Some(&json!(3600))), Some(3600));
        assert_eq!(
            sane_relative_seconds(Some(&json!(60 * 86400))),
            Some(60 * 86400)
        );
        // 缺失 / 非数值形态
        assert_eq!(sane_relative_seconds(None), None);
        assert_eq!(
            sane_relative_seconds(Some(&json!("3600"))),
            None,
            "字符串不是合法秒数"
        );
        assert_eq!(
            sane_relative_seconds(Some(&json!(true))),
            None,
            "布尔不得当 1 用"
        );
        assert_eq!(sane_relative_seconds(Some(&json!(null))), None);
        // 越界：0 与负数会把 expiresAt 写到「此刻或过去」
        assert_eq!(sane_relative_seconds(Some(&json!(0))), None);
        assert_eq!(sane_relative_seconds(Some(&json!(-1))), None);
        assert_eq!(sane_relative_seconds(Some(&json!(-86400))), None);
        // 越界：荒谬大数会把有效期推到几百年后
        assert_eq!(
            sane_relative_seconds(Some(&json!(MAX_RELATIVE_EXPIRY_SECONDS))),
            None,
            "上界是开区间"
        );
        assert_eq!(sane_relative_seconds(Some(&json!(i64::MAX))), None);
        assert_eq!(
            sane_relative_seconds(Some(&json!(MAX_RELATIVE_EXPIRY_SECONDS - 1))),
            Some(MAX_RELATIVE_EXPIRY_SECONDS - 1)
        );
    }

    /// 保活运行标志必须按 region 独立（PRD G1）。
    ///
    /// 只断言「两个 `KEEPALIVE_RUNNING_*` 常量不同」是不够的——常量不同 ≠
    /// `keepalive_running_flag` 用对了常量。这里从两个角度钉住契约：
    /// ① 指针身份（纯断言，不碰状态）；② 获取语义（CN 持有时 Global 仍可获取）。
    ///
    /// 两版若共用一把标志，一版的保活周期会把另一版误报为 `skipped/already_running`。
    #[test]
    fn keepalive_running_flag_is_region_scoped() {
        let _lock = keepalive_lock();
        // ① 指针身份：同一 region 稳定返回同一把标志，跨 region 必须是不同对象。
        assert!(std::ptr::eq(
            keepalive_running_flag(Region::Cn),
            keepalive_running_flag(Region::Cn)
        ));
        assert!(std::ptr::eq(
            keepalive_running_flag(Region::Global),
            keepalive_running_flag(Region::Global)
        ));
        assert!(
            !std::ptr::eq(
                keepalive_running_flag(Region::Cn),
                keepalive_running_flag(Region::Global)
            ),
            "CN / Global 保活标志不得共用同一把锁"
        );

        // ② 获取语义：持有 CN 时 Global 仍能独立获取（跨版不互相阻塞）。
        // 守卫是 RAII 的，panic 展开时也会释放，不会给后续用例留下脏状态。
        let cn = RunFlagGuard::try_acquire(keepalive_running_flag(Region::Cn))
            .expect("CN 保活标志初始应为空闲");
        // CN 已持有：再取 CN 必须失败（同版互斥仍然有效）……
        assert!(RunFlagGuard::try_acquire(keepalive_running_flag(Region::Cn)).is_none());
        // ……但取 Global 必须成功（跨版不互相阻塞）。
        let global = RunFlagGuard::try_acquire(keepalive_running_flag(Region::Global));
        assert!(global.is_some(), "CN 保活进行中不应阻塞 Global 保活");

        drop(global);
        drop(cn);
        // 释放后应可重新获取。
        assert!(RunFlagGuard::try_acquire(keepalive_running_flag(Region::Cn)).is_some());
    }

    /// ★ 现场（2026-09-24 用户截图）：账号库里 `refresh_token` 是**加密信封对象**时，
    /// 刷新链路必须报「加密信封」，**不得**报「缺少 refresh token」。
    ///
    /// 该账号（Andev）库里 `refresh_token` / `refreshExpiresAt` 都在，`as_str()` 却取不到
    /// 值 ⇒ 旧实现走「取不到字符串 = 缺少」这条短路，用户看到
    /// 「Andev：需重新登录（缺少 refresh_token，无法换取新凭据）」—— 与事实相反，
    /// 用户照着「去补导入」查也查不出东西（东西一直都在，只是解不开）。
    ///
    /// 可证伪：把 `needs_relogin_reason` 改回字面量
    /// 「缺少 refresh_token，无法换取新凭据，需重新登录」，第 1、2 条断言立刻红。
    #[tokio::test]
    async fn envelope_refresh_token_reports_encrypted_not_missing() {
        // 本分支会 `upsert_account_for` 落盘 ⇒ 必须隔离 home，否则写真实账号库。
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-refresh-envelope-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        // 1) 信封 refresh_token（与用户账号库实测形态一致：access / refresh 都是信封）。
        let encrypted = json!({
            "id": "a1",
            "uid": "u1",
            "access_token": {"$wbEncrypted": 1, "envelope": "a"},
            "refresh_token": {"$wbEncrypted": 1, "envelope": "r"},
            "refreshExpiresAt": 1_795_431_563_919_i64,
        });
        // 账号需先存在于账号库中：刷新只更新已有记录，不复活已删除账号。
        crate::modules::account::save_accounts_for(Region::Cn, std::slice::from_ref(&encrypted))
            .expect("seed a1");
        let fresh = refresh_account_token_for(Region::Cn, encrypted, RefreshTrigger::Manual).await;
        assert_eq!(
            fresh["needs_relogin"],
            json!(true),
            "信封凭据不可用，仍须标记需重新登录"
        );
        let reason = fresh["needs_relogin_reason"].as_str().unwrap_or_default();
        assert!(reason.contains("加密信封"), "文案应可读：{reason}");
        assert!(
            !reason.contains("缺少"),
            "★ 不得把「已加密」报成「缺少」——这正是本次修复的缺陷形态：{reason}"
        );

        // 2) 阳性对照：**真缺失**（无 refresh_token 字段）仍报「缺少」，
        //    且不得串到信封文案上 —— 两类原因的修法不同，必须能分开。
        let missing = refresh_account_token_for(
            Region::Cn,
            json!({"id": "a2", "uid": "u2", "access_token": "AT"}),
            RefreshTrigger::Manual,
        )
        .await;
        let reason2 = missing["needs_relogin_reason"].as_str().unwrap_or_default();
        assert!(
            reason2.contains("缺少 refresh_token"),
            "真缺失应报「缺少」：{reason2}"
        );
        assert!(!reason2.contains("加密信封"), "真缺失不得报信封：{reason2}");

        // 3) 落盘的是**同一条**原因：界面读的是账号库，不是本次返回值。
        let saved = load_accounts_for(Region::Cn);
        let saved_a1 = saved
            .iter()
            .find(|a| a["id"] == json!("a1"))
            .expect("a1 应已落盘");
        assert!(
            saved_a1["needs_relogin_reason"]
                .as_str()
                .unwrap_or_default()
                .contains("加密信封"),
            "账号库里存的原因也必须是信封文案，否则界面仍显示旧文案：{}",
            saved_a1["needs_relogin_reason"]
        );
        // 4) 未在账号库中（如刷新期间已被用户删除）的 a2 不得被刷新写回复活。
        assert!(
            !saved.iter().any(|a| a["id"] == json!("a2")),
            "不在账号库中的 a2 不得被刷新写回复活"
        );

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 保活链路与刷新链路**同一条判据**：信封 refresh_token 报 `envelope_rt` + 信封文案，
    /// 不得报 `missing_rt` + 「缺少」。
    ///
    /// 可证伪：把保活分支里的 `envelope_refresh_error` 去掉（回到字面量），
    /// `status` 变回 `missing_rt`、`error` 变回「缺少 refresh token…」⇒ 三条断言全红。
    #[tokio::test]
    async fn keepalive_reports_envelope_rt_not_missing_rt() {
        let _lock = keepalive_lock();
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-keepalive-envelope-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        crate::modules::account::save_accounts_for(
            Region::Cn,
            &[json!({
                "id": "a1",
                "uid": "u1",
                // 信封本身是坏的（`-` 不在 base64 字母表里）⇒ 解锁会在**起子进程之前**
                // 就失败，于是这条用例既不依赖本机装没装客户端，也不发网络请求。
                "access_token": {"$wbEncrypted": 1, "envelope": "not-base64"},
                "refresh_token": {"$wbEncrypted": 1, "envelope": "not-base64"},
            })],
        )
        .expect("seed accounts");

        let out = run_keepalive_cycle_for(Region::Cn).await;
        let entry = out["refreshed"]
            .as_array()
            .and_then(|list| list.first())
            .cloned()
            .expect("应有保活结果");
        assert_eq!(
            entry["status"],
            json!("envelope_rt"),
            "信封必须与「真的没有」分档：{entry}"
        );
        let error = entry["error"].as_str().unwrap_or_default();
        assert!(error.contains("加密信封"), "文案应可读：{error}");
        assert!(
            !error.contains("缺少"),
            "★ 不得把「已加密」报成「缺少」：{error}"
        );

        // 落盘的原因也必须是信封文案（界面读的是账号库，不是本次返回值）。
        let saved = load_accounts_for(Region::Cn);
        let saved_reason = saved[0]["needs_relogin_reason"]
            .as_str()
            .unwrap_or_default();
        assert!(saved_reason.contains("加密信封"), "{saved_reason}");

        // 第二轮：标记与原因都没变 ⇒ 不再重复落盘，排程日志记 `skipped`。
        // 保活每天跑一次，同一个死账号不该每晚重写一遍 accounts.json。
        let out2 = run_keepalive_cycle_for(Region::Cn).await;
        let entry2 = out2["refreshed"]
            .as_array()
            .and_then(|list| list.first())
            .cloned()
            .expect("应有第二轮保活结果");
        assert_eq!(
            entry2["status"],
            json!("skipped"),
            "已标记的账号不该每晚重写一轮：{entry2}"
        );

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// issue #171：断网 / HTTP 5xx 错误页不能证明凭据坏了 ⇒ 不落 `needs_relogin`；
    /// 业务拒绝码（12153 / 401 / 403）仍要落标记；保活结果三态同时自证。
    #[test]
    fn transient_refresh_failures_do_not_flag_relogin() {
        for code in [-1, 500, 502, 503, 504] {
            assert!(is_transient_refresh_failure(code), "code={code} 应判暂时性");
            let mut acc = json!({ "id": "a1", "access_token": "at", "refresh_token": "rt" });
            let flagged = apply_refresh_failure(&mut acc, code, "boom");
            assert!(!flagged, "code={code} 不该落标记");
            assert!(
                acc.get("needs_relogin").is_none(),
                "code={code} 误标了：{acc}"
            );
            assert!(
                acc.get("refresh_transient_error")
                    .and_then(|v| v.as_str())
                    .is_some(),
                "code={code} 缺可读原因：{acc}"
            );
            assert_eq!(refresh_result_status(&acc), "transient");
        }
        for code in [401, 403, 12153] {
            assert!(
                !is_transient_refresh_failure(code),
                "code={code} 是业务拒绝"
            );
            let mut acc = json!({ "id": "a1", "access_token": "at", "refresh_token": "rt" });
            let flagged = apply_refresh_failure(&mut acc, code, "invalid_grant");
            assert!(flagged, "code={code} 应落标记");
            assert_eq!(acc["needs_relogin"], json!(true));
            assert_eq!(refresh_result_status(&acc), "failed");
        }
        assert_eq!(
            refresh_result_status(&json!({ "access_token": "new" })),
            "ok"
        );
        // 历史误标 + 本轮暂时性失败 ⇒ 仍报 transient，不冒充「凭据被拒」。
        let mut mixed = json!({ "needs_relogin": true });
        mixed["refresh_transient_error"] = json!("刷新暂时失败");
        assert_eq!(refresh_result_status(&mixed), "transient");
    }

    // ---------------------------------------------------------------------
    // 2026-12-01 事故后加：并发刷新不得复用已轮换的 refresh_token
    // ---------------------------------------------------------------------

    /// 闸门身份：优先 `id`，回落 `uid`；两处必须取到同一个键。
    ///
    /// 可证伪：若这里改成只看 `uid`，`id` 与 `uid` 混用时会各拿一把锁
    /// （A 用 id 加锁、B 用 uid 加锁）⇒ 并发照样发生，事故原样复现。
    #[test]
    fn account_identity_prefers_id_then_uid() {
        assert_eq!(
            account_identity(&json!({"id": "acc-1", "uid": "u-1"})),
            "acc-1"
        );
        // 没有 id ⇒ 回落 uid（老记录 / 手工构造的记录）
        assert_eq!(account_identity(&json!({"uid": "u-1"})), "u-1");
        // 空 id 不得当成身份
        assert_eq!(account_identity(&json!({"id": "  ", "uid": "u-2"})), "u-2");
        assert_eq!(account_identity(&json!({})), "");
    }

    /// 同一账号必须共用**同一把**锁；不同账号必须互不相干。
    ///
    /// 这是「并发刷新」这条事故链的第一环：如果同一账号拿到两把不同的锁，
    /// 后面的「重读最新令牌」也不会发生，两路仍会各拿旧令牌去刷。
    #[tokio::test]
    async fn refresh_gate_serializes_the_same_account_only() {
        let first = refresh_gate(Region::Cn, "acct-gate-1");
        let second = refresh_gate(Region::Cn, "acct-gate-1");
        let other = refresh_gate(Region::Cn, "acct-gate-2");

        let held = first.lock().await;
        // 同一身份 ⇒ 已上锁，拿不到。
        assert!(
            second.try_lock().is_err(),
            "同一账号的两次刷新必须串行（否则会用同一枚旧 refresh_token）"
        );
        // 不同身份 ⇒ 不受影响（串行只针对单账号，不能把全库刷新拖成一条队）。
        assert!(other.try_lock().is_ok(), "不同账号不该互相阻塞");

        drop(held);
        assert!(second.try_lock().is_ok(), "释放后必须立刻可再取");
    }

    /// ★ 核心不变式：刷新时必须用**账号库里的最新令牌**，而不是调用方的旧快照。
    ///
    /// 构造：库里是 `rt-NEW`，调用方快照是 `rt-OLD`（模拟「读快照之后、发请求之前
    /// 另一条路径已轮换」）。可证伪：若 `freshest_account` 改回直接用快照，
    /// 这条断言立刻红 —— 而那正是把 6 个账号刷死的那一步。
    #[test]
    fn freshest_account_prefers_store_over_stale_snapshot() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-freshest-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create isolated home");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        // 库里是最新的一枚
        crate::modules::account::upsert_account_for(
            Region::Cn,
            &json!({
                "id": "acc-fresh",
                "uid": "u-fresh",
                "access_token": "AT-NEW",
                "refresh_token": "RT-NEW",
            }),
        )
        .expect("seed account");

        // 调用方手里是刷新前的旧快照
        let stale = json!({
            "id": "acc-fresh",
            "uid": "u-fresh",
            "access_token": "AT-OLD",
            "refresh_token": "RT-OLD",
        });

        let picked = freshest_account(Region::Cn, &stale);
        assert_eq!(
            picked["refresh_token"], "RT-NEW",
            "必须用账号库里的最新 refresh_token（用旧的就是 reuse detection 的触发条件）"
        );
        assert_eq!(picked["access_token"], "AT-NEW");

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 库里没有这条记录时退回快照（新导入 / 尚未落盘的账号仍能刷新）。
    #[test]
    fn freshest_account_falls_back_to_snapshot_when_absent() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-freshest-miss-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create isolated home");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let snapshot = json!({"id": "acc-absent", "refresh_token": "RT-ONLY"});
        let picked = freshest_account(Region::Cn, &snapshot);
        assert_eq!(picked["refresh_token"], "RT-ONLY");

        // 身份为空的记录同样原样返回（不能把空串当键去匹配任意账号）。
        let anonymous = json!({"refresh_token": "RT-ANON"});
        assert_eq!(
            freshest_account(Region::Cn, &anonymous)["refresh_token"],
            "RT-ANON"
        );

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// issue #313：最小自动刷新间隔只拦「刚刷新过且令牌仍有效」的账号；
    /// 令牌真的过期时仍必须放行去刷新。
    #[test]
    fn recently_refreshed_guards_interval_but_not_expired_token() {
        let now = 1_800_000_000_000_i64;
        assert!(recently_refreshed(
            &json!({"refreshedAt": now - 3600_000, "expiresAt": now + 86_400_000}),
            now
        ));
        assert!(!recently_refreshed(
            &json!({"refreshedAt": now - 21 * 3600_000, "expiresAt": now + 86_400_000}),
            now
        ));
        assert!(!recently_refreshed(
            &json!({"refreshedAt": now - 3600_000, "expiresAt": now - 1}),
            now
        ));
        assert!(!recently_refreshed(
            &json!({"expiresAt": now + 86_400_000}),
            now
        ));
    }

    /// issue #313：客户端 secret 回捕必须按 uid 精确匹配，并解析出更新代次。
    #[test]
    fn client_secret_credential_matches_uid_only_and_reads_generation() {
        let secret = json!({
            "token": "AT-NEW",
            "refreshToken": "RT-NEW",
            "expiresAt": 4_000_000_000_000_i64,
            "accessToken": "u-1+AT-NEW",
            "account": {"uid": "u-1"},
            "auth": {"accessToken": "AT-NEW", "refreshToken": "RT-NEW", "expiresAt": 4_000_000_000_000_i64}
        })
        .to_string();
        let same =
            client_credential_from_secret(&secret, "u-1", "test").expect("匹配 uid 应解析成功");
        assert_eq!(same.access_token, "AT-NEW");
        assert_eq!(same.refresh_token, "RT-NEW");
        assert_eq!(same.expires_at, 4_000_000_000_000);
        assert!(
            client_credential_from_secret(&secret, "u-other", "test").is_none(),
            "uid 不匹配绝不能被回捕（否则会把别的账号凭据写进来）"
        );
    }

    /// issue #313：只有「到期更晚且令牌确实不同」的客户端代次才会被采纳；
    /// 采纳时清掉旧的 needs_relogin 标记并写 refreshedAt。
    #[test]
    fn adopt_newer_client_credential_only_upgrades() {
        let now = now_ms();
        let account = json!({
            "id": "a1",
            "uid": "u1",
            "access_token": "AT-OLD",
            "refresh_token": "RT-OLD",
            "expiresAt": now + 3600_000,
            "needs_relogin": true,
            "needs_relogin_reason": "旧标记"
        });
        let newer = ClientCredential {
            source: "test",
            access_token: "AT-NEW".to_string(),
            refresh_token: "RT-NEW".to_string(),
            expires_at: now + 86_400_000,
        };
        let adopted = adopt_newer_client_credential(&account, &newer).expect("更新代次应采纳");
        assert_eq!(adopted["access_token"], "AT-NEW");
        assert_eq!(adopted["refresh_token"], "RT-NEW");
        assert_eq!(adopted["expiresAt"], json!(now + 86_400_000));
        assert!(
            adopted.get("needs_relogin").is_none(),
            "回捕后应清掉旧吊销标记"
        );
        assert!(adopted.get("needs_relogin_reason").is_none());
        assert!(adopted.get("refreshedAt").and_then(Value::as_i64).is_some());

        let stale = ClientCredential {
            source: "test",
            access_token: "AT-OLDER".to_string(),
            refresh_token: "RT-OLDER".to_string(),
            expires_at: now + 1800_000,
        };
        assert!(
            adopt_newer_client_credential(&account, &stale).is_none(),
            "更早到期的代次不得覆盖账号库"
        );
        let same_tokens = ClientCredential {
            source: "test",
            access_token: "AT-OLD".to_string(),
            refresh_token: "RT-OLD".to_string(),
            expires_at: now + 86_400_000,
        };
        assert!(
            adopt_newer_client_credential(&account, &same_tokens).is_none(),
            "令牌相同就不是新一代，避免无意义改写"
        );
    }

    /// issue #313 / #317：保活轮次不得对刚刷新过的账号或已吊销账号重复发网络刷新。
    #[tokio::test]
    async fn keepalive_skips_recently_refreshed_and_revoked_accounts() {
        let _lock = keepalive_lock();
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-keepalive-skip-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);
        let now = now_ms();
        crate::modules::account::save_accounts_for(
            Region::Cn,
            &[
                json!({
                    "id": "recent",
                    "uid": "u-recent",
                    "access_token": "AT",
                    "refresh_token": "RT",
                    "expiresAt": now + 86_400_000,
                    "refreshedAt": now - 3600_000,
                }),
                json!({
                    "id": "revoked",
                    "uid": "u-revoked",
                    "access_token": "AT",
                    "refresh_token": "RT",
                    "expiresAt": now + 86_400_000,
                    "needs_relogin": true,
                    "needs_relogin_reason": "12153 吊销",
                }),
            ],
        )
        .expect("seed accounts");

        let out = run_keepalive_cycle_for(Region::Cn).await;
        let entries = out["refreshed"].as_array().cloned().unwrap_or_default();
        assert!(
            !entries.iter().any(|entry| entry["email"] == "recent"),
            "刚刷新过的账号不应再被保活刷新：{entries:?}"
        );
        let revoked = entries
            .iter()
            .find(|entry| entry["status"] == "skipped")
            .cloned()
            .expect("已吊销账号应被跳过");
        assert_eq!(revoked["error"], "12153 吊销");

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---------------------------------------------------------------------
    // issue #317：吊销退避台账
    // ---------------------------------------------------------------------

    /// 退避只对「同一枚作废 rt」生效：指纹未变且在窗口内 ⇒ 拦截；换了令牌或到期 ⇒ 放行。
    #[test]
    fn revocation_backoff_blocks_same_rt_but_allows_token_change_or_expiry() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-backoff-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let now = 1_800_000_000_000_i64;
        let account = json!({
            "id": "acc-backoff",
            "uid": "u-backoff",
            "refresh_token": "RT-REVOKED",
        });
        let fp = token_fingerprint("RT-REVOKED");
        mark_revocation_backoff(Region::Cn, &account, &fp, now);

        // 窗口内、同一枚 rt ⇒ 退避中。
        let until = revocation_backoff_until(Region::Cn, &account, now + 1000);
        assert!(until.is_some(), "同一枚作废 rt 在退避窗口内必须被拦截");

        // 客户端重登换了令牌 ⇒ 不再拦截。
        let mut rotated = account.clone();
        rotated["refresh_token"] = json!("RT-NEW");
        assert!(
            revocation_backoff_until(Region::Cn, &rotated, now + 1000).is_none(),
            "令牌换掉后不应再被旧退避拦住"
        );

        // 退避到期 ⇒ 放行（允许再试一次）。
        assert!(
            revocation_backoff_until(Region::Cn, &account, now + REVOCATION_BACKOFF_MS + 1)
                .is_none(),
            "退避窗口结束后必须放行"
        );

        // 刷新成功后清台账。
        clear_revocation_backoff(Region::Cn, &account);
        assert!(
            revocation_backoff_until(Region::Cn, &account, now + 1000).is_none(),
            "清退避后必须放行"
        );

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---------------------------------------------------------------------
    // issue #313：轮换成功后向未运行客户端的反方向回写
    // ---------------------------------------------------------------------

    /// 回写判定只认「同 uid + 旧代 rt」；异 uid、同代、无 uid 都不写。
    #[test]
    fn client_auth_needs_writeback_only_matches_same_uid_old_generation() {
        let account = json!({
            "uid": "u-1",
            "refresh_token": "RT-FRESH",
        });
        let same_old = json!({"uid": "u-1", "refresh_token": "RT-OLD"});
        let same_new = json!({"uid": "u-1", "refresh_token": "RT-FRESH"});
        let other = json!({"uid": "u-2", "refresh_token": "RT-OLD"});
        let no_uid = json!({"refresh_token": "RT-OLD"});

        assert!(client_auth_needs_writeback(&account, &same_old));
        assert!(
            !client_auth_needs_writeback(&account, &same_new),
            "已是新代 ⇒ 不写"
        );
        assert!(
            !client_auth_needs_writeback(&account, &other),
            "异 uid ⇒ 不写"
        );
        assert!(
            !client_auth_needs_writeback(&account, &no_uid),
            "无 uid ⇒ 不写"
        );
        assert!(
            !client_auth_needs_writeback(&json!({"refresh_token": "RT-FRESH"}), &same_old),
            "账号自身无 uid ⇒ 不写"
        );
    }

    /// ★ issue #335：客户端文件已是**更新一代**（expiresAt 更晚）时绝不回写。
    ///
    /// 只看「rt 不同」会把手里这一代写回去 = 让客户端回退到已被轮换的旧代，
    /// 它下一次续期即触发 reuse detection，整族令牌一起被吊销。
    #[test]
    fn client_auth_needs_writeback_refuses_to_downgrade_newer_client_generation() {
        let account = json!({
            "uid": "u-1",
            "refresh_token": "RT-FRESH",
            "expiresAt": 1_800_000_000_000_i64,
        });
        let older_client = json!({
            "uid": "u-1",
            "refresh_token": "RT-OLD",
            "expiresAt": 1_799_000_000_000_i64,
        });
        let newer_client = json!({
            "uid": "u-1",
            "refresh_token": "RT-CLIENT",
            "expiresAt": 1_801_000_000_000_i64,
        });
        assert!(
            client_auth_needs_writeback(&account, &older_client),
            "我方代次更新 ⇒ 回写"
        );
        assert!(
            !client_auth_needs_writeback(&account, &newer_client),
            "客户端代次更新 ⇒ 绝不回写降级"
        );
    }

    /// ★ issue #335：客户端运行中共生判定 —— 只认同一个 uid（空 uid / 无登录态不拦）。
    #[test]
    fn shares_client_account_matches_same_uid_only() {
        let account = json!({"uid": "u-1"});
        assert!(shares_client_account(
            &account,
            Some(&json!({"uid": "u-1"}))
        ));
        assert!(!shares_client_account(
            &account,
            Some(&json!({"uid": "u-2"}))
        ));
        assert!(!shares_client_account(&account, Some(&json!({}))));
        assert!(!shares_client_account(&account, None));
        assert!(!shares_client_account(
            &json!({"uid": ""}),
            Some(&json!({"uid": "u-1"}))
        ));
    }

    /// 令牌指纹：稳定、定长、不可反推；空令牌有独立标记。
    ///
    /// 它存在的意义只有一个 —— 让「这次用的是哪一枚令牌」在日志里可比对。
    #[test]
    fn token_fingerprint_is_stable_short_and_not_the_token_itself() {
        let a = token_fingerprint("refresh-token-A");
        let b = token_fingerprint("refresh-token-A");
        let c = token_fingerprint("refresh-token-B");
        assert_eq!(a, b, "同一枚令牌的指纹必须稳定");
        assert_ne!(a, c, "不同令牌的指纹必须不同");
        assert_eq!(a.len(), 8, "指纹应是 8 个十六进制字符");
        assert!(a.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert!(
            !a.contains("refresh"),
            "指纹不得包含原文片段（否则等于把凭据写进日志）"
        );
        assert_eq!(token_fingerprint(""), "<empty>");
        assert_eq!(token_fingerprint("   "), "<empty>");
    }

    // ---------------------------------------------------------------------
    // issue #332：暂停自动任务的账号，自动链路不得提交 refresh token
    // ---------------------------------------------------------------------

    /// 触发来源 × 暂停状态的真值表：只拦 Automatic，绝不拦 Manual。
    #[test]
    fn refresh_trigger_blocks_only_automatic_for_paused_accounts() {
        let paused = json!({"id": "p1", "automationPausedAt": 1_800_000_000_000_i64});
        let normal = json!({"id": "n1"});

        assert!(!trigger_allows_refresh(RefreshTrigger::Automatic, &paused));
        assert!(trigger_allows_refresh(RefreshTrigger::Manual, &paused));
        assert!(trigger_allows_refresh(RefreshTrigger::Automatic, &normal));
        assert!(trigger_allows_refresh(RefreshTrigger::Manual, &normal));
    }

    /// ★ issue #332：暂停账号的自动刷新（`RefreshTrigger::Automatic`）在拿到闸门、
    /// 重读账号库之后短路 —— 不提交 refresh token、不落 needs_relogin / refreshedAt、
    /// 不写凭据台账，返回原样的账号；`ensure_fresh_token_for` 同样直接原样返回。
    ///
    /// 用例特意把「调用方快照」（暂停之前读的，没有 `automationPausedAt`）与
    /// 「账号库」（已暂停）分开传：守卫必须在重读**之后**判，才挡得住
    /// 「读快照后才点暂停」的竞态。
    ///
    /// 可证伪：删掉 `refresh_account_token_for` / `ensure_fresh_token_for` 里的
    /// `trigger_allows_refresh` 短路，本用例会带着过期 `expiresAt` 与 `RT-OLD`
    /// 进入刷新链路（发网络请求）⇒ `access_token` 不再是 `AT-OLD` 或挂上
    /// `needs_relogin` / `refreshedAt` ⇒ 红。
    #[tokio::test]
    async fn automatic_refresh_skips_paused_account_after_reread() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-refresh-paused-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let stored_paused = json!({
            "id": "paused-auto",
            "uid": "uid-paused-auto",
            "access_token": "AT-OLD",
            "refresh_token": "RT-OLD",
            "expiresAt": 1_i64,
            "automationPausedAt": 1_800_000_000_000_i64,
        });
        crate::modules::account::save_accounts_for(
            Region::Cn,
            std::slice::from_ref(&stored_paused),
        )
        .expect("seed paused account");

        // 暂停之前的快照：没有 automationPausedAt（模拟「读快照后才点暂停」的竞态）。
        let stale_snapshot = json!({
            "id": "paused-auto",
            "uid": "uid-paused-auto",
            "access_token": "AT-OLD",
            "refresh_token": "RT-OLD",
            "expiresAt": 1_i64,
        });

        // 1) 直接刷新：Automatic 必须按「库里重读后的最新记录」判 pause。
        let fresh = refresh_account_token_for(
            Region::Cn,
            stale_snapshot.clone(),
            RefreshTrigger::Automatic,
        )
        .await;
        assert_eq!(
            fresh["access_token"],
            json!("AT-OLD"),
            "自动链路不得提交暂停账号的 refresh token：{fresh}"
        );
        assert_eq!(fresh["refresh_token"], json!("RT-OLD"), "不得换票：{fresh}");
        assert!(
            fresh.get("refreshedAt").is_none(),
            "短路时不得落 refreshedAt：{fresh}"
        );
        assert!(
            fresh.get("needs_relogin").is_none(),
            "短路时不得落 needs_relogin：{fresh}"
        );

        // 2) 惰性刷新：过期 token 也不换票，直接原样返回。
        let cfg = json!({});
        let ensured = ensure_fresh_token_for(
            Region::Cn,
            stored_paused.clone(),
            &cfg,
            RefreshTrigger::Automatic,
        )
        .await;
        assert_eq!(
            ensured["access_token"],
            json!("AT-OLD"),
            "惰性刷新对暂停账号必须原样返回：{ensured}"
        );
        assert_eq!(ensured["refresh_token"], json!("RT-OLD"));

        // 账号库与凭据台账：全程未被写。
        let stored = crate::modules::account::find_account_for(Region::Cn, "paused-auto")
            .expect("账号仍在库中");
        assert_eq!(
            stored["access_token"],
            json!("AT-OLD"),
            "账号库不得被改写：{stored}"
        );
        assert_eq!(
            stored["refresh_token"],
            json!("RT-OLD"),
            "账号库不得被改写：{stored}"
        );
        assert!(stored.get("refreshedAt").is_none());
        assert!(stored.get("needs_relogin").is_none());
        let health = crate::modules::config::store_dir().join("credential_health.json");
        assert!(
            !health.exists(),
            "暂停账号不得产生凭据台账事件：{}",
            health.display()
        );

        // 3) 阳性对照：Manual 触发不受 pause 约束（#259 的设计意图：手动刷新 / 手动签到）。
        //    用库里不存在的暂停快照 + 无 refresh_token 走纯本地判缺分支（不碰网络）：
        //    若 Manual 也被 pause 拦下，就不会挂上 needs_relogin。
        let manual_paused = json!({
            "id": "paused-manual",
            "uid": "uid-paused-manual",
            "access_token": "AT",
            "automationPausedAt": 1_800_000_000_000_i64,
        });
        let manual =
            refresh_account_token_for(Region::Cn, manual_paused.clone(), RefreshTrigger::Manual)
                .await;
        assert_eq!(
            manual["needs_relogin"],
            json!(true),
            "Manual 触发必须不受 pause 约束，仍走正常刷新链路：{manual}"
        );

        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
