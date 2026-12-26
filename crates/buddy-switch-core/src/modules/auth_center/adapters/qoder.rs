//! Qoder 授权中心 adapter：融合 [`crate::modules::qoder`] 既有实现，不重写其协议。
//!
//! - **登录**：设备流（PKCE S256）。发起 / 轮询分别薄包装
//!   [`qoder::oauth::login_start_for`] / [`qoder::oauth::login_poll_for`]；
//!   成功后从脱敏 `account_view` 取 `uid`，再到账号库回读 [`RawAccount`]。
//! - **收录**：读本机当前登录（CLI / 桌面两处来源的 `current_uid`），回账号库取凭据。
//! - **切换**：把账号凭据写回官方客户端的 **CLI** 槽（`QoderProgram::Cli`）；
//!   客户端在跑时 qoder 模块的守卫会拒绝，这里把「正在运行」错误改写成 `app_running:` 前缀。
//! - **额度**：复用既有异步入口 [`qoder::api::quota_usage`] / [`qoder::api::user_plan`]，
//!   它们内部走自己的 reqwest 客户端与风控准入；本 adapter 只做阻塞桥接与结构映射。
//!
//! ## 阻塞桥接纪律
//!
//! 与 [`super::super::http::ReqwestTransport`] 同一条纪律：异步函数在**独立 OS 线程 +
//! 单线程 current_thread runtime** 上 `block_on`，绝不在已有 tokio runtime 内直接阻塞
//! （避免 "Cannot start a runtime from within a runtime"）。

use std::future::Future;

use serde_json::{json, Value};

use super::{int_field, now_ms, str_field, NativeAccount, SwitchOutcome};
use crate::modules::auth_center::http::HttpTransport;
use crate::modules::qoder::account::{self, RawAccount};
use crate::modules::qoder::profile;
use crate::modules::qoder::region::QoderRegion;
use crate::modules::qoder::switch::QoderProgram;
use crate::modules::upstream_accounts::{
    AccountIdentity, AccountQuotaCache, AccountQuotaCredits, AccountQuotaWindow,
};

/// 设备流发起结果（对外形状对齐 `login_start_for` 返回的 `{loginId, verificationUri, expiresIn}`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QoderLoginStart {
    /// 授权页地址（用户在浏览器里完成确认）。
    pub url: String,
    /// 登录会话 id（轮询时回传）。
    pub login_id: String,
    /// 有效期（秒）。
    pub expires_in_secs: i64,
}

/// 设备流轮询结果。
///
/// 不派生 `Clone` / `Debug`：[`NativeAccount`] 未实现这些 trait；轮询结果由上层按分支消费。
pub enum QoderPoll {
    /// 尚未授权，继续轮询。
    Pending,
    /// 上游要求放慢轮询（qoder 现有协议未单独下发此态，预留）。
    SlowDown,
    /// 会话已过期 / 超时。
    Expired,
    /// 拒绝（账号不存在 / 不匹配 / 入库失败等）。
    Denied(String),
    /// 授权成功，落账账号。
    Done { account: Box<NativeAccount> },
}

// ─────────────────────────── 区域解析（纯函数） ───────────────────────────

/// 把作用域串（`qoder-cn` / `qoder-global` …）归一到区域标识；含 `global` 即国际版，否则国内版。
pub fn region_from_scope(scope: &str) -> &'static str {
    if scope.to_ascii_lowercase().contains("global") {
        "global"
    } else {
        "cn"
    }
}

/// 宽容解析区域：`cn` / `global`（大小写容忍），认不出回落国内版（缺省语义与
/// [`QoderRegion::default`] 一致）。
fn parse_region(raw: &str) -> QoderRegion {
    QoderRegion::parse(raw).unwrap_or(QoderRegion::Cn)
}

// ─────────────────────────── 阻塞桥接 ───────────────────────────

/// 在独立 OS 线程 + current_thread runtime 上跑一个异步任务（不在已有 runtime 内阻塞）。
fn block_on<F, T>(factory: impl FnOnce() -> F + Send + 'static) -> Result<T, String>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let handle = std::thread::Builder::new()
        .name("auth-center-qoder".to_string())
        .spawn(move || -> Result<T, String> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| format!("初始化 Qoder 运行时失败: {error}"))?;
            Ok(runtime.block_on(factory()))
        })
        .map_err(|error| format!("启动 Qoder 线程失败: {error}"))?;
    match handle.join() {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error),
        Err(_) => Err("Qoder 轮询线程异常退出".to_string()),
    }
}

// ─────────────────────────── 登录发起 ───────────────────────────

/// 发起设备流登录：返回授权页地址与会话 id。
///
/// 同步阻塞调用 [`qoder::oauth::login_start_for`]（独立线程桥接，见模块头）。
pub fn login_start(region: &str) -> Result<QoderLoginStart, String> {
    let region = parse_region(region);
    let value = block_on(move || async move {
        crate::modules::qoder::oauth::login_start_for(region).await
    })?;
    match value {
        Ok(value) => parse_login_start_value(&value),
        Err(error) => Err(error),
    }
}

/// 从 `login_start_for` 的返回值解析 [`QoderLoginStart`]（纯函数，可单测）。
pub fn parse_login_start_value(value: &Value) -> Result<QoderLoginStart, String> {
    let url = str_field(value, "verificationUri").ok_or("缺少 verificationUri")?;
    let login_id = str_field(value, "loginId").ok_or("缺少 loginId")?;
    let expires_in_secs = int_field(value, "expiresIn").unwrap_or(0);
    Ok(QoderLoginStart {
        url,
        login_id,
        expires_in_secs,
    })
}

// ─────────────────────────── 登录轮询 ───────────────────────────

/// 轮询一次设备流。
///
/// 同步阻塞调用 [`qoder::oauth::login_poll_for`]。`done:false` → 待授权；
/// `done:true + error`：超时归 [`QoderPoll::Expired`]，其余归 [`QoderPoll::Denied`]；
/// 成功后从脱敏 `result` 取 `uid`，回账号库构造 [`NativeAccount`]。
pub fn login_poll(region: &str, login_id: &str) -> QoderPoll {
    let region = parse_region(region);
    let login_id = login_id.to_string();
    let value = match block_on(move || async move {
        crate::modules::qoder::oauth::login_poll_for(region, &login_id).await
    }) {
        Ok(value) => value,
        Err(error) => return QoderPoll::Denied(error),
    };

    if value.get("done").and_then(Value::as_bool) != Some(true) {
        return QoderPoll::Pending;
    }

    if let Some(error) = str_field(&value, "error") {
        if error.contains("超时") {
            return QoderPoll::Expired;
        }
        return QoderPoll::Denied(error);
    }

    let Some(result) = value.get("result") else {
        return QoderPoll::Denied("登录响应缺少 result".to_string());
    };
    let uid = result
        .get("uid")
        .and_then(Value::as_str)
        .or_else(|| result.get("id").and_then(Value::as_str))
        .unwrap_or_default();
    let uid = uid.trim();
    if uid.is_empty() {
        return QoderPoll::Denied("登录响应缺少 uid".to_string());
    }

    match collect_native_for(region.as_str(), uid) {
        Ok(account) => QoderPoll::Done {
            account: Box::new(account),
        },
        Err(error) => QoderPoll::Denied(error),
    }
}

// ─────────────────────────── 本机收录 ───────────────────────────

/// 读本机当前登录的账号（CN 优先，见注册表 `account_scopes`：`qoder-cn` 在前）。
///
/// 先按区域取当前登录 uid（桌面优先、CLI 兜底），再回账号库取 [`RawAccount`]；
/// 两处来源都读不到登录态 ⇒ `Ok(None)`。
pub fn collect_native() -> Result<Option<NativeAccount>, String> {
    for region in [QoderRegion::Cn, QoderRegion::Global] {
        let Some(uid) = current_native_uid(region) else {
            continue;
        };
        // 既有 qoder 导入入口：把本机凭据同步进账号库（幂等；best-effort，失败不阻断读取）。
        let _ = profile::import_from_local_for(region);
        let Some(raw) = account::find_account_for(region, &uid) else {
            continue;
        };
        return Ok(Some(native_from_raw(region.as_str(), &raw, true)));
    }
    Ok(None)
}

/// 按 `region + uid` 从账号库取一条账号，构造 [`NativeAccount`]。
pub fn collect_native_for(region: &str, uid: &str) -> Result<NativeAccount, String> {
    let region = parse_region(region);
    let uid = uid.trim();
    let raw = account::find_account_for(region, uid).ok_or_else(|| {
        format!("未找到账号 {uid}（区域 {}）。", region.as_str())
    })?;
    let in_use = current_native_uid(region)
        .map(|current| current == uid)
        .unwrap_or(false);
    Ok(native_from_raw(region.as_str(), &raw, in_use))
}

/// 当前本机登录 uid（桌面优先，CLI 兜底；读不到 ⇒ `None`）。
fn current_native_uid(region: QoderRegion) -> Option<String> {
    profile::current_uid_for(region, profile::KIND_DESKTOP)
        .or_else(|| profile::current_uid_for(region, profile::KIND_CLI))
}

/// 把 [`RawAccount`] 映射成授权中心 [`NativeAccount`]（纯结构转换，离线可测）。
///
/// - `credential` = access token（无可用令牌时空串，snapshot 允许空凭据）；
/// - `refresh_credential` = refresh token；
/// - 信封只密封 `kind / region / uid`，**不回传任何令牌明文**。
pub fn native_from_raw(region: &str, raw: &RawAccount, in_use: bool) -> NativeAccount {
    let region = match region {
        "global" => "global",
        _ => "cn",
    };
    let nickname = raw
        .nickname
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty());
    // 账号名与 login 保持一致：有昵称用昵称，否则用完整 uid（不做截断，避免不同账号撞名被 upsert 合并）。
    let name = match nickname {
        Some(nick) => nick.to_string(),
        None => {
            let uid = raw.uid.trim();
            if uid.is_empty() {
                account::display_name(raw)
            } else {
                uid.to_string()
            }
        }
    };
    let login = name.clone();

    let identity = AccountIdentity {
        login: Some(login),
        plan: None,
        org: Some(raw.uid.clone()),
        edition: Some(region.to_string()),
    };
    let credential = raw
        .access_token
        .clone()
        .filter(|token| !token.trim().is_empty())
        .unwrap_or_default();
    let refresh_credential = raw
        .refresh_token
        .clone()
        .filter(|token| !token.trim().is_empty());
    let envelope = json!({
        "kind": "qoder-snapshot",
        "region": region,
        "uid": raw.uid,
    });

    NativeAccount {
        name,
        identity,
        credential,
        refresh_credential,
        envelope,
        expires_at: raw.expires_at,
        native_slot: Some("file-set"),
        in_use,
        credential_kind: "snapshot",
        secret_kind: "qoder-snapshot",
    }
}

// ─────────────────────────── 原生槽切换 ───────────────────────────

/// 把指定账号的凭据写回官方客户端登录态。
///
/// 程序位固定选 [`QoderProgram::Cli`]：授权中心这条线写 **CLI** 槽。
/// qoder 模块的进程守卫在客户端运行时拒绝写回；其错误文案含「正在运行」，
/// 这里改写成 `app_running:` 前缀（上层据此置 `appRunning: true`）。
///
/// 返回值无需重启：CLI 凭据文件由 CLI 下次启动读取，写回即生效。
pub fn switch_native(_account_id: &str, envelope: &Value) -> Result<SwitchOutcome, String> {
    let region_raw = envelope.get("region").and_then(Value::as_str).unwrap_or("cn");
    let region = parse_region(region_raw);
    let uid = envelope
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| "切换凭据缺少 uid".to_string())?;

    match account::find_account_for(region, uid) {
        Some(_) => {}
        None => return Err(format!("未找到账号 {uid}（区域 {}）。", region.as_str())),
    }

    match crate::modules::qoder::switch::switch_account_for(region, QoderProgram::Cli, uid) {
        Ok(_) => Ok(SwitchOutcome {
            requires_restart: false,
        }),
        Err(error) if error.contains("正在运行") => Err(format!("app_running: {error}")),
        Err(error) => Err(error),
    }
}

// ─────────────────────────── 额度刷新 ───────────────────────────

/// 刷新额度缓存。
///
/// 复用 qoder 模块既有异步入口 [`qoder::api::quota_usage`] / [`qoder::api::user_plan`]
/// （内部自己发请求、走风控准入；本 adapter 只做阻塞桥接与结构映射）。令牌从账号库
/// 按 `envelope.region + envelope.uid` 回读，信封本身不存令牌。
///
/// `transport` 参数按授权中心 adapter 契约保留；Qoder 额度走模块自有客户端，未使用它。
pub fn quota_refresh(
    _transport: &dyn HttpTransport,
    envelope: &Value,
) -> Result<AccountQuotaCache, String> {
    let region_raw = envelope.get("region").and_then(Value::as_str).unwrap_or("cn");
    let region = parse_region(region_raw);
    let uid = envelope
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| "额度凭据缺少 uid".to_string())?
        .to_string();

    let raw = account::find_account_for(region, &uid).ok_or_else(|| {
        format!("未在 Qoder 账号库找到账号 {uid}（区域 {}）。", region.as_str())
    })?;
    let access = raw
        .access_token
        .as_deref()
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| format!("账号 {uid} 没有可调用的 access token。"))?;
    let access = access.to_string();

    let quota = {
        let uid = uid.clone();
        let access = access.clone();
        block_on(move || async move {
            crate::modules::qoder::api::quota_usage(region, &uid, &access).await
        })??
    };

    let plan = block_on(move || async move {
        crate::modules::qoder::api::user_plan(region, &uid, &access).await
    })
    .ok()
    .and_then(|inner| inner.ok())
    .and_then(|payload| {
        payload
            .get("planName")
            .or_else(|| payload.get("name"))
            .and_then(Value::as_str)
            .map(str::to_string)
    });

    let remaining = quota.remaining as f64;
    let used = quota.used as f64;
    let total = quota.total as f64;

    Ok(AccountQuotaCache {
        plan,
        windows: vec![AccountQuotaWindow {
            id: "quota".into(),
            used: Some(used),
            limit: Some(total),
            reset_at: None,
            label: Some("Qoder 额度".into()),
        }],
        credits: Some(AccountQuotaCredits {
            balance: Some(remaining),
            used: Some(used),
            remaining: Some(remaining),
            unlimited: false,
            reset_credits: None,
        }),
        balance: Some(remaining),
        fetched_at: Some(now_ms()),
        source: Some("qoder".to_string()),
        last_error: None,
    })
}

// ─────────────────────────── 离线单测（不联网） ───────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn region_from_scope_maps_global_and_defaults_cn() {
        assert_eq!(region_from_scope("qoder-global"), "global");
        assert_eq!(region_from_scope("QODER-GLOBAL"), "global");
        assert_eq!(region_from_scope("qoder-cn"), "cn");
        assert_eq!(region_from_scope(""), "cn");
        assert_eq!(region_from_scope("qoder"), "cn");
    }

    #[test]
    fn parse_login_start_value_reads_all_fields() {
        let value = json!({
            "loginId": "qoder_abc123",
            "verificationUri": "https://qoder.com.cn/device/selectAccounts?challenge=x",
            "expiresIn": 600,
        });
        let start = parse_login_start_value(&value).expect("应解析成功");
        assert_eq!(start.login_id, "qoder_abc123");
        assert!(start.url.starts_with("https://qoder.com.cn/"));
        assert_eq!(start.expires_in_secs, 600);
    }

    #[test]
    fn parse_login_start_value_accepts_expires_in_as_string() {
        let value = json!({
            "loginId": "qoder_s",
            "verificationUri": "https://qoder.com/device/selectAccounts",
            "expiresIn": "300",
        });
        let start = parse_login_start_value(&value).expect("字段类型容忍");
        assert_eq!(start.expires_in_secs, 300);
    }

    #[test]
    fn parse_login_start_value_rejects_missing_required_fields() {
        // 缺 verificationUri。
        assert!(parse_login_start_value(&json!({ "loginId": "x" })).is_err());
        // 缺 loginId。
        assert!(parse_login_start_value(&json!({ "verificationUri": "https://x" })).is_err());
        // 缺 expiresIn 回落 0，不报错。
        let start = parse_login_start_value(&json!({
            "loginId": "x",
            "verificationUri": "https://x"
        }))
        .expect("expiresIn 可选");
        assert_eq!(start.expires_in_secs, 0);
    }

    #[test]
    fn native_from_raw_maps_fields_and_keeps_envelope_secret_free() {
        let raw = RawAccount {
            uid: "uid-1234567890".into(),
            nickname: Some("昵称甲".into()),
            domain: "qoder.com.cn".into(),
            access_token: Some("dt-secret-1".into()),
            refresh_token: Some("drt-secret-1".into()),
            expires_at: Some(1_800_000_000_000),
            ..Default::default()
        };
        let account = native_from_raw("cn", &raw, true);

        assert_eq!(account.name, "昵称甲");
        assert_eq!(account.identity.login.as_deref(), Some("昵称甲"));
        assert_eq!(account.identity.org.as_deref(), Some("uid-1234567890"));
        assert_eq!(account.identity.edition.as_deref(), Some("cn"));
        assert_eq!(account.credential, "dt-secret-1");
        assert_eq!(account.refresh_credential.as_deref(), Some("drt-secret-1"));
        assert_eq!(account.expires_at, Some(1_800_000_000_000));
        assert_eq!(account.native_slot, Some("file-set"));
        assert!(account.in_use);
        assert_eq!(account.credential_kind, "snapshot");
        assert_eq!(account.secret_kind, "qoder-snapshot");

        assert_eq!(account.envelope["kind"], "qoder-snapshot");
        assert_eq!(account.envelope["region"], "cn");
        assert_eq!(account.envelope["uid"], "uid-1234567890");
        // 信封与脱敏视图不得回传令牌明文。
        let envelope_text = serde_json::to_string(&account.envelope).unwrap();
        assert!(!envelope_text.contains("dt-secret-1"));
        assert!(!envelope_text.contains("drt-secret-1"));
    }

    #[test]
    fn native_from_raw_falls_back_to_uid_without_nickname() {
        let raw = RawAccount {
            uid: "uid-abcdef".into(),
            domain: "qoder.com".into(),
            ..Default::default()
        };
        let account = native_from_raw("global", &raw, false);
        assert_eq!(account.name, "uid-abcdef");
        assert_eq!(account.identity.login.as_deref(), Some("uid-abcdef"));
        assert_eq!(account.identity.edition.as_deref(), Some("global"));
        assert_eq!(account.credential, "");
        assert!(account.refresh_credential.is_none());
        assert!(!account.in_use);
    }

    // ───────────────────── 离线端到端（本地 mock，不联网） ─────────────────────
    //
    // qoder 的 login_start / poll / switch / quota 走 `crate::modules::qoder` 自有 HTTP
    // 客户端（不经过可注入的 `HttpTransport`），这里通过 qoder 模块的 `cfg(test)` 挂载点
    // （`qoder::test_support`）把 openapi 基址指向本地 axum mock、把进程守卫探测覆盖成
    // 「未运行」，在隔离 home 下把整条链路离线跑通。

    use crate::modules::auth_center::http::FakeTransport;
    use crate::modules::config::HomeOverrideGuard;
    use std::path::PathBuf;

    /// 隔离环境：`BUDDY_SWITCH_HOME` 与 `APPDATA` 都指向临时目录（drop 时还原）。
    ///
    /// `APPDATA` 也必须隔离：`qoder::paths::roaming_dir` 读它（不受 `BUDDY_SWITCH_HOME`
    /// 约束），不隔离就会读到真机桌面端凭据，让 `in_use` 断言随本机状态漂移。
    struct IsolatedEnv {
        _home: HomeOverrideGuard,
        home: PathBuf,
        appdata: PathBuf,
        previous_appdata: Option<std::ffi::OsString>,
        /// 最后声明 → 最后释放：先还原 env、清临时目录，再放掉跨模块测试锁。
        _env_lock: std::sync::MutexGuard<'static, ()>,
    }

    impl IsolatedEnv {
        fn new(tag: &str) -> Self {
            let env_lock = super::super::env_test_lock();
            let root = std::env::temp_dir().join(format!(
                "buddy-switch-qoder-{tag}-{}",
                uuid::Uuid::new_v4().simple()
            ));
            let home = root.join("home");
            let appdata = root.join("appdata");
            std::fs::create_dir_all(&home).expect("create isolated home");
            std::fs::create_dir_all(&appdata).expect("create isolated appdata");
            let previous_appdata = std::env::var_os("APPDATA");
            std::env::set_var("APPDATA", &appdata);
            let home_guard = HomeOverrideGuard::set(&home);
            Self {
                _home: home_guard,
                home,
                appdata,
                previous_appdata,
                _env_lock: env_lock,
            }
        }
    }

    impl Drop for IsolatedEnv {
        fn drop(&mut self) {
            match self.previous_appdata.take() {
                Some(value) => std::env::set_var("APPDATA", value),
                None => std::env::remove_var("APPDATA"),
            }
            let _ = std::fs::remove_dir_all(self.appdata.parent().unwrap_or(&self.home));
        }
    }

    /// 在隔离账号库播种一条账号（`domain` 必须与区域匹配：CN `qoder.com.cn` / Global `qoder.com`）。
    fn seed_account(
        region: QoderRegion,
        uid: &str,
        nickname: &str,
        token: &str,
        refresh: &str,
    ) {
        let domain = crate::modules::qoder::region::realm_spec(region).domain;
        let raw = RawAccount {
            uid: uid.to_string(),
            nickname: Some(nickname.to_string()),
            domain: domain.to_string(),
            access_token: Some(token.to_string()),
            refresh_token: Some(refresh.to_string()),
            expires_at: Some(now_ms() + 3_600_000),
            source: Some("oauth".to_string()),
            ..Default::default()
        };
        account::upsert_account_for(region, raw).expect("播种账号应成功");
    }

    /// 在隔离账号库播种一条 CN 账号。
    fn seed_cn_account(uid: &str, nickname: &str, token: &str, refresh: &str) {
        seed_account(QoderRegion::Cn, uid, nickname, token, refresh);
    }

    /// 在隔离账号库播种一条 Global 账号。
    fn seed_global_account(uid: &str, nickname: &str, token: &str, refresh: &str) {
        seed_account(QoderRegion::Global, uid, nickname, token, refresh);
    }

    /// 本地 mock server 的 RAII 句柄：drop 时发 shutdown 信号并 join 承载体线程。
    ///
    /// 不留下 detached 线程：`axum::serve(...).with_graceful_shutdown(...)` 收到信号后
    /// 立即返回，`runtime.block_on` 退出，线程 join 结束。
    struct MockServer {
        base: String,
        shutdown: Option<tokio::sync::oneshot::Sender<()>>,
        join: Option<std::thread::JoinHandle<()>>,
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            if let Some(tx) = self.shutdown.take() {
                let _ = tx.send(());
            }
            if let Some(handle) = self.join.take() {
                let _ = handle.join();
            }
        }
    }

    /// 把 axum router 起在 `127.0.0.1:0` 的独立 OS 线程上（自建 runtime），返回 RAII 句柄。
    ///
    /// 适配器内部的 `block_on` 会另起线程 + current_thread runtime，因此 mock server
    /// 不能依赖测试线程的 runtime —— 同步 `#[test]` 下必须由独立线程承载。
    /// 端口在调用线程里同步 `bind` 后再交给 server 线程，因此 `MockServer.base` 一返回即可连。
    fn spawn_mock_server(app: axum::Router) -> MockServer {
        let std_listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("绑定本地 mock 端口");
        std_listener.set_nonblocking(true).expect("set_nonblocking");
        let addr = std_listener.local_addr().expect("取本地地址");
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let join = std::thread::Builder::new()
            .name("qoder-adapter-mock".to_string())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                runtime.block_on(async move {
                    if let Ok(listener) = tokio::net::TcpListener::from_std(std_listener) {
                        let _ = axum::serve(listener, app)
                            .with_graceful_shutdown(async move {
                                let _ = rx.await;
                            })
                            .await;
                    }
                });
            })
            .expect("启动 mock server 线程");
        MockServer {
            base: format!("http://{addr}"),
            shutdown: Some(tx),
            join: Some(join),
        }
    }

    #[test]
    fn adapter_login_start_cn_returns_device_flow_url_without_network() {
        let env = IsolatedEnv::new("login-start");
        let start = login_start("cn").expect("应发起登录");
        assert!(
            start.url.starts_with("https://qoder.com.cn/device/selectAccounts?"),
            "授权页基址应来自区域常量表: {}",
            start.url
        );
        assert!(start.url.contains("challenge_method=S256"));
        assert!(start.url.contains("client_id="));
        assert!(start.url.contains("machine_id="));
        assert!(
            start.url.contains("redirect_uri=qoder-work-cn://"),
            "国内版应带 redirect_uri: {}",
            start.url
        );
        assert!(
            start.login_id.starts_with("qoder_") && start.login_id.len() > "qoder_".len(),
            "login_id 应非空: {}",
            start.login_id
        );
        assert!(start.expires_in_secs > 0, "有效期应来自 OAUTH_TIMEOUT_SECONDS");

        // machine_id 落在隔离 home 的 qoder 目录，且同一区域再次登录复用同一设备身份。
        let machine_file = env
            .home
            .join(".buddy-switch")
            .join("qoder")
            .join("oauth_machine_id.cn.txt");
        let machine_id = std::fs::read_to_string(&machine_file)
            .expect("machine_id 应落盘到隔离 home")
            .trim()
            .to_string();
        assert!(start.url.contains(&format!("machine_id={machine_id}")));
        let second = login_start("cn").expect("再次发起登录");
        assert!(
            second.url.contains(&format!("machine_id={machine_id}")),
            "同一区域应复用 machine_id"
        );
        assert_ne!(second.login_id, start.login_id, "每次登录应有独立 login_id");

        let _ = crate::modules::qoder::oauth::cancel_login(&start.login_id);
        let _ = crate::modules::qoder::oauth::cancel_login(&second.login_id);
    }

    #[test]
    fn adapter_login_poll_pending_then_done_maps_native_account() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let _env = IsolatedEnv::new("poll");
        let polls = Arc::new(AtomicUsize::new(0));
        let counter = polls.clone();
        let app = axum::Router::new()
            .route(
                "/api/v1/deviceToken/poll",
                axum::routing::get(move || {
                    let counter = counter.clone();
                    async move {
                        let hit = counter.fetch_add(1, Ordering::SeqCst);
                        if hit == 0 {
                            // 首轮：用户还没在浏览器确认 ⇒ 上游 202。
                            (axum::http::StatusCode::ACCEPTED, "{}".to_string())
                        } else {
                            (
                                axum::http::StatusCode::OK,
                                json!({
                                    "token": "dt-x",
                                    "refresh_token": "drt-x",
                                    "expires_in": 3_600_000i64
                                })
                                .to_string(),
                            )
                        }
                    }
                }),
            )
            .route(
                "/api/v1/userinfo",
                axum::routing::get(|| async {
                    (
                        axum::http::StatusCode::OK,
                        json!({"id": "uid-x", "name": "昵称"}).to_string(),
                    )
                }),
            );
        let server = spawn_mock_server(app);
        let _base = crate::modules::qoder::test_support::override_openapi_base(&server.base);

        let start = login_start("cn").expect("发起登录");
        match login_poll("cn", &start.login_id) {
            QoderPoll::Pending => {}
            QoderPoll::Denied(error) => panic!("首轮 202 应为 Pending，实际 Denied: {error}"),
            _ => panic!("首轮 202 应为 Pending"),
        }
        match login_poll("cn", &start.login_id) {
            QoderPoll::Done { account } => {
                let account = *account;
                assert_eq!(account.name, "昵称");
                assert_eq!(account.identity.login.as_deref(), Some("昵称"));
                assert_eq!(account.identity.org.as_deref(), Some("uid-x"));
                assert_eq!(account.identity.edition.as_deref(), Some("cn"));
                assert_eq!(account.credential, "dt-x");
                assert_eq!(account.refresh_credential.as_deref(), Some("drt-x"));
                assert_eq!(account.native_slot, Some("file-set"));
                assert_eq!(account.credential_kind, "snapshot");
                assert_eq!(account.secret_kind, "qoder-snapshot");
                assert!(
                    !account.in_use,
                    "隔离 home/APPDATA 读不到本机当前登录 ⇒ in_use=false"
                );
                assert_eq!(
                    account.envelope,
                    json!({"kind": "qoder-snapshot", "region": "cn", "uid": "uid-x"})
                );
                let envelope_text = serde_json::to_string(&account.envelope).unwrap();
                assert!(
                    !envelope_text.contains("dt-x") && !envelope_text.contains("drt-x"),
                    "信封不得含令牌明文: {envelope_text}"
                );
                assert!(
                    account.expires_at.unwrap_or(0) > now_ms(),
                    "令牌到期时间应落在未来"
                );
            }
            QoderPoll::Denied(error) => panic!("第二轮应 Done，实际 Denied: {error}"),
            _ => panic!("第二轮应为 Done"),
        }
        assert_eq!(polls.load(Ordering::SeqCst), 2, "两轮各打一发 poll");

        // 轮询成功应把账号 upsert 进隔离账号库，再经 collect_native_for 回读。
        let saved = account::find_account_for(QoderRegion::Cn, "uid-x").expect("轮询成功应已入库");
        assert_eq!(saved.access_token.as_deref(), Some("dt-x"));
        assert_eq!(saved.refresh_token.as_deref(), Some("drt-x"));
        assert_eq!(saved.domain, "qoder.com.cn");
        assert_eq!(saved.source.as_deref(), Some("oauth"));
        assert_eq!(saved.nickname.as_deref(), Some("昵称"));
        let _ = crate::modules::qoder::oauth::cancel_login(&start.login_id);
    }

    #[test]
    fn adapter_login_poll_reports_expired_after_session_timeout() {
        let _env = IsolatedEnv::new("expired");
        let start = login_start("cn").expect("发起登录");
        assert!(
            crate::modules::qoder::oauth::force_session_expired_for_test(&start.login_id),
            "会话应存在"
        );
        match login_poll("cn", &start.login_id) {
            QoderPoll::Expired => {}
            QoderPoll::Denied(error) => panic!("超时应映射为 Expired，实际 Denied: {error}"),
            _ => panic!("超时应映射为 Expired"),
        }
        // 过期是终态：再 poll 仍为 Expired（不发 HTTP、不依赖 mock）。
        match login_poll("cn", &start.login_id) {
            QoderPoll::Expired => {}
            _ => panic!("终态应保持 Expired"),
        }
        let _ = crate::modules::qoder::oauth::cancel_login(&start.login_id);
    }

    #[test]
    fn adapter_login_poll_denies_unknown_login_id() {
        let _env = IsolatedEnv::new("denied");
        match login_poll("cn", "qoder_never_issued") {
            QoderPoll::Denied(message) => {
                assert!(message.contains("登录请求不存在"), "文案: {message}")
            }
            _ => panic!("未知 login_id 应为 Denied"),
        }
    }

    #[test]
    fn adapter_quota_refresh_reads_usage_and_plan_from_openapi() {
        use std::sync::{Arc, Mutex};

        let _env = IsolatedEnv::new("quota");
        seed_cn_account("uid-x", "昵称", "dt-x", "drt-x");

        let seen_auth = Arc::new(Mutex::new(Vec::<String>::new()));
        let auth_usage = seen_auth.clone();
        let app = axum::Router::new()
            .route(
                "/api/v2/quota/usage",
                axum::routing::get(move |headers: axum::http::HeaderMap| {
                    let auth_usage = auth_usage.clone();
                    async move {
                        if let Some(value) = headers
                            .get("authorization")
                            .and_then(|value| value.to_str().ok())
                        {
                            auth_usage.lock().unwrap().push(value.to_string());
                        }
                        (
                            axum::http::StatusCode::OK,
                            json!({
                                "userQuota": {"remaining": 80, "used": 20, "total": 100},
                                "addOnQuota": {"remaining": 10, "used": 5, "total": 15},
                                "isQuotaExceeded": false
                            })
                            .to_string(),
                        )
                    }
                }),
            )
            .route(
                "/api/v2/user/plan",
                axum::routing::get(|| async {
                    (
                        axum::http::StatusCode::OK,
                        json!({"planName": "Pro"}).to_string(),
                    )
                }),
            );
        let server = spawn_mock_server(app);
        let _base = crate::modules::qoder::test_support::override_openapi_base(&server.base);

        let fake = FakeTransport::new(vec![]);
        let cache = quota_refresh(
            &fake,
            &json!({"kind": "qoder-snapshot", "region": "cn", "uid": "uid-x"}),
        )
        .expect("额度刷新应成功");

        assert_eq!(cache.plan.as_deref(), Some("Pro"));
        assert_eq!(cache.source.as_deref(), Some("qoder"));
        assert_eq!(cache.last_error, None);
        assert!(cache.fetched_at.is_some());
        assert_eq!(cache.windows.len(), 1);
        assert_eq!(cache.windows[0].id, "quota");
        assert_eq!(cache.windows[0].used, Some(25.0));
        assert_eq!(cache.windows[0].limit, Some(115.0));
        assert_eq!(cache.windows[0].reset_at, None);
        assert_eq!(cache.windows[0].label.as_deref(), Some("Qoder 额度"));
        let credits = cache.credits.clone().expect("应有 credits 段");
        assert_eq!(credits.balance, Some(90.0));
        assert_eq!(credits.used, Some(25.0));
        assert_eq!(credits.remaining, Some(90.0));
        assert!(!credits.unlimited);
        assert_eq!(cache.balance, Some(90.0));
        // 令牌来自账号库（不是信封），以 Bearer 头发给上游。
        assert_eq!(
            seen_auth.lock().unwrap().as_slice(),
            ["Bearer dt-x".to_string()]
        );
    }

    #[test]
    fn adapter_switch_native_writes_cli_slot_for_plaintext_auth_file() {
        let env = IsolatedEnv::new("switch");
        seed_cn_account("uid-x", "昵称", "dt-x", "drt-x");
        // 预置明文形态的 CLI 凭据（首字节 `{` ⇒ `switch_cli` 走 Plaintext 分支，无需 machine_id 密钥）。
        let cli_auth = env.home.join(".qoder-cn").join(".auth").join("user");
        std::fs::create_dir_all(cli_auth.parent().expect("auth dir"))
            .expect("create cli auth dir");
        std::fs::write(
            &cli_auth,
            json!({"token": "old-token", "user": {"id": "old-uid", "name": "旧昵称"}}).to_string(),
        )
        .expect("write cli auth fixture");

        // 进程守卫覆盖为「未运行」，不依赖本机是否真装了 Qoder。
        let _probe = crate::modules::qoder::test_support::override_program_running(false);
        let outcome = switch_native(
            "acc-1",
            &json!({"kind": "qoder-snapshot", "region": "cn", "uid": "uid-x"}),
        )
        .expect("切换写回应成功");
        assert!(!outcome.requires_restart, "CLI 槽写回即生效，无需重启");

        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&cli_auth).expect("read back"))
                .expect("写回后仍是 JSON");
        assert_eq!(written["token"], "dt-x");
        assert_eq!(written["refreshToken"], "drt-x");
        assert_eq!(written["user"]["id"], "uid-x");
        assert_eq!(written["user"]["name"], "昵称");

        // 读路径同源：CLI 当前登录 uid 变成 uid-x。
        assert_eq!(
            profile::current_uid_for(QoderRegion::Cn, profile::KIND_CLI).as_deref(),
            Some("uid-x")
        );
    }

    #[test]
    fn adapter_switch_native_reports_app_running_prefix_when_guard_trips() {
        let env = IsolatedEnv::new("switch-running");
        seed_cn_account("uid-x", "昵称", "dt-x", "drt-x");
        let cli_auth = env.home.join(".qoder-cn").join(".auth").join("user");
        std::fs::create_dir_all(cli_auth.parent().expect("auth dir"))
            .expect("create cli auth dir");
        std::fs::write(&cli_auth, json!({"token": "old-token"}).to_string())
            .expect("write cli auth fixture");

        let _probe = crate::modules::qoder::test_support::override_program_running(true);
        let error = match switch_native(
            "acc-1",
            &json!({"kind": "qoder-snapshot", "region": "cn", "uid": "uid-x"}),
        ) {
            Ok(_) => panic!("客户端在跑时不应写回"),
            Err(error) => error,
        };
        assert!(error.starts_with("app_running: "), "文案应带前缀: {error}");
        // 守卫拦下后 CLI 凭据保持原样。
        let still: Value =
            serde_json::from_str(&std::fs::read_to_string(&cli_auth).expect("read back"))
                .expect("仍是 JSON");
        assert_eq!(still["token"], "old-token");
    }

    // ───────────────────── Global 区域离线端到端 ─────────────────────
    //
    // Global 的授权页 / CLI 槽 / 账号域 / openapi 基址都来自 GLOBAL_REALM 常量表，
    // 下面四个用例与 CN 用例同款手法（同一套 MockServer + IsolatedEnv + openapi 覆盖），
    // 保证区域轴在 adapter 链路里真的被查表（而非硬编码 CN）。

    #[test]
    fn adapter_login_start_global_uses_global_realm_and_machine_id_file() {
        let env = IsolatedEnv::new("global-login-start");
        let start = login_start("global").expect("应发起登录");
        assert!(
            start.url.starts_with("https://qoder.com/device/selectAccounts?"),
            "授权页应来自 global 常量表（非 cn 域）: {}",
            start.url
        );
        assert!(
            !start.url.starts_with("https://qoder.com.cn"),
            "global 不得落到国内版域名: {}",
            start.url
        );
        // Global 的 client_id 与 CN 不同（查表而非硬编码）。
        assert!(
            start.url.contains("client_id=e883ade2-e6e3-4d6d-adf7-f92ceff5fdcb"),
            "应带 global client_id: {}",
            start.url
        );
        assert!(start.url.contains("challenge="));
        assert!(start.url.contains("challenge_method=S256"));
        assert!(start.url.contains("nonce="));
        assert!(start.url.contains("machine_id="));
        assert!(
            !start.url.contains("redirect_uri"),
            "国际版授权 URL 不带 redirect_uri: {}",
            start.url
        );
        assert!(start.login_id.starts_with("qoder_"));
        assert!(start.expires_in_secs > 0);

        // machine_id 落盘到 global 专属文件，且 CN 的文件不得被创建。
        let qoder_dir = env.home.join(".buddy-switch").join("qoder");
        let global_machine_file = qoder_dir.join("oauth_machine_id.global.txt");
        let machine_id = std::fs::read_to_string(&global_machine_file)
            .expect("global machine_id 应落盘到 oauth_machine_id.global.txt")
            .trim()
            .to_string();
        assert!(start.url.contains(&format!("machine_id={machine_id}")));
        assert!(
            !qoder_dir.join("oauth_machine_id.cn.txt").exists(),
            "global 登录不应写 cn 的 machine_id 文件"
        );

        let _ = crate::modules::qoder::oauth::cancel_login(&start.login_id);
    }

    #[test]
    fn adapter_login_poll_global_pending_then_done_maps_global_account() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let _env = IsolatedEnv::new("global-poll");
        let polls = Arc::new(AtomicUsize::new(0));
        let counter = polls.clone();
        let app = axum::Router::new()
            .route(
                "/api/v1/deviceToken/poll",
                axum::routing::get(move || {
                    let counter = counter.clone();
                    async move {
                        let hit = counter.fetch_add(1, Ordering::SeqCst);
                        if hit == 0 {
                            (axum::http::StatusCode::ACCEPTED, "{}".to_string())
                        } else {
                            (
                                axum::http::StatusCode::OK,
                                json!({
                                    "token": "dt-g",
                                    "refresh_token": "drt-g",
                                    "expires_in": 3_600_000i64
                                })
                                .to_string(),
                            )
                        }
                    }
                }),
            )
            .route(
                "/api/v1/userinfo",
                axum::routing::get(|| async {
                    (
                        axum::http::StatusCode::OK,
                        json!({"id": "uid-g", "name": "环球"}).to_string(),
                    )
                }),
            );
        let server = spawn_mock_server(app);
        let _base = crate::modules::qoder::test_support::override_openapi_base(&server.base);

        let start = login_start("global").expect("发起 global 登录");
        match login_poll("global", &start.login_id) {
            QoderPoll::Pending => {}
            QoderPoll::Denied(error) => panic!("首轮 202 应为 Pending，实际 Denied: {error}"),
            _ => panic!("首轮 202 应为 Pending"),
        }
        match login_poll("global", &start.login_id) {
            QoderPoll::Done { account } => {
                let account = *account;
                assert_eq!(account.name, "环球");
                assert_eq!(account.identity.login.as_deref(), Some("环球"));
                assert_eq!(account.identity.org.as_deref(), Some("uid-g"));
                assert_eq!(
                    account.identity.edition.as_deref(),
                    Some("global"),
                    "edition 必须反映 global 区域"
                );
                assert_eq!(account.credential, "dt-g");
                assert_eq!(account.refresh_credential.as_deref(), Some("drt-g"));
                assert_eq!(account.native_slot, Some("file-set"));
                assert_eq!(account.credential_kind, "snapshot");
                assert_eq!(account.secret_kind, "qoder-snapshot");
                assert!(!account.in_use, "隔离 home/APPDATA 读不到本机登录 ⇒ in_use=false");
                assert_eq!(
                    account.envelope,
                    json!({"kind": "qoder-snapshot", "region": "global", "uid": "uid-g"})
                );
                let envelope_text = serde_json::to_string(&account.envelope).unwrap();
                assert!(
                    !envelope_text.contains("dt-g") && !envelope_text.contains("drt-g"),
                    "信封不得含令牌明文: {envelope_text}"
                );
            }
            QoderPoll::Denied(error) => panic!("第二轮应 Done，实际 Denied: {error}"),
            _ => panic!("第二轮应为 Done"),
        }
        assert_eq!(polls.load(Ordering::SeqCst), 2);

        // 入了 Global 账号库（domain=qoder.com），且没写进 CN 库。
        let saved =
            account::find_account_for(QoderRegion::Global, "uid-g").expect("轮询成功应写入 global 账号库");
        assert_eq!(saved.access_token.as_deref(), Some("dt-g"));
        assert_eq!(saved.refresh_token.as_deref(), Some("drt-g"));
        assert_eq!(saved.domain, "qoder.com");
        assert_eq!(saved.nickname.as_deref(), Some("环球"));
        assert!(
            account::find_account_for(QoderRegion::Cn, "uid-g").is_none(),
            "global 登录不得污染 cn 账号库"
        );
        let _ = crate::modules::qoder::oauth::cancel_login(&start.login_id);
    }

    #[test]
    fn adapter_quota_refresh_global_reads_usage_and_plan_from_openapi() {
        use std::sync::{Arc, Mutex};

        let _env = IsolatedEnv::new("global-quota");
        seed_global_account("uid-g", "环球", "dt-g", "drt-g");

        let seen_auth = Arc::new(Mutex::new(Vec::<String>::new()));
        let auth_usage = seen_auth.clone();
        let app = axum::Router::new()
            .route(
                "/api/v2/quota/usage",
                axum::routing::get(move |headers: axum::http::HeaderMap| {
                    let auth_usage = auth_usage.clone();
                    async move {
                        if let Some(value) = headers
                            .get("authorization")
                            .and_then(|value| value.to_str().ok())
                        {
                            auth_usage.lock().unwrap().push(value.to_string());
                        }
                        (
                            axum::http::StatusCode::OK,
                            json!({
                                "userQuota": {"remaining": 42, "used": 8, "total": 50},
                                "isQuotaExceeded": false
                            })
                            .to_string(),
                        )
                    }
                }),
            )
            .route(
                "/api/v2/user/plan",
                axum::routing::get(|| async {
                    (
                        axum::http::StatusCode::OK,
                        json!({"planName": "Pro Global"}).to_string(),
                    )
                }),
            );
        let server = spawn_mock_server(app);
        let _base = crate::modules::qoder::test_support::override_openapi_base(&server.base);

        let fake = FakeTransport::new(vec![]);
        let cache = quota_refresh(
            &fake,
            &json!({"kind": "qoder-snapshot", "region": "global", "uid": "uid-g"}),
        )
        .expect("global 额度刷新应成功");

        assert_eq!(cache.plan.as_deref(), Some("Pro Global"));
        assert_eq!(cache.source.as_deref(), Some("qoder"));
        assert_eq!(cache.last_error, None);
        assert!(cache.fetched_at.is_some());
        assert_eq!(cache.windows.len(), 1);
        assert_eq!(cache.windows[0].id, "quota");
        assert_eq!(cache.windows[0].used, Some(8.0));
        assert_eq!(cache.windows[0].limit, Some(50.0));
        assert_eq!(cache.windows[0].label.as_deref(), Some("Qoder 额度"));
        let credits = cache.credits.clone().expect("应有 credits 段");
        assert_eq!(credits.balance, Some(42.0));
        assert_eq!(credits.used, Some(8.0));
        assert_eq!(credits.remaining, Some(42.0));
        assert_eq!(cache.balance, Some(42.0));
        assert_eq!(
            seen_auth.lock().unwrap().as_slice(),
            ["Bearer dt-g".to_string()],
            "应使用 global 账号库里的令牌"
        );
    }

    #[test]
    fn adapter_switch_native_global_writes_global_cli_slot() {
        let env = IsolatedEnv::new("global-switch");
        seed_global_account("uid-g", "环球", "dt-g", "drt-g");
        // Global 的 CLI 凭据在 `~/.qoder/.auth/user`（CN 是 `~/.qoder-cn`）。
        let cli_auth = env.home.join(".qoder").join(".auth").join("user");
        std::fs::create_dir_all(cli_auth.parent().expect("auth dir"))
            .expect("create global cli auth dir");
        std::fs::write(
            &cli_auth,
            json!({"token": "old-token", "user": {"id": "old-uid", "name": "旧昵称"}}).to_string(),
        )
        .expect("write global cli auth fixture");

        let _probe = crate::modules::qoder::test_support::override_program_running(false);
        let outcome = switch_native(
            "acc-g",
            &json!({"kind": "qoder-snapshot", "region": "global", "uid": "uid-g"}),
        )
        .expect("global 切换写回应成功");
        assert!(!outcome.requires_restart);

        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&cli_auth).expect("read back"))
                .expect("写回后仍是 JSON");
        assert_eq!(written["token"], "dt-g");
        assert_eq!(written["refreshToken"], "drt-g");
        assert_eq!(written["user"]["id"], "uid-g");
        assert_eq!(written["user"]["name"], "环球");

        // 读路径同源：Global 的 CLI 槽是 uid-g；CN 的 CLI 槽不存在（未被写入）。
        assert_eq!(
            profile::current_uid_for(QoderRegion::Global, profile::KIND_CLI).as_deref(),
            Some("uid-g")
        );
        assert_eq!(
            profile::current_uid_for(QoderRegion::Cn, profile::KIND_CLI),
            None,
            "global 写回不得落进 CN 的 ~/.qoder-cn"
        );
        assert!(!env.home.join(".qoder-cn").exists());
    }

    // ───────────── 挂载点铺到其余 openapi 端点（此前未覆盖的 refresh 端点） ─────────────

    /// `api::refresh_token`（设备令牌刷新）此前写死 `realm_spec(region).openapi_base`，
    /// 现在统一走 `qoder::openapi_base`：覆盖后应真打到本地 mock。
    #[test]
    fn qoder_openapi_override_reaches_unmounted_refresh_endpoint() {
        use crate::modules::qoder::api::RefreshKind;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let _env = IsolatedEnv::new("refresh-endpoint");
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        let bodies = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = bodies.clone();
        let app = axum::Router::new().route(
            crate::modules::qoder::PATH_DEVICE_TOKEN_REFRESH,
            axum::routing::post(move |body: String| {
                let counter = counter.clone();
                let sink = sink.clone();
                async move {
                    counter.fetch_add(1, Ordering::SeqCst);
                    sink.lock().unwrap().push(body);
                    (
                        axum::http::StatusCode::OK,
                        json!({
                            "token": "dt-renewed",
                            "refresh_token": "drt-renewed",
                            "expires_in": 3_600_000i64
                        })
                        .to_string(),
                    )
                }
            }),
        );
        let server = spawn_mock_server(app);
        let _base = crate::modules::qoder::test_support::override_openapi_base(&server.base);

        let refreshed = block_on(move || async move {
            crate::modules::qoder::api::refresh_token(QoderRegion::Cn, RefreshKind::Device, "drt-old")
                .await
        })
        .expect("桥接线程应正常返回")
        .expect("刷新应命中本地 mock");

        assert_eq!(refreshed.access_token, "dt-renewed");
        assert_eq!(refreshed.refresh_token.as_deref(), Some("drt-renewed"));
        assert!(
            refreshed.expires_at > now_ms() / 1000,
            "到期时间应落在未来: {}",
            refreshed.expires_at
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1, "应恰好打一发 refresh");
        let bodies = bodies.lock().unwrap();
        assert_eq!(bodies.len(), 1);
        assert!(
            bodies[0].contains("drt-old"),
            "请求体应带 refresh_token: {}",
            bodies[0]
        );
    }

    // ───────────── 失败 / 退避分支离线用例（上轮限制 #3） ─────────────

    /// 临时设置/还原一个进程级环境变量（仅测试内使用，调用方已持 `env_test_lock()`）。
    struct EnvVarGuard {
        key: &'static str,
        previous: Option<std::ffi::OsString>,
    }

    impl EnvVarGuard {
        fn set(key: &'static str, value: &str) -> Self {
            let previous = std::env::var_os(key);
            std::env::set_var(key, value);
            Self { key, previous }
        }
    }

    impl Drop for EnvVarGuard {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }

    /// `refresh_token` 的 **415 编码退避**（`api.rs` 现有逻辑，issue #182）：
    /// 首发 JSON 被 415 拒 ⇒ 自动改发 form 重试并成功 ⇒ 进程内记住 Form；之后直接 form 首发；
    /// `RefreshEncodingResetGuard` drop 后记忆还原 ⇒ 回到 JSON 首发。**只测现有逻辑，不改逻辑。**
    #[test]
    fn qoder_refresh_415_backoff_switches_to_form_and_remembers_encoding() {
        use crate::modules::qoder::api::{RefreshEncodingResetGuard, RefreshKind};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};

        let _env = IsolatedEnv::new("refresh-415");
        let reset = RefreshEncodingResetGuard::acquire();
        let hits = Arc::new(AtomicUsize::new(0));
        let content_types = Arc::new(Mutex::new(Vec::<String>::new()));
        let counter = hits.clone();
        let sink = content_types.clone();
        let app = axum::Router::new().route(
            crate::modules::qoder::PATH_DEVICE_TOKEN_REFRESH,
            axum::routing::post(move |headers: axum::http::HeaderMap, body: String| {
                let counter = counter.clone();
                let sink = sink.clone();
                async move {
                    let hit = counter.fetch_add(1, Ordering::SeqCst);
                    let content_type = headers
                        .get("content-type")
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or_default()
                        .to_string();
                    sink.lock().unwrap().push(content_type.clone());
                    if hit == 0 {
                        // 首发 JSON ⇒ 上游 415（媒体类型不被接受）。
                        (
                            axum::http::StatusCode::UNSUPPORTED_MEDIA_TYPE,
                            json!({"code": 415, "message": "Unsupported Media Type"}).to_string(),
                        )
                    } else {
                        if content_type.starts_with("application/x-www-form-urlencoded") {
                            assert!(
                                body.contains("refresh_token=drt-old"),
                                "form 体应带 refresh_token: {body}"
                            );
                        }
                        (
                            axum::http::StatusCode::OK,
                            json!({
                                "token": format!("dt-hit-{hit}"),
                                "refresh_token": "drt-next",
                                "expires_in": 3_600_000i64
                            })
                            .to_string(),
                        )
                    }
                }
            }),
        );
        let server = spawn_mock_server(app);
        let _base = crate::modules::qoder::test_support::override_openapi_base(&server.base);

        let call = || {
            block_on(move || async move {
                crate::modules::qoder::api::refresh_token(
                    QoderRegion::Cn,
                    RefreshKind::Device,
                    "drt-old",
                )
                .await
            })
            .expect("桥接线程应正常返回")
        };

        // ① 首轮：JSON 被 415 拒 ⇒ 自动换 form 重试并成功；记忆置为 Form。
        let first = call().expect("415 后换 form 应成功");
        assert_eq!(first.access_token, "dt-hit-1");
        assert_eq!(first.refresh_token.as_deref(), Some("drt-next"));
        assert!(first.expires_at > now_ms() / 1000, "到期时间应落在未来");

        // ② 记忆生效：下一发直接以 form 首发（不再先吃一次 415）。
        let second = call().expect("记忆 Form 后应直接成功");
        assert_eq!(second.access_token, "dt-hit-2");

        let seen = content_types.lock().unwrap().clone();
        assert_eq!(seen.len(), 3, "首轮 2 发 + 第二轮 1 发: {seen:?}");
        assert!(
            seen[0].starts_with("application/json"),
            "首发必须是 JSON: {seen:?}"
        );
        assert!(
            seen[1].starts_with("application/x-www-form-urlencoded"),
            "415 后退避到 form: {seen:?}"
        );
        assert!(
            seen[2].starts_with("application/x-www-form-urlencoded"),
            "记忆生效：第二轮直接 form 首发: {seen:?}"
        );

        // ③ guard drop ⇒ 进程级记忆还原，下一发回到 JSON 首发（不污染其它用例）。
        drop(reset);
        let third = call().expect("还原后 JSON 应直接成功");
        assert_eq!(third.access_token, "dt-hit-3");
        let seen = content_types.lock().unwrap().clone();
        assert_eq!(seen.len(), 4);
        assert!(
            seen[3].starts_with("application/json"),
            "guard drop 后必须还原成 JSON 首发: {seen:?}"
        );
    }

    /// `api::checkin_status` 的状态码归因（现有实现，纯离线 mock）：
    /// 404/405/410 ⇒ `CHECKIN_REASON_NOT_FOUND (HTTP xxx)`；其它非 2xx ⇒ `签到状态失败: HTTP xxx <body>`；
    /// 200 + 合法体 ⇒ 解析成 `CheckinStatus`（不 panic）。
    #[test]
    fn qoder_checkin_status_maps_404_405_410_and_ok_body() {
        use crate::modules::qoder::api::CHECKIN_REASON_NOT_FOUND;
        use std::sync::atomic::{AtomicU16, Ordering};
        use std::sync::Arc;

        let _env = IsolatedEnv::new("checkin-status");
        let current = Arc::new(AtomicU16::new(200));
        let current_for_route = current.clone();
        let app = axum::Router::new().route(
            crate::modules::qoder::PATH_CHECKIN_STATUS,
            axum::routing::get(move || {
                let current = current_for_route.clone();
                async move {
                    let status = current.load(Ordering::SeqCst);
                    let body = if status == 200 {
                        json!({
                            "status": "CLAIMED",
                            "lastClaimedAt": now_ms() / 1000,
                            "currentStreakDays": 3.0,
                            "totalClaimDays": 7,
                            "rewardCredits": 100,
                            "totalRewardCredits": 300,
                            "nextClaimAt": 0,
                            "rewardExpiresAt": 0
                        })
                        .to_string()
                    } else {
                        format!("status-{status}-body")
                    };
                    (
                        axum::http::StatusCode::from_u16(status).expect("合法状态码"),
                        body,
                    )
                }
            }),
        );
        let server = spawn_mock_server(app);
        let _base = crate::modules::qoder::test_support::override_openapi_base(&server.base);

        let call = |status: u16| {
            current.store(status, Ordering::SeqCst);
            block_on(move || async move {
                crate::modules::qoder::api::checkin_status(QoderRegion::Cn, "uid-x", "dt-x").await
            })
            .expect("桥接线程应正常返回")
        };

        // 404 / 405 / 410 ⇒ 归因为「本区域未开放该接口」的固定原因串。
        for status in [404u16, 405, 410] {
            let error = call(status).expect_err("应归因为接口不存在");
            assert!(
                error.contains(CHECKIN_REASON_NOT_FOUND)
                    && error.contains(&format!("(HTTP {status})")),
                "HTTP {status} 归因文案: {error}"
            );
        }
        // 其它非 2xx ⇒ 通用失败文案（带截断 body），不得归因为接口不存在。
        let error = call(500).expect_err("HTTP 500 应为错误");
        assert!(error.contains("签到状态失败: HTTP 500"), "{error}");
        assert!(error.contains("status-500-body"), "{error}");
        assert!(
            !error.contains(CHECKIN_REASON_NOT_FOUND),
            "500 不得归因为接口不存在: {error}"
        );

        // 200 + 合法响应 ⇒ 解析成 CheckinStatus。
        let parsed = call(200).expect("200 应解析成功");
        assert_eq!(parsed.status, "CLAIMED");
        assert!(parsed.active, "CLAIMED ⇒ active");
        assert!(parsed.today_checked_in, "lastClaimedAt=当前时刻 ⇒ 今天已签");
        assert_eq!(parsed.streak_days, 3, "浮点计数经 as_num 归一");
        assert_eq!(parsed.total_claim_days, 7);
        assert_eq!(parsed.reward_credits, 100);
        assert_eq!(parsed.total_reward_credits, 300);
    }

    /// `campaign::claim_campaign`（公开入口）的状态映射（现有实现，纯离线 mock）：
    /// 409 ⇒ 幂等重放；400 + `errorCode=ALREADY_CLAIMED` ⇒ 同样幂等重放并保留 failure_code；
    /// 5xx ⇒ 失败文案带状态码与截断 body；200 + CLAIMED ⇒ interpret_claim 正常成功归类。
    /// 该领取路径**没有重试**（4 发 = 4 次命中）。
    #[test]
    fn qoder_claim_campaign_maps_status_codes_and_error_codes() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let _env = IsolatedEnv::new("claim-campaign");
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        let route = crate::modules::qoder::PATH_CAMPAIGN_CLAIM_TEMPLATE.replace("{id}", ":id");
        let app = axum::Router::new().route(
            &route,
            axum::routing::post(move || {
                let counter = counter.clone();
                async move {
                    match counter.fetch_add(1, Ordering::SeqCst) {
                        0 => (
                            axum::http::StatusCode::CONFLICT,
                            json!({"message": "already"}).to_string(),
                        ),
                        1 => (
                            axum::http::StatusCode::BAD_REQUEST,
                            json!({"errorCode": "ALREADY_CLAIMED"}).to_string(),
                        ),
                        2 => (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            "upstream boom".to_string(),
                        ),
                        _ => (
                            axum::http::StatusCode::OK,
                            json!({
                                "status": "CLAIMED",
                                "redemptionCode": "R-1",
                                "benefit": {"kind": "CREDITS", "amount": 100}
                            })
                            .to_string(),
                        ),
                    }
                }
            }),
        );
        let server = spawn_mock_server(app);
        let _base = crate::modules::qoder::test_support::override_openapi_base(&server.base);
        // 不碰原生身份组件：强制派生兜底（等价于 campaign 既有 `_at` 用例传 identity=None）。
        let _native = EnvVarGuard::set("BUDDY_SWITCH_QODER_NATIVE_IDENTITY", "0");

        let claim = || {
            block_on(move || async move {
                crate::modules::qoder::campaign::claim_campaign(
                    QoderRegion::Cn,
                    "uid-x",
                    "dt-x",
                    "c-1",
                )
                .await
            })
            .expect("桥接线程应正常返回")
        };

        // ① 409 ⇒ 幂等重放（成功，不是错误）。
        let outcome = claim();
        assert!(
            outcome.ok && outcome.replayed && !outcome.blocked,
            "{outcome:?}"
        );
        assert_eq!(outcome.status, "CLAIMED");
        assert_eq!(outcome.message, "今日已领取（上游幂等确认）");

        // ② 400 + errorCode=ALREADY_CLAIMED ⇒ 同样按幂等重放归类，并保留 failure_code。
        let outcome = claim();
        assert!(outcome.ok && outcome.replayed, "{outcome:?}");
        assert_eq!(outcome.failure_code, "ALREADY_CLAIMED");

        // ③ 5xx ⇒ 失败，文案带状态码与截断 body，不 panic。
        let outcome = claim();
        assert!(
            !outcome.ok && !outcome.replayed && !outcome.blocked,
            "{outcome:?}"
        );
        assert!(
            outcome.message.contains("领取失败: HTTP 500"),
            "{}",
            outcome.message
        );
        assert!(outcome.message.contains("upstream boom"), "{}", outcome.message);

        // ④ 200 + CLAIMED ⇒ interpret_claim 的正常成功归类。
        let outcome = claim();
        assert!(outcome.ok, "{outcome:?}");
        assert_eq!(outcome.status, "CLAIMED");
        assert_eq!(outcome.amount, 100);
        assert_eq!(outcome.redemption_code, "R-1");
        assert!(!outcome.confirming, "带 redemptionCode ⇒ 不是确认中");

        assert_eq!(
            hits.load(Ordering::SeqCst),
            4,
            "四发都应打到 mock（campaign 领取无重试）"
        );
    }

    /// 构造一个原生身份（三字段齐全才算有效）。
    fn native_identity(tag: &str) -> crate::modules::qoder::native::NativeIdentity {
        crate::modules::qoder::native::NativeIdentity {
            machine_token: format!("tok-{tag}"),
            machine_type: format!("typ-{tag}"),
            machine_code: format!("cod-{tag}"),
        }
    }

    /// campaign 自愈重试（① 有成对新身份）：首发带身份 A 头返回 `showCampaign=false`
    /// → `cached_identity(force=true)` 得到身份 B → 第二发带 B 头且 `showCampaign=true`
    /// → 快照采用第二发结果。走公开入口 `campaign::fetch_campaigns`（经 openapi 覆盖 + 身份覆盖）。
    #[test]
    fn qoder_campaign_self_heal_retries_with_fresh_native_identity() {
        use crate::modules::qoder::native::IDENTITY_NATIVE;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};

        let _env = IsolatedEnv::new("campaign-selfheal");
        let hits = Arc::new(AtomicUsize::new(0));
        let seen_tokens = Arc::new(Mutex::new(Vec::<String>::new()));
        let counter = hits.clone();
        let sink = seen_tokens.clone();
        let app = axum::Router::new().route(
            crate::modules::qoder::PATH_CAMPAIGNS,
            axum::routing::get(move |headers: axum::http::HeaderMap| {
                let counter = counter.clone();
                let sink = sink.clone();
                async move {
                    let hit = counter.fetch_add(1, Ordering::SeqCst);
                    let token = headers
                        .get("cosy-machinetoken")
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or_default()
                        .to_string();
                    sink.lock().unwrap().push(token);
                    if hit == 0 {
                        // 首发：服务端对身份 A 明确 showCampaign=false（身份被拒）。
                        (
                            axum::http::StatusCode::OK,
                            json!({"showCampaign": false, "claimable": false, "campaigns": []})
                                .to_string(),
                        )
                    } else {
                        // 强刷身份 B 后的第二发：活动可见。
                        (
                            axum::http::StatusCode::OK,
                            json!({
                                "showCampaign": true,
                                "claimable": true,
                                "campaigns": [{
                                    "campaignId": "c-1",
                                    "actionType": "CLAIM_BENEFIT",
                                    "claimStatus": "CLAIMABLE",
                                    "benefit": {"kind": "CREDITS", "amount": 100},
                                }],
                            })
                            .to_string(),
                        )
                    }
                }
            }),
        );
        let server = spawn_mock_server(app);
        let _base = crate::modules::qoder::test_support::override_openapi_base(&server.base);
        let _identity = crate::modules::qoder::test_support::override_native_identity(
            Some(native_identity("a")),
            Some(native_identity("b")),
        );

        let snapshot = block_on(move || async move {
            crate::modules::qoder::campaign::fetch_campaigns(QoderRegion::Cn, "uid-x", "dt-x").await
        })
        .expect("桥接线程应正常返回");

        assert_eq!(
            hits.load(Ordering::SeqCst),
            2,
            "showCampaign=false 且原生身份 ⇒ 必须强刷换身份重试一次"
        );
        assert_eq!(
            seen_tokens.lock().unwrap().as_slice(),
            ["tok-a".to_string(), "tok-b".to_string()],
            "首发带身份 A 头、重试带身份 B 头"
        );
        assert!(snapshot.ok, "自愈成功 ⇒ ok");
        assert!(snapshot.available);
        assert!(snapshot.show_campaign, "自愈重试成功 ⇒ 采用第二发结果");
        assert_eq!(snapshot.identity, IDENTITY_NATIVE);
        assert_eq!(snapshot.items.len(), 1);
        assert_eq!(snapshot.items[0].campaign_id, "c-1");
        assert!(snapshot.error.is_none());
    }

    /// campaign 自愈重试（② 强刷无新身份）：`cached_identity(force=true)` 返回 None
    /// ⇒ 不发第二发，保留首发的 `showCampaign=false` 快照。
    #[test]
    fn qoder_campaign_self_heal_skips_retry_when_refresh_identity_is_none() {
        use crate::modules::qoder::native::IDENTITY_NATIVE;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};

        let _env = IsolatedEnv::new("campaign-selfheal-none");
        let hits = Arc::new(AtomicUsize::new(0));
        let seen_tokens = Arc::new(Mutex::new(Vec::<String>::new()));
        let counter = hits.clone();
        let sink = seen_tokens.clone();
        let app = axum::Router::new().route(
            crate::modules::qoder::PATH_CAMPAIGNS,
            axum::routing::get(move |headers: axum::http::HeaderMap| {
                let counter = counter.clone();
                let sink = sink.clone();
                async move {
                    counter.fetch_add(1, Ordering::SeqCst);
                    let token = headers
                        .get("cosy-machinetoken")
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or_default()
                        .to_string();
                    sink.lock().unwrap().push(token);
                    (
                        axum::http::StatusCode::OK,
                        json!({"showCampaign": false, "claimable": false, "campaigns": []})
                            .to_string(),
                    )
                }
            }),
        );
        let server = spawn_mock_server(app);
        let _base = crate::modules::qoder::test_support::override_openapi_base(&server.base);
        let _identity = crate::modules::qoder::test_support::override_native_identity(
            Some(native_identity("a")),
            None,
        );

        let snapshot = block_on(move || async move {
            crate::modules::qoder::campaign::fetch_campaigns(QoderRegion::Cn, "uid-x", "dt-x").await
        })
        .expect("桥接线程应正常返回");

        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "强刷拿不到新身份 ⇒ 不发第二发"
        );
        assert_eq!(
            seen_tokens.lock().unwrap().as_slice(),
            ["tok-a".to_string()]
        );
        assert!(snapshot.ok);
        assert!(!snapshot.show_campaign, "保留首发的 showCampaign=false 快照");
        assert_eq!(snapshot.identity, IDENTITY_NATIVE);
        assert!(snapshot.items.is_empty());
        assert!(snapshot.error.is_none());
    }

    /// `api::checkin_claim` 离线 mock：200 成功/幂等 → `Value` 原样透传；
    /// 404/405/410 与 500 在现有实现里**不区分**接口不存在，统一 `签到领取失败: HTTP xxx <截断body>`；
    /// 200 非 JSON ⇒ `签到响应不是 JSON`。不重试（一次调用一发）。
    #[test]
    fn qoder_checkin_claim_maps_success_payload_and_non_2xx_errors() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let _env = IsolatedEnv::new("checkin-claim");
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        let app = axum::Router::new().route(
            crate::modules::qoder::PATH_CHECKIN_CLAIM,
            axum::routing::post(move || {
                let counter = counter.clone();
                async move {
                    match counter.fetch_add(1, Ordering::SeqCst) {
                        // ① 200 正常领取：原样透传（不重写/不归一化字段）。
                        0 => (
                            axum::http::StatusCode::OK,
                            json!({
                                "status": "CLAIMED",
                                "rewardCredits": 100,
                                "totalRewardCredits": 400,
                                "currentStreakDays": 3,
                                "success": true
                            })
                            .to_string(),
                        ),
                        // ② 200 幂等（已领过）：同样原样透传。
                        1 => (
                            axum::http::StatusCode::OK,
                            json!({
                                "status": "ALREADY_CLAIMED",
                                "already": true,
                                "rewardCredits": 0
                            })
                            .to_string(),
                        ),
                        2 => (
                            axum::http::StatusCode::NOT_FOUND,
                            "no such route".to_string(),
                        ),
                        3 => (
                            axum::http::StatusCode::METHOD_NOT_ALLOWED,
                            "method not allowed".to_string(),
                        ),
                        4 => (axum::http::StatusCode::GONE, "gone".to_string()),
                        5 => (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            "claim boom".to_string(),
                        ),
                        _ => (axum::http::StatusCode::OK, "not-json".to_string()),
                    }
                }
            }),
        );
        let server = spawn_mock_server(app);
        let _base = crate::modules::qoder::test_support::override_openapi_base(&server.base);

        let call = || {
            block_on(move || async move {
                crate::modules::qoder::api::checkin_claim(QoderRegion::Cn, "uid-x", "dt-x").await
            })
            .expect("桥接线程应正常返回")
        };

        // ① 200 成功：奖励字段由调用方直接读原始载荷。
        let claim = call().expect("200 应成功");
        assert_eq!(claim["status"], json!("CLAIMED"));
        assert_eq!(claim["rewardCredits"], json!(100));
        assert_eq!(claim["totalRewardCredits"], json!(400));
        assert_eq!(claim["currentStreakDays"], json!(3));
        assert_eq!(claim["success"], json!(true));

        // ② 200 幂等形态：原样给出上游载荷（already=true）。
        let replay = call().expect("200 幂等应成功");
        assert_eq!(replay["status"], json!("ALREADY_CLAIMED"));
        assert_eq!(replay["already"], json!(true));

        // ③ 404/405/410 与 500：统一 `签到领取失败: HTTP xxx <截断 body>`（无专门归因分支）。
        for (status, body) in [
            (404u16, "no such route"),
            (405, "method not allowed"),
            (410, "gone"),
            (500, "claim boom"),
        ] {
            let error = call().expect_err("非 2xx 应为 Err");
            assert!(
                error.contains(&format!("签到领取失败: HTTP {status}")),
                "HTTP {status} 文案: {error}"
            );
            assert!(
                error.contains(body),
                "HTTP {status} 应带截断 body: {error}"
            );
            assert!(
                !error.contains("checkin_endpoint_not_found"),
                "checkin_claim 不归因为接口不存在: {error}"
            );
        }

        // ④ 200 但非 JSON ⇒ 明确报「不是 JSON」，不 panic。
        let error = call().expect_err("非 JSON 应为 Err");
        assert!(error.contains("签到响应不是 JSON"), "{error}");

        assert_eq!(
            hits.load(Ordering::SeqCst),
            7,
            "7 次调用各打 1 发（checkin_claim 无重试）"
        );
    }

    /// `api::exchange_pat`（PAT → jobToken 交换）离线 mock：
    /// 200 ⇒ `parse_refresh_response(Job)`（`token`→access_token、无 `refresh_token` 且 previous 为空 ⇒ None、
    /// `expires_in`(ms) 换算成到期秒）；401/400 ⇒ `PAT 交换失败: HTTP xxx <截断body>`（显式不重试）；
    /// 200 非 JSON ⇒ `交换响应不是 JSON`。
    #[test]
    fn qoder_exchange_pat_maps_success_and_error_statuses() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};

        let _env = IsolatedEnv::new("exchange-pat");
        let hits = Arc::new(AtomicUsize::new(0));
        let seen_bodies = Arc::new(Mutex::new(Vec::<String>::new()));
        let counter = hits.clone();
        let sink = seen_bodies.clone();
        let app = axum::Router::new().route(
            crate::modules::qoder::PATH_JOB_TOKEN_EXCHANGE,
            axum::routing::post(move |body: String| {
                let counter = counter.clone();
                let sink = sink.clone();
                async move {
                    let hit = counter.fetch_add(1, Ordering::SeqCst);
                    sink.lock().unwrap().push(body);
                    match hit {
                        0 => (
                            axum::http::StatusCode::OK,
                            json!({"token": "jrt-exchanged", "expires_in": 7_200_000i64})
                                .to_string(),
                        ),
                        1 => (
                            axum::http::StatusCode::UNAUTHORIZED,
                            json!({"code": 401, "message": "Invalid personal token"}).to_string(),
                        ),
                        2 => (
                            axum::http::StatusCode::BAD_REQUEST,
                            "bad request body".to_string(),
                        ),
                        _ => (axum::http::StatusCode::OK, "not-json".to_string()),
                    }
                }
            }),
        );
        let server = spawn_mock_server(app);
        let _base = crate::modules::qoder::test_support::override_openapi_base(&server.base);

        let exchange = || {
            block_on(move || async move {
                crate::modules::qoder::api::exchange_pat(QoderRegion::Cn, "pt-secret-x").await
            })
            .expect("桥接线程应正常返回")
        };

        // ① 200 ⇒ parse_refresh_response(Job)。
        let exchanged = exchange().expect("PAT 交换应成功");
        assert_eq!(exchanged.access_token, "jrt-exchanged");
        assert!(
            exchanged.refresh_token.is_none(),
            "exchange_pat 传 previous=\"\" ⇒ 无 refresh_token 时回落 None"
        );
        let now_secs = now_ms() / 1000;
        assert!(
            exchanged.expires_at > now_secs + 7_000 && exchanged.expires_at <= now_secs + 7_400,
            "expires_in(ms)=7200000 应换算成约 7200s 后: {}",
            exchanged.expires_at
        );

        // ② 401 ⇒ Err 文案带状态码与截断 body（不重试）。
        let error = exchange().expect_err("401 应为 Err");
        assert!(error.contains("PAT 交换失败: HTTP 401"), "{error}");
        assert!(error.contains("Invalid personal token"), "{error}");

        // ③ 400 ⇒ 同样归因（显式不重试：401/400 说明凭据/参数有问题）。
        let error = exchange().expect_err("400 应为 Err");
        assert!(error.contains("PAT 交换失败: HTTP 400"), "{error}");
        assert!(error.contains("bad request body"), "{error}");

        // ④ 200 但非 JSON ⇒ 明确报「不是 JSON」。
        let error = exchange().expect_err("非 JSON 应为 Err");
        assert!(error.contains("交换响应不是 JSON"), "{error}");

        assert_eq!(
            hits.load(Ordering::SeqCst),
            4,
            "4 次调用各打 1 发：exchange_pat 不重试"
        );
        let seen_bodies = seen_bodies.lock().unwrap();
        assert_eq!(seen_bodies.len(), 4);
        assert!(
            seen_bodies[0].contains("personal_token") && seen_bodies[0].contains("pt-secret-x"),
            "请求体应带 personal_token: {}",
            seen_bodies[0]
        );
    }
}
