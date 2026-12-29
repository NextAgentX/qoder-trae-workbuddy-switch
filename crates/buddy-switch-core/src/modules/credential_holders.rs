//! 凭据持有者统一层（方案 A）。
//!
//! 同一账号的令牌族会被多个本机客户端同时持有：WorkBuddy 桌面端、CodeBuddy IDE、
//! VS Code / JetBrains 插件、以及 CodeBuddy CLI（文件认证或 settings env 桥接）。
//! 上游 refresh_token 一次性轮换 + reuse detection：任何一方拿旧代刷新都会吊销整族。
//!
//! 本模块负责：
//! - 统一读取各持有者当前凭据代次（含不可读信封的保守信号）；
//! - 决定是否存在比账号库更新的代次（回捕）；
//! - 轮换后把新代广播给所有同 uid 持有者，写失败清掉旧会话；
//! - 判断是否有持有者正在运行（探测失败按运行中）。

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::modules::config::{atomic_write, home_dir, now_ms};
use crate::modules::region::Region;
use crate::modules::{
    auth_file, codebuddy_cli, codebuddy_cn_ide, codebuddy_ide_session, jetbrains, process,
    runtime_log, vscode_cn_inject, vscode_ext,
};

pub const CLI_AUTH_FILENAME: &str = "Tencent-Cloud.coding-copilot.info";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HolderKind {
    WorkBuddyDesktop,
    CodeBuddyIdeCn,
    CodeBuddyIdeIntl,
    VscodeExt,
    JetBrains,
    CodeBuddyCliFile,
    CodeBuddyCliEnv,
}

impl HolderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WorkBuddyDesktop => "workbuddy-client",
            Self::CodeBuddyIdeCn => "codebuddy-ide-cn",
            Self::CodeBuddyIdeIntl => "codebuddy-ide",
            Self::VscodeExt => "vscode-ext",
            Self::JetBrains => "jetbrains",
            Self::CodeBuddyCliFile => "codebuddy-cli-file",
            Self::CodeBuddyCliEnv => "codebuddy-cli-env",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::WorkBuddyDesktop => "WorkBuddy 客户端",
            Self::CodeBuddyIdeCn => "CodeBuddy CN IDE",
            Self::CodeBuddyIdeIntl => "CodeBuddy IDE",
            Self::VscodeExt => "VS Code CodeBuddy 扩展",
            Self::JetBrains => "JetBrains CodeBuddy 插件",
            Self::CodeBuddyCliFile => "CodeBuddy CLI 登录文件",
            Self::CodeBuddyCliEnv => "CodeBuddy CLI 环境变量桥接",
        }
    }

    pub fn holds_refresh_token(self) -> bool {
        !matches!(self, Self::CodeBuddyCliEnv)
    }
}

/// 一个可落盘/可比较的凭据代次。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generation {
    pub holder: HolderKind,
    pub uid: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: Option<i64>,
    pub observed_at: Option<i64>,
}

/// 单个持有者的观测结果。opaque = 该端存在登录态但当前解不开/解析不出 token；
/// opaque_uid = None 表示连归属账号都无法确认（保守阻断）。
#[derive(Debug, Clone)]
pub struct HolderObservation {
    pub holder: HolderKind,
    pub uid: Option<String>,
    pub generation: Option<Generation>,
    pub opaque: bool,
    pub opaque_uid: Option<String>,
    pub opaque_expires_at: Option<i64>,
    pub opaque_observed_at: Option<i64>,
    pub running: bool,
    pub writable: bool,
    pub stale: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum CaptureOutcome {
    Updated { account: Value, holder: HolderKind },
    OpaqueNewer { holder: HolderKind, reason: String },
    None,
}

#[derive(Debug, Clone, Default)]
pub struct BroadcastReport {
    pub wrote: Vec<HolderKind>,
    pub skipped_running: Vec<HolderKind>,
    pub failed: Vec<(HolderKind, String)>,
    pub cleared: Vec<(HolderKind, Option<String>)>,
    pub env_synced: bool,
}

impl BroadcastReport {
    pub fn has_failures(&self) -> bool {
        !self.failed.is_empty()
    }
}

// ---------------------------------------------------------------------------
// 兼容旧版 refresh.rs 的纯函数（同时供现有单测使用）
// ---------------------------------------------------------------------------

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClientCredential {
    pub(crate) source: &'static str,
    pub(crate) access_token: String,
    pub(crate) refresh_token: String,
    pub(crate) expires_at: i64,
}

const EPOCH_MS_THRESHOLD: i64 = 10_000_000_000;

pub(crate) fn epoch_ms(value: Option<&Value>) -> Option<i64> {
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

pub(crate) fn jwt_exp_ms(token: &str) -> Option<i64> {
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

fn token_str(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
}

fn pointer_token_str(value: &Value, pointer: &str) -> Option<String> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
}

fn account_uid(account: &Value) -> Option<String> {
    account
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|uid| !uid.is_empty())
        .map(str::to_string)
}

fn account_access_token(account: &Value) -> Option<String> {
    token_str(account, "access_token")
}

fn account_refresh_token(account: &Value) -> Option<String> {
    token_str(account, "refresh_token")
}

fn account_expires_at(account: &Value) -> Option<i64> {
    epoch_ms(account.get("expiresAt")).or_else(|| {
        account_access_token(account)
            .as_deref()
            .and_then(jwt_exp_ms)
    })
}

fn account_refreshed_at(account: &Value) -> Option<i64> {
    epoch_ms(account.get("credentialUpdatedAt")).or_else(|| epoch_ms(account.get("refreshedAt")))
}

/// 旧版 #313 单测使用的 secret 解析：按 uid 精确匹配，不接受别的账号。
#[cfg(test)]
pub(crate) fn client_credential_from_secret(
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

/// 旧版 #313 采纳规则：只有「到期更晚且令牌确实不同」才采纳。
#[cfg(test)]
pub(crate) fn adopt_newer_client_credential(
    account: &Value,
    candidate: &ClientCredential,
) -> Option<Value> {
    let current_exp = account_expires_at(account).unwrap_or(0);
    if candidate.expires_at <= current_exp.saturating_add(1000) {
        return None;
    }
    let same_access =
        account_access_token(account).as_deref() == Some(candidate.access_token.as_str());
    let same_refresh =
        account_refresh_token(account).as_deref() == Some(candidate.refresh_token.as_str());
    if same_access && same_refresh {
        return None;
    }
    let mut updated = account.clone();
    let map = updated.as_object_mut()?;
    map.insert("access_token".to_string(), json!(candidate.access_token));
    map.insert("refresh_token".to_string(), json!(candidate.refresh_token));
    map.insert("expiresAt".to_string(), json!(candidate.expires_at));
    map.insert("refreshedAt".to_string(), json!(now_ms()));
    map.insert("credentialUpdatedAt".to_string(), json!(now_ms()));
    map.insert(
        "credentialSource".to_string(),
        json!(format!("client:{}", candidate.source)),
    );
    map.remove("needs_relogin");
    map.remove("needs_relogin_reason");
    map.remove("refresh_transient_error");
    Some(updated)
}

/// 旧版 #313 反向回写判定（保留给测试/兼容）。
#[cfg(test)]
pub(crate) fn client_auth_needs_writeback(account: &Value, current: &Value) -> bool {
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

/// 旧版 #335 共生判定：只认同一个 uid。
#[cfg(test)]
pub(crate) fn shares_client_account(account: &Value, current: Option<&Value>) -> bool {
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

// ---------------------------------------------------------------------------
// 路径与解析
// ---------------------------------------------------------------------------

pub(crate) fn cli_auth_file_candidates() -> Vec<PathBuf> {
    let home = home_dir();
    #[cfg(target_os = "windows")]
    {
        vec![
            home.join("AppData/Local/CodeBuddyExtension/Data/Public/auth")
                .join(CLI_AUTH_FILENAME),
            home.join("AppData/Roaming/CodeBuddyExtension/Data/Public/auth")
                .join(CLI_AUTH_FILENAME),
        ]
    }
    #[cfg(target_os = "macos")]
    {
        vec![home
            .join("Library/Application Support/CodeBuddyExtension/Data/Public/auth")
            .join(CLI_AUTH_FILENAME)]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        vec![
            home.join(".local/share/CodeBuddyExtension/Data/Public/auth")
                .join(CLI_AUTH_FILENAME),
            home.join(".config/CodeBuddyExtension/Data/Public/auth")
                .join(CLI_AUTH_FILENAME),
        ]
    }
}

pub fn cli_auth_file_path() -> PathBuf {
    let candidates = cli_auth_file_candidates();
    candidates
        .iter()
        .find(|path| path.exists())
        .cloned()
        .unwrap_or_else(|| candidates[0].clone())
}

fn logout_marker_path_for(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".logged-out");
    PathBuf::from(os)
}

fn uid_from_secret_value(value: &Value) -> Option<String> {
    for pointer in ["/uid", "/account/uid", "/account/id", "/auth/uid"] {
        if let Some(uid) = value
            .pointer(pointer)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|uid| !uid.is_empty())
        {
            return Some(uid.to_string());
        }
    }
    let access = value
        .get("accessToken")
        .or_else(|| value.get("access_token"))
        .or_else(|| value.get("token"))
        .and_then(Value::as_str)
        .map(str::trim)?;
    let (prefix, suffix) = access.split_once('+')?;
    let prefix = prefix.trim();
    (!prefix.is_empty() && !suffix.trim().is_empty()).then(|| prefix.to_string())
}

fn observed_time_from_secret(value: &Value) -> Option<i64> {
    epoch_ms(value.pointer("/auth/lastRefreshTime"))
        .or_else(|| epoch_ms(value.get("lastRefreshTime")))
        .or_else(|| epoch_ms(value.pointer("/auth/lastRefreshAt")))
}

/// 解析扩展/IDE/JetBrains 的 secret JSON 为（uid, 可读代次 / 加密信封不透明信息）。
fn parse_secret_observation(
    secret: &str,
    holder: HolderKind,
) -> (
    Option<String>,
    Option<Generation>,
    bool,
    Option<i64>,
    Option<i64>,
) {
    let Ok(value) = serde_json::from_str::<Value>(secret.trim()) else {
        return (None, None, true, None, None);
    };
    let uid = uid_from_secret_value(&value);
    let raw_access = value
        .get("token")
        .or_else(|| value.get("access_token"))
        .or_else(|| value.get("accessToken"))
        .or_else(|| value.pointer("/auth/accessToken"))
        .or_else(|| value.pointer("/account/accessToken"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty());
    let access_token = raw_access.map(|raw| {
        raw.split_once('+')
            .map(|(_, suffix)| suffix.trim())
            .filter(|suffix| !suffix.is_empty())
            .unwrap_or(raw)
            .to_string()
    });
    let refresh_token = value
        .get("refreshToken")
        .or_else(|| value.get("refresh_token"))
        .or_else(|| value.pointer("/auth/refreshToken"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string);
    let expires_at = epoch_ms(value.get("expiresAt"))
        .or_else(|| epoch_ms(value.pointer("/auth/expiresAt")))
        .or_else(|| access_token.as_deref().and_then(jwt_exp_ms));
    let observed_at = observed_time_from_secret(&value);

    if let (Some(uid), Some(access_token), Some(refresh_token)) =
        (uid.clone(), access_token.clone(), refresh_token.clone())
    {
        // 有完整明文代次；缺 expiresAt 时也保留 observed_at 供后续比较。
        if expires_at.is_some() || observed_at.is_some() {
            return (
                Some(uid.clone()),
                Some(Generation {
                    holder,
                    uid,
                    access_token,
                    refresh_token,
                    expires_at: expires_at.or(observed_at),
                    observed_at,
                }),
                false,
                None,
                None,
            );
        }
        return (Some(uid), None, true, expires_at, observed_at);
    }
    // 有账号归属但 token 是信封对象 / 缺 refresh_token：标记为不可读，交决定层保守处理。
    let opaque = uid.is_some() || access_token.is_some() || refresh_token.is_some();
    (uid, None, opaque, expires_at, observed_at)
}

/// 从 WorkBuddy 客户端导入结果提取（uid, 代次/不透明信息）。
fn parse_workbuddy_account_observation(
    current: &Value,
    holder: HolderKind,
) -> (
    Option<String>,
    Option<Generation>,
    bool,
    Option<i64>,
    Option<i64>,
) {
    let uid = account_uid(current);
    let raw = current.get("auth_raw").unwrap_or(&Value::Null);
    let observed_at = epoch_ms(raw.pointer("/auth/lastRefreshTime"))
        .or_else(|| epoch_ms(raw.get("lastRefreshTime")))
        .or_else(|| epoch_ms(current.pointer("/auth_raw/lastRefreshTime")));
    let expires_at = account_expires_at(current);
    let access = account_access_token(current);
    let refresh = account_refresh_token(current);
    if let (Some(uid), Some(access), Some(refresh)) = (uid.clone(), access, refresh) {
        return (
            Some(uid.clone()),
            Some(Generation {
                holder,
                uid,
                access_token: access,
                refresh_token: refresh,
                expires_at: expires_at.or(observed_at),
                observed_at,
            }),
            false,
            None,
            None,
        );
    }
    let opaque = uid.is_some()
        && (current.get("access_token").is_some_and(|v| v.is_object())
            || current.get("refresh_token").is_some_and(|v| v.is_object()));
    (uid, None, opaque, expires_at, observed_at)
}

/// 解析 CLI 文件认证的 auth JSON。
fn parse_cli_auth_value(
    value: &Value,
    holder: HolderKind,
) -> (
    Option<String>,
    Option<Generation>,
    bool,
    Option<i64>,
    Option<i64>,
) {
    let uid = value
        .pointer("/account/uid")
        .or_else(|| value.pointer("/account/id"))
        .or_else(|| value.get("uid"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|uid| !uid.is_empty())
        .map(str::to_string);
    let access = pointer_token_str(value, "/auth/accessToken")
        .or_else(|| pointer_token_str(value, "/auth/access_token"))
        .or_else(|| pointer_token_str(value, "/accessToken"))
        .or_else(|| pointer_token_str(value, "/access_token"));
    let refresh = pointer_token_str(value, "/auth/refreshToken")
        .or_else(|| pointer_token_str(value, "/auth/refresh_token"))
        .or_else(|| pointer_token_str(value, "/refreshToken"))
        .or_else(|| pointer_token_str(value, "/refresh_token"));
    let expires_at = epoch_ms(value.pointer("/auth/expiresAt"))
        .or_else(|| epoch_ms(value.pointer("/auth/expires_at")))
        .or_else(|| epoch_ms(value.get("expiresAt")))
        .or_else(|| access.as_deref().and_then(jwt_exp_ms));
    let observed_at = epoch_ms(value.pointer("/auth/lastRefreshTime"))
        .or_else(|| epoch_ms(value.get("lastRefreshTime")));
    if let (Some(uid), Some(access), Some(refresh)) = (uid.clone(), access, refresh) {
        return (
            Some(uid.clone()),
            Some(Generation {
                holder,
                uid,
                access_token: access,
                refresh_token: refresh,
                expires_at: expires_at.or(observed_at),
                observed_at,
            }),
            false,
            None,
            None,
        );
    }
    let opaque = uid.is_some()
        && (value
            .pointer("/auth/accessToken")
            .is_some_and(|v| v.is_object())
            || value
                .pointer("/auth/refreshToken")
                .is_some_and(|v| v.is_object()));
    (uid, None, opaque, expires_at, observed_at)
}

// ---------------------------------------------------------------------------
// 观测与决策
// ---------------------------------------------------------------------------

fn probe_cli_running() -> bool {
    #[cfg(test)]
    if crate::modules::config::home_override_dir().is_some() {
        return false;
    }
    codebuddy_cli::cli_process_running()
}

fn process_probes_enabled() -> bool {
    #[cfg(test)]
    {
        crate::modules::config::home_override_dir().is_none()
    }
    #[cfg(not(test))]
    {
        true
    }
}

fn observation_for_generation(gen: Generation, running: bool, writable: bool) -> HolderObservation {
    HolderObservation {
        holder: gen.holder,
        uid: Some(gen.uid.clone()),
        generation: Some(gen),
        opaque: false,
        opaque_uid: None,
        opaque_expires_at: None,
        opaque_observed_at: None,
        running,
        writable,
        stale: false,
        error: None,
    }
}

fn observation_from_parsed(
    holder: HolderKind,
    expected_uid: &str,
    parsed: (
        Option<String>,
        Option<Generation>,
        bool,
        Option<i64>,
        Option<i64>,
    ),
    running: bool,
    writable: bool,
) -> Option<HolderObservation> {
    let (uid, generation, opaque, opaque_expires_at, opaque_observed_at) = parsed;
    let uid_matches = uid.as_deref() == Some(expected_uid);
    if let Some(generation) = generation {
        if uid_matches {
            return Some(observation_for_generation(generation, running, writable));
        }
        return None;
    }
    if opaque && (uid_matches || uid.is_none()) {
        return Some(HolderObservation {
            holder,
            uid,
            generation: None,
            opaque: true,
            opaque_uid: None,
            opaque_expires_at,
            opaque_observed_at,
            running,
            writable,
            stale: false,
            error: None,
        });
    }
    None
}

/// 读取本机所有持有者与目标账号相关的观测结果。
pub fn observe_for_account(region: Region, account: &Value) -> Vec<HolderObservation> {
    let Some(uid) = account_uid(account) else {
        return Vec::new();
    };
    let mut observations: Vec<HolderObservation> = Vec::new();

    // 1) WorkBuddy 桌面端 auth 文件
    let wb_running =
        process_probes_enabled() && process::is_workbuddy_running_for_session_write(region);
    if let Some(current) = auth_file::import_from_auth_file_for(region) {
        let parsed = parse_workbuddy_account_observation(&current, HolderKind::WorkBuddyDesktop);
        if let Some(obs) =
            observation_from_parsed(HolderKind::WorkBuddyDesktop, &uid, parsed, wb_running, true)
        {
            observations.push(obs);
        }
    }

    // 2) CodeBuddy CN / 国际版 IDE
    let (ide_holder, ide_flavor, ide_running) = match region {
        Region::Cn => (
            HolderKind::CodeBuddyIdeCn,
            vscode_cn_inject::CodeBuddyIdeFlavor::Cn,
            process_probes_enabled() && codebuddy_cn_ide::is_codebuddy_cn_running(),
        ),
        Region::Global => (
            HolderKind::CodeBuddyIdeIntl,
            vscode_cn_inject::CodeBuddyIdeFlavor::Intl,
            process_probes_enabled() && codebuddy_ide_session::intl_ide_running_for_holders(),
        ),
    };
    match vscode_cn_inject::read_codebuddy_ide_secret(ide_flavor, None) {
        Ok(Some(secret)) => {
            let parsed = parse_secret_observation(&secret, ide_holder);
            if let Some(obs) = observation_from_parsed(ide_holder, &uid, parsed, ide_running, true)
            {
                observations.push(obs);
            }
        }
        Ok(None) => {}
        Err(error) => {
            let row_present =
                vscode_cn_inject::has_secret_row_for(ide_flavor.target(), None).unwrap_or(false);
            if row_present {
                observations.push(HolderObservation {
                    holder: ide_holder,
                    uid: None,
                    generation: None,
                    opaque: true,
                    opaque_uid: None,
                    opaque_expires_at: None,
                    opaque_observed_at: None,
                    running: ide_running,
                    writable: true,
                    stale: false,
                    error: Some(format!("{} secret 无法读取：{error}", ide_holder.label())),
                });
            }
        }
    }

    // 3) VS Code CodeBuddy 扩展（仅 CN 账号域）
    if region == Region::Cn {
        let running = process_probes_enabled() && vscode_ext::is_vscode_running();
        match vscode_ext::observe_secret_for_holders() {
            Ok(Some(secret)) => {
                let parsed = parse_secret_observation(&secret, HolderKind::VscodeExt);
                if let Some(obs) =
                    observation_from_parsed(HolderKind::VscodeExt, &uid, parsed, running, true)
                {
                    observations.push(obs);
                }
            }
            Ok(None) => {}
            Err(error) => {
                let locatable = !error.contains("无法定位");
                if locatable && vscode_ext::secret_row_present_for_holders() {
                    observations.push(HolderObservation {
                        holder: HolderKind::VscodeExt,
                        uid: None,
                        generation: None,
                        opaque: true,
                        opaque_uid: None,
                        opaque_expires_at: None,
                        opaque_observed_at: None,
                        running,
                        writable: true,
                        stale: false,
                        error: Some(format!("VS Code secret 无法读取：{error}")),
                    });
                }
            }
        }
    }

    // 4) JetBrains 插件 secret-storage.xml
    let jb_running = process_probes_enabled() && jetbrains::any_running_for_holders();
    for secret in jetbrains::observe_session_secrets_for_holders() {
        let parsed = parse_secret_observation(&secret, HolderKind::JetBrains);
        if let Some(obs) =
            observation_from_parsed(HolderKind::JetBrains, &uid, parsed, jb_running, true)
        {
            observations.push(obs);
        }
    }

    // 5) CodeBuddy CLI 文件认证
    let cli_running = probe_cli_running();
    let cli_path = cli_auth_file_path();
    if cli_path.exists() {
        match std::fs::read_to_string(&cli_path)
            .map_err(|error| error.to_string())
            .and_then(|text| {
                serde_json::from_str::<Value>(&text).map_err(|error| error.to_string())
            }) {
            Ok(value) => {
                let parsed = parse_cli_auth_value(&value, HolderKind::CodeBuddyCliFile);
                if let Some(obs) = observation_from_parsed(
                    HolderKind::CodeBuddyCliFile,
                    &uid,
                    parsed,
                    cli_running,
                    true,
                ) {
                    observations.push(obs);
                }
            }
            Err(error) => observations.push(HolderObservation {
                holder: HolderKind::CodeBuddyCliFile,
                uid: None,
                generation: None,
                opaque: true,
                opaque_uid: None,
                opaque_expires_at: None,
                opaque_observed_at: None,
                running: cli_running,
                writable: true,
                stale: false,
                error: Some(format!("CodeBuddy CLI 登录文件无法解析：{error}")),
            }),
        }
    }

    // 6) CodeBuddy CLI env 桥接（只同步 access token，不参与 refresh_token 代次比较）
    let bridge = codebuddy_cli::bridge_state_for_holders();
    if !bridge.gateway_mode {
        let active_id = codebuddy_cli::active_account_id_for_holders();
        let account_id = account.get("id").and_then(Value::as_str);
        let active_matches = active_id.as_deref().is_some_and(|active| {
            Some(active) == account_id
                || account_id.is_none()
                || account_uid(account).as_deref() == Some(active)
        });
        if active_matches && (bridge.env_token.is_some() || bridge.helper_configured) {
            let expected_access = account_access_token(account);
            let stale = bridge
                .env_token
                .as_deref()
                .map(|token| expected_access.as_deref() != Some(token))
                .unwrap_or(false);
            observations.push(HolderObservation {
                holder: HolderKind::CodeBuddyCliEnv,
                uid: Some(uid.clone()),
                generation: None,
                opaque: false,
                opaque_uid: None,
                opaque_expires_at: None,
                opaque_observed_at: None,
                running: cli_running,
                writable: bridge.env_token.is_some(),
                stale,
                error: None,
            });
        }
    }

    observations
}

/// 判断候选代次是否比账号库当前代次更新。
fn generation_is_newer(account: &Value, generation: &Generation) -> bool {
    let same_access =
        account_access_token(account).as_deref() == Some(generation.access_token.as_str());
    let same_refresh =
        account_refresh_token(account).as_deref() == Some(generation.refresh_token.as_str());
    if same_access && same_refresh {
        return false;
    }
    let current_exp = account_expires_at(account);
    let current_at = account_refreshed_at(account);
    if let (Some(candidate_exp), Some(current_exp)) = (generation.expires_at, current_exp) {
        if candidate_exp > current_exp.saturating_add(1000) {
            return true;
        }
    } else if generation.expires_at.is_some() && current_exp.is_none() {
        return true;
    }
    if let (Some(candidate_at), Some(current_at)) = (generation.observed_at, current_at) {
        if candidate_at > current_at.saturating_add(1000) {
            return true;
        }
    }
    // 其它情况（候选更旧或无法判定）：不作为新代采纳，后续广播会覆盖旧代。
    false
}

fn adopt_generation(account: &Value, generation: &Generation) -> Option<Value> {
    let same_access =
        account_access_token(account).as_deref() == Some(generation.access_token.as_str());
    let same_refresh =
        account_refresh_token(account).as_deref() == Some(generation.refresh_token.as_str());
    if same_access && same_refresh {
        return None;
    }
    let mut updated = account.clone();
    let map = updated.as_object_mut()?;
    map.insert("access_token".to_string(), json!(generation.access_token));
    map.insert("refresh_token".to_string(), json!(generation.refresh_token));
    if let Some(expires_at) = generation.expires_at {
        map.insert("expiresAt".to_string(), json!(expires_at));
    }
    map.insert("refreshedAt".to_string(), json!(now_ms()));
    map.insert("credentialUpdatedAt".to_string(), json!(now_ms()));
    map.insert(
        "credentialSource".to_string(),
        json!(format!("client:{}", generation.holder.as_str())),
    );
    map.remove("needs_relogin");
    map.remove("needs_relogin_reason");
    map.remove("refresh_transient_error");
    Some(updated)
}

/// 基于观测结果决定是否回捕更新代次。
pub fn decide_capture(account: &Value, observations: &[HolderObservation]) -> CaptureOutcome {
    let Some(uid) = account_uid(account) else {
        return CaptureOutcome::None;
    };
    // 不可读登录态：只有归属明确是同 uid 或完全无法确认时才阻断；确认属于别的 uid 不阻断。
    for obs in observations {
        if !obs.opaque {
            continue;
        }
        let same_or_unknown = match obs.opaque_uid.as_deref().or(obs.uid.as_deref()) {
            Some(found) => found == uid,
            None => true,
        };
        if same_or_unknown {
            return CaptureOutcome::OpaqueNewer {
                holder: obs.holder,
                reason: obs.error.clone().unwrap_or_else(|| {
                    format!(
                        "{}持有同一账号的更新凭据，但当前无法读取（加密信封不可解锁或存储损坏）",
                        obs.holder.label()
                    )
                }),
            };
        }
    }

    let mut best: Option<&Generation> = None;
    for obs in observations {
        let Some(gen) = obs.generation.as_ref() else {
            continue;
        };
        if gen.uid != uid || !generation_is_newer(account, gen) {
            continue;
        }
        let candidate_key = (gen.observed_at.unwrap_or(0), gen.expires_at.unwrap_or(0));
        let replace = match best {
            None => true,
            Some(current) => {
                let key = (
                    current.observed_at.unwrap_or(0),
                    current.expires_at.unwrap_or(0),
                );
                candidate_key > key
            }
        };
        if replace {
            best = Some(gen);
        }
    }

    if let Some(gen) = best {
        if let Some(updated) = adopt_generation(account, gen) {
            return CaptureOutcome::Updated {
                account: updated,
                holder: gen.holder,
            };
        }
    }
    CaptureOutcome::None
}

/// 一次性完成观测 + 决策，供刷新/切换调用。
pub fn reconcile_for_account(region: Region, account: &Value) -> CaptureOutcome {
    let observations = observe_for_account(region, account);
    decide_capture(account, &observations)
}

/// 返回正在运行且与账号相关的持有者（探测失败也已按运行中写入 observation.running）。
pub fn running_holder(observations: &[HolderObservation]) -> Option<HolderKind> {
    observations
        .iter()
        .find(|obs| obs.running)
        .map(|obs| obs.holder)
}

/// CLI env 桥接 token 与账号库不一致且存在 CLI 文件登录态时的冲突说明。
pub fn cli_env_conflict(observations: &[HolderObservation]) -> Option<String> {
    let env = observations
        .iter()
        .find(|obs| obs.holder == HolderKind::CodeBuddyCliEnv)?;
    if !env.stale {
        return None;
    }
    let file = observations
        .iter()
        .find(|obs| obs.holder == HolderKind::CodeBuddyCliFile && obs.generation.is_some());
    file.map(|_| {
        "检测到 CodeBuddy CLI 同时存在 settings.json 的 CODEBUDDY_AUTH_TOKEN 与文件登录态；环境变量会覆盖 CLI 自己的登录，请清理残留 env 或让本工具统一托管".to_string()
    })
}

// ---------------------------------------------------------------------------
// 写回与广播
// ---------------------------------------------------------------------------

fn update_cli_auth_file(account: &Value) -> Result<bool, String> {
    let path = cli_auth_file_path();
    if !path.exists() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("读取 CLI 登录文件失败 {}: {error}", path.display()))?;
    let mut value: Value =
        serde_json::from_str(&text).map_err(|error| format!("解析 CLI 登录文件失败: {error}"))?;
    let current_uid = value
        .pointer("/account/uid")
        .or_else(|| value.pointer("/account/id"))
        .or_else(|| value.get("uid"))
        .and_then(Value::as_str);
    let Some(uid) = account_uid(account) else {
        return Ok(false);
    };
    if current_uid != Some(uid.as_str()) {
        return Ok(false);
    }
    let (Some(access_token), Some(refresh_token)) = (
        account_access_token(account),
        account_refresh_token(account),
    ) else {
        return Ok(false);
    };
    let object = value
        .as_object_mut()
        .ok_or_else(|| "CLI 登录文件顶层不是对象".to_string())?;
    let auth = object
        .entry("auth")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| "CLI 登录文件 auth 字段不是对象".to_string())?;
    auth.insert("accessToken".to_string(), json!(access_token));
    auth.insert("refreshToken".to_string(), json!(refresh_token));
    if let Some(expires_at) = account.get("expiresAt").and_then(Value::as_i64) {
        auth.insert("expiresAt".to_string(), json!(expires_at));
    }
    if let Some(refresh_expires_at) = account.get("refreshExpiresAt").and_then(Value::as_i64) {
        auth.insert("refreshExpiresAt".to_string(), json!(refresh_expires_at));
    }
    auth.insert("lastRefreshTime".to_string(), json!(now_ms()));
    let serialized = serde_json::to_string_pretty(&value)
        .map_err(|error| format!("序列化 CLI 登录文件失败: {error}"))?;
    atomic_write(&path, &serialized)
        .map_err(|error| format!("写入 CLI 登录文件失败 {}: {error}", path.display()))?;
    Ok(true)
}

fn clear_cli_auth_file() -> Result<(), String> {
    let path = cli_auth_file_path();
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("清理 CLI 登录文件失败: {error}")),
    }
    let marker = logout_marker_path_for(&path);
    if let Some(parent) = marker.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    atomic_write(&marker, &format!("{}\n", now_ms()))
        .map(|_| ())
        .map_err(|error| format!("写入 CLI 登出标记失败: {error}"))
}

/// 写回失败时清掉该持有者的旧会话，避免旧 refresh_token 残留下次再撞 12153。
pub fn clear_stale_holder(region: Region, uid: &str, holder: HolderKind) -> Result<(), String> {
    match holder {
        HolderKind::WorkBuddyDesktop => auth_file::mark_logged_out_for_holders(region),
        HolderKind::CodeBuddyIdeCn => vscode_cn_inject::inject_codebuddy_ide_secret(
            vscode_cn_inject::CodeBuddyIdeFlavor::Cn,
            "{}",
            None,
        )
        .map(|_| ()),
        HolderKind::CodeBuddyIdeIntl => codebuddy_ide_session::clear_intl_session_for_holders(),
        HolderKind::VscodeExt => vscode_ext::clear_session_for_holders(),
        HolderKind::JetBrains => jetbrains::clear_session_for_holders(uid).map(|_| ()),
        HolderKind::CodeBuddyCliFile => clear_cli_auth_file(),
        HolderKind::CodeBuddyCliEnv => {
            Err("CLI env 桥接无法自动清除，请在设置中清理残留".to_string())
        }
    }
}

fn same_generation_in_current(account: &Value, current: &Value) -> bool {
    account_access_token(account).as_deref()
        == Some(
            current
                .get("access_token")
                .and_then(Value::as_str)
                .unwrap_or(""),
        )
        && account_refresh_token(account).as_deref()
            == Some(
                current
                    .get("refresh_token")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
}

/// 把新代广播到所有同 uid 持有者；写失败清掉旧会话并记入报告。
pub fn broadcast_generation(region: Region, account: &Value) -> BroadcastReport {
    let mut report = BroadcastReport::default();
    let Some(uid) = account_uid(account) else {
        return report;
    };
    let Some(access_token) = account_access_token(account) else {
        return report;
    };
    let Some(refresh_token) = account_refresh_token(account) else {
        return report;
    };

    // 1) WorkBuddy 桌面端 auth 文件
    let wb_running =
        process_probes_enabled() && process::is_workbuddy_running_for_session_write(region);
    if let Some(current) = auth_file::import_from_auth_file_for(region) {
        let current_uid = account_uid(&current);
        if current_uid.as_deref() == Some(uid.as_str())
            && !same_generation_in_current(account, &current)
        {
            if wb_running {
                report.skipped_running.push(HolderKind::WorkBuddyDesktop);
            } else if let Err(error) = auth_file::write_account_to_auth_file_for(region, account) {
                report.failed.push((HolderKind::WorkBuddyDesktop, error));
                match clear_stale_holder(region, &uid, HolderKind::WorkBuddyDesktop) {
                    Ok(()) => report.cleared.push((HolderKind::WorkBuddyDesktop, None)),
                    Err(clear_error) => report
                        .cleared
                        .push((HolderKind::WorkBuddyDesktop, Some(clear_error))),
                }
            } else {
                report.wrote.push(HolderKind::WorkBuddyDesktop);
            }
        }
    }

    // 2) CodeBuddy IDE（当前 region 对应档位）
    let (ide_holder, ide_flavor, ide_running) = match region {
        Region::Cn => (
            HolderKind::CodeBuddyIdeCn,
            vscode_cn_inject::CodeBuddyIdeFlavor::Cn,
            process_probes_enabled() && codebuddy_cn_ide::is_codebuddy_cn_running(),
        ),
        Region::Global => (
            HolderKind::CodeBuddyIdeIntl,
            vscode_cn_inject::CodeBuddyIdeFlavor::Intl,
            process_probes_enabled() && codebuddy_ide_session::intl_ide_running_for_holders(),
        ),
    };
    if let Ok(Some(secret)) = vscode_cn_inject::read_codebuddy_ide_secret(ide_flavor, None) {
        let (secret_uid, generation, _, _, _) = parse_secret_observation(&secret, ide_holder);
        let same_uid = secret_uid.as_deref() == Some(uid.as_str());
        let already_same = generation.as_ref().is_some_and(|gen| {
            gen.access_token == access_token && gen.refresh_token == refresh_token
        });
        if same_uid && !already_same {
            if ide_running {
                report.skipped_running.push(ide_holder);
            } else {
                let payload = match region {
                    Region::Cn => codebuddy_cn_ide::build_session_json(account),
                    Region::Global => {
                        // 国际版载荷构造在 codebuddy_ide_session 内；通过临时账号写回接口完成。
                        // 这里复用其 write 函数，不直接拼接 domain 映射。
                        String::new()
                    }
                };
                let result = if region == Region::Cn {
                    vscode_cn_inject::inject_codebuddy_ide_secret(
                        vscode_cn_inject::CodeBuddyIdeFlavor::Cn,
                        &payload,
                        None,
                    )
                    .map(|_| ())
                } else {
                    codebuddy_ide_session::write_intl_generation_for_holders(account)
                };
                if let Err(error) = result {
                    report.failed.push((ide_holder, error));
                    match clear_stale_holder(region, &uid, ide_holder) {
                        Ok(()) => report.cleared.push((ide_holder, None)),
                        Err(clear_error) => report.cleared.push((ide_holder, Some(clear_error))),
                    }
                } else {
                    report.wrote.push(ide_holder);
                }
            }
        }
    }

    // 3) VS Code 扩展（仅 CN）
    if region == Region::Cn {
        let running = process_probes_enabled() && vscode_ext::is_vscode_running();
        if let Ok(Some(secret)) = vscode_ext::observe_secret_for_holders() {
            let (secret_uid, generation, _, _, _) =
                parse_secret_observation(&secret, HolderKind::VscodeExt);
            let same_uid = secret_uid.as_deref() == Some(uid.as_str());
            let already_same = generation.as_ref().is_some_and(|gen| {
                gen.access_token == access_token && gen.refresh_token == refresh_token
            });
            if same_uid && !already_same {
                if running {
                    report.skipped_running.push(HolderKind::VscodeExt);
                } else if let Err(error) = vscode_ext::write_generation_for_holders(account) {
                    report.failed.push((HolderKind::VscodeExt, error));
                    match clear_stale_holder(region, &uid, HolderKind::VscodeExt) {
                        Ok(()) => report.cleared.push((HolderKind::VscodeExt, None)),
                        Err(clear_error) => report
                            .cleared
                            .push((HolderKind::VscodeExt, Some(clear_error))),
                    }
                } else {
                    report.wrote.push(HolderKind::VscodeExt);
                }
            }
        }
    }

    // 4) JetBrains 插件
    let jb_matching = jetbrains::observe_session_secrets_for_holders()
        .into_iter()
        .any(|secret| {
            let (secret_uid, generation, _, _, _) =
                parse_secret_observation(&secret, HolderKind::JetBrains);
            if secret_uid.as_deref() != Some(uid.as_str()) {
                return false;
            }
            !generation.as_ref().is_some_and(|gen| {
                gen.access_token == access_token && gen.refresh_token == refresh_token
            })
        });
    if jb_matching {
        if process_probes_enabled() && jetbrains::any_running_for_holders() {
            report.skipped_running.push(HolderKind::JetBrains);
        } else {
            match jetbrains::write_generation_for_holders(&uid, account) {
                Ok(written) if written > 0 => report.wrote.push(HolderKind::JetBrains),
                Ok(_) => {}
                Err(error) => {
                    report.failed.push((HolderKind::JetBrains, error));
                    match clear_stale_holder(region, &uid, HolderKind::JetBrains) {
                        Ok(()) => report.cleared.push((HolderKind::JetBrains, None)),
                        Err(clear_error) => report
                            .cleared
                            .push((HolderKind::JetBrains, Some(clear_error))),
                    }
                }
            }
        }
    }

    // 5) CodeBuddy CLI 文件认证
    let cli_running = probe_cli_running();
    let cli_path = cli_auth_file_path();
    if cli_path.exists() {
        if let Ok(text) = std::fs::read_to_string(&cli_path) {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                let (secret_uid, generation, _, _, _) =
                    parse_cli_auth_value(&value, HolderKind::CodeBuddyCliFile);
                let same_uid = secret_uid.as_deref() == Some(uid.as_str());
                let already_same = generation.as_ref().is_some_and(|gen| {
                    gen.access_token == access_token && gen.refresh_token == refresh_token
                });
                if same_uid && !already_same {
                    if cli_running {
                        report.skipped_running.push(HolderKind::CodeBuddyCliFile);
                    } else {
                        match update_cli_auth_file(account) {
                            Ok(true) => report.wrote.push(HolderKind::CodeBuddyCliFile),
                            Ok(false) => {}
                            Err(error) => {
                                report.failed.push((HolderKind::CodeBuddyCliFile, error));
                                match clear_stale_holder(region, &uid, HolderKind::CodeBuddyCliFile)
                                {
                                    Ok(()) => {
                                        report.cleared.push((HolderKind::CodeBuddyCliFile, None))
                                    }
                                    Err(clear_error) => report
                                        .cleared
                                        .push((HolderKind::CodeBuddyCliFile, Some(clear_error))),
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 6) CLI env 桥接：活跃账号就是当前账号时同步 settings.json
    let bridge = codebuddy_cli::bridge_state_for_holders();
    if !bridge.gateway_mode
        && (bridge.env_token.is_some() || bridge.helper_configured)
        && codebuddy_cli::active_account_id_for_holders()
            .as_deref()
            .is_some_and(|active| {
                account.get("id").and_then(Value::as_str) == Some(active) || uid == active
            })
    {
        match codebuddy_cli::sync_env_token_for_account(account) {
            Ok(true) => report.env_synced = true,
            Ok(false) => {}
            Err(error) => report.failed.push((HolderKind::CodeBuddyCliEnv, error)),
        }
    }

    if !report.wrote.is_empty() || report.env_synced {
        runtime_log::info(
            "credential",
            format!(
                "凭据新代已同步到持有者（uid={uid}，写入 {:?}{}）",
                report.wrote,
                if report.env_synced {
                    "，CLI env 已更新"
                } else {
                    ""
                }
            ),
        );
    }
    if !report.skipped_running.is_empty() {
        runtime_log::info(
            "credential",
            format!(
                "凭据新代跳过运行中的持有者（uid={uid}，跳过 {:?}；未强制改写其会话，重启客户端后生效）",
                report.skipped_running
            ),
        );
    }
    for (holder, error) in &report.failed {
        runtime_log::warn(
            "credential",
            format!("凭据新代写回 {} 失败（uid={uid}）：{error}", holder.label()),
        );
    }
    for (holder, error) in &report.cleared {
        match error {
            Some(error) => runtime_log::warn(
                "credential",
                format!("清理 {} 旧会话失败（uid={uid}）：{error}", holder.label()),
            ),
            None => runtime_log::warn(
                "credential",
                format!(
                    "已清理 {} 旧会话，避免旧 refresh_token 残留（uid={uid}）",
                    holder.label()
                ),
            ),
        }
    }
    if report.has_failures() && report.wrote.is_empty() && !report.env_synced {
        runtime_log::warn(
            "credential",
            format!("账号 {uid} 新代凭据未能同步到任何持有者，后续刷新前将重新回捕/阻断"),
        );
    }
    report
}

/// 切换/写入客户端前使用：返回可安全写入的最新账号，或明确冲突原因。
pub fn reconcile_before_write(region: Region, account: &Value) -> Result<Value, String> {
    match reconcile_for_account(region, account) {
        CaptureOutcome::Updated { account, .. } => Ok(account),
        CaptureOutcome::OpaqueNewer { holder, reason } => Err(format!(
            "{} 持有同一账号的更新凭据且不可读，已拒绝覆盖：{reason}",
            holder.label()
        )),
        CaptureOutcome::None => Ok(account.clone()),
    }
}

/// 切换/写入客户端前：回捕目标账号最新代次并落库，返回可安全写入的账号。
pub fn reconcile_and_persist_if_needed(region: Region, account: &Value) -> Result<Value, String> {
    match reconcile_for_account(region, account) {
        CaptureOutcome::Updated {
            account: updated, ..
        } => crate::modules::account::save_client_captured_account_for(region, updated)
            .map_err(|error| format!("回捕目标账号更新代次落库失败：{error}")),
        CaptureOutcome::OpaqueNewer { holder, reason } => Err(format!(
            "{} 持有同一账号的更新凭据且不可读，已拒绝覆盖：{reason}",
            holder.label()
        )),
        CaptureOutcome::None => Ok(account.clone()),
    }
}

/// 切换前把客户端当前登录 secret 回捕进账号库（只处理可读明文代次）。
pub fn capture_secret_into_store(
    region: Region,
    holder: HolderKind,
    secret: &str,
) -> Result<Option<String>, String> {
    let (secret_uid, generation, opaque, _, _) = parse_secret_observation(secret, holder);
    let Some(uid) = secret_uid else {
        return Ok(None);
    };
    if opaque {
        return Ok(Some(uid));
    }
    let Some(existing) = crate::modules::account::load_accounts_for(region)
        .into_iter()
        .find(|candidate| account_uid(candidate).as_deref() == Some(uid.as_str()))
    else {
        return Ok(None);
    };
    if let Some(generation) = generation {
        if generation_is_newer(&existing, &generation) {
            if let Some(updated) = adopt_generation(&existing, &generation) {
                crate::modules::account::save_client_captured_account_for(region, updated)
                    .map_err(|error| format!("回捕客户端登录态落库失败：{error}"))?;
            }
        }
    }
    Ok(Some(uid))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(uid: &str, at: &str, rt: &str, expires_at: i64) -> Value {
        json!({
            "id": format!("id-{uid}"),
            "uid": uid,
            "access_token": at,
            "refresh_token": rt,
            "expiresAt": expires_at,
            "refreshedAt": 2_000_000_000_000i64
        })
    }

    fn obs(
        holder: HolderKind,
        uid: &str,
        at: &str,
        rt: &str,
        expires_at: Option<i64>,
        observed_at: Option<i64>,
    ) -> HolderObservation {
        HolderObservation {
            holder,
            uid: Some(uid.to_string()),
            generation: Some(Generation {
                holder,
                uid: uid.to_string(),
                access_token: at.to_string(),
                refresh_token: rt.to_string(),
                expires_at,
                observed_at,
            }),
            opaque: false,
            opaque_uid: None,
            opaque_expires_at: None,
            opaque_observed_at: None,
            running: false,
            writable: true,
            stale: false,
            error: None,
        }
    }

    #[test]
    fn decide_capture_adopts_newer_and_ignores_older() {
        let acc = account("u1", "AT-OLD", "RT-OLD", 2_000_000_000_000);
        let newer = obs(
            HolderKind::CodeBuddyCliFile,
            "u1",
            "AT-NEW",
            "RT-NEW",
            Some(3_000_000_000_000),
            Some(2_000_000_000_000),
        );
        match decide_capture(&acc, &[newer]) {
            CaptureOutcome::Updated { account, holder } => {
                assert_eq!(holder, HolderKind::CodeBuddyCliFile);
                assert_eq!(account["refresh_token"], "RT-NEW");
                assert_eq!(account["credentialSource"], "client:codebuddy-cli-file");
            }
            other => panic!("应采纳更新代次：{other:?}"),
        }
        let older = obs(
            HolderKind::VscodeExt,
            "u1",
            "AT-OLD2",
            "RT-OLD2",
            Some(1_000_000_000_000),
            Some(500_000_000_000),
        );
        assert!(matches!(
            decide_capture(&acc, &[older]),
            CaptureOutcome::None
        ));
    }

    #[test]
    fn decide_capture_blocks_on_opaque_same_uid_or_unknown() {
        let acc = account("u1", "AT", "RT", 2_000_000_000_000);
        let opaque = HolderObservation {
            holder: HolderKind::WorkBuddyDesktop,
            uid: Some("u1".into()),
            generation: None,
            opaque: true,
            opaque_uid: None,
            opaque_expires_at: Some(3_000_000),
            opaque_observed_at: None,
            running: false,
            writable: true,
            stale: false,
            error: None,
        };
        assert!(matches!(
            decide_capture(&acc, &[opaque]),
            CaptureOutcome::OpaqueNewer { .. }
        ));
        let other_uid = HolderObservation {
            holder: HolderKind::CodeBuddyIdeCn,
            uid: Some("u2".into()),
            generation: None,
            opaque: true,
            opaque_uid: None,
            opaque_expires_at: None,
            opaque_observed_at: None,
            running: false,
            writable: true,
            stale: false,
            error: None,
        };
        assert!(matches!(
            decide_capture(&acc, &[other_uid]),
            CaptureOutcome::None
        ));
    }

    #[test]
    fn cli_auth_value_parses_and_detects_uid() {
        let value = json!({
            "account": {"uid": "u-cli"},
            "auth": {
                "accessToken": "AT",
                "refreshToken": "RT",
                "expiresAt": 9_000_000_000_000_i64,
                "lastRefreshTime": 1_800_000_000_000_i64
            }
        });
        let (uid, gen, opaque, _, _) = parse_cli_auth_value(&value, HolderKind::CodeBuddyCliFile);
        assert_eq!(uid.as_deref(), Some("u-cli"));
        let gen = gen.expect("应解析出代次");
        assert_eq!(gen.access_token, "AT");
        assert_eq!(gen.refresh_token, "RT");
        assert_eq!(gen.observed_at, Some(1_800_000_000_000));
        assert!(!opaque);
    }

    #[test]
    fn writeback_compat_keeps_old_semantics() {
        let account = json!({
            "uid": "u-1",
            "refresh_token": "RT-FRESH",
            "expiresAt": 1_800_000_000_000_i64
        });
        let older =
            json!({"uid": "u-1", "refresh_token": "RT-OLD", "expiresAt": 1_799_000_000_000_i64});
        let newer =
            json!({"uid": "u-1", "refresh_token": "RT-CLIENT", "expiresAt": 1_801_000_000_000_i64});
        assert!(client_auth_needs_writeback(&account, &older));
        assert!(!client_auth_needs_writeback(&account, &newer));
    }

    #[test]
    fn env_conflict_requires_stale_env_and_file_generation() {
        let env = HolderObservation {
            holder: HolderKind::CodeBuddyCliEnv,
            uid: Some("u".into()),
            generation: None,
            opaque: false,
            opaque_uid: None,
            opaque_expires_at: None,
            opaque_observed_at: None,
            running: false,
            writable: true,
            stale: true,
            error: None,
        };
        let file = obs(HolderKind::CodeBuddyCliFile, "u", "AT", "RT", Some(1), None);
        assert!(cli_env_conflict(&[env.clone(), file.clone()]).is_some());
        let mut fresh = env;
        fresh.stale = false;
        assert!(cli_env_conflict(&[fresh, file]).is_none());
    }

    #[cfg(test)]
    fn temp_home(tag: &str) -> (PathBuf, crate::modules::config::HomeOverrideGuard) {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create home");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);
        (dir, guard)
    }

    #[test]
    fn cli_auth_file_is_captured_and_broadcast() {
        use crate::modules::region::Region;
        let (dir, guard) = temp_home("hold-cli-file");
        let region = Region::Cn;
        let uid = "u-cli-file";
        let now = now_ms();
        let old_account = json!({
            "id": "acc-cli-file",
            "uid": uid,
            "access_token": "AT-OLD",
            "refresh_token": "RT-OLD",
            "expiresAt": now + 1_000_000,
            "refreshedAt": now - 10_000
        });
        crate::modules::account::save_accounts_for(region, &[old_account.clone()])
            .expect("seed accounts");
        let path = cli_auth_file_path();
        std::fs::create_dir_all(path.parent().unwrap()).expect("create auth dir");
        let old_file = json!({
            "account": {"uid": uid, "nickname": "CLI TEST"},
            "auth": {
                "accessToken": "AT-OLD",
                "refreshToken": "RT-OLD",
                "expiresAt": now + 1_000_000,
                "lastRefreshTime": now - 10_000
            }
        });
        std::fs::write(&path, serde_json::to_string_pretty(&old_file).unwrap())
            .expect("write old cli auth");
        // CLI 自己刷新出更新一代。
        let new_file = json!({
            "account": {"uid": uid, "nickname": "CLI TEST"},
            "auth": {
                "accessToken": "AT-NEW",
                "refreshToken": "RT-NEW",
                "expiresAt": now + 9_000_000,
                "lastRefreshTime": now + 5_000
            }
        });
        std::fs::write(&path, serde_json::to_string_pretty(&new_file).unwrap())
            .expect("write new cli auth");
        let outcome = reconcile_for_account(region, &old_account);
        let updated = match outcome {
            CaptureOutcome::Updated { account, holder } => {
                assert_eq!(holder, HolderKind::CodeBuddyCliFile);
                account
            }
            other => panic!("应回捕 CLI 登录文件新代：{other:?}"),
        };
        assert_eq!(updated["refresh_token"], "RT-NEW");
        // 把文件改回旧代，再调用广播应写入新代。
        std::fs::write(&path, serde_json::to_string_pretty(&old_file).unwrap())
            .expect("rewrite old cli auth");
        let report = broadcast_generation(region, &updated);
        assert!(
            report.wrote.contains(&HolderKind::CodeBuddyCliFile),
            "report={report:?}"
        );
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            written.pointer("/auth/accessToken").and_then(Value::as_str),
            Some("AT-NEW")
        );
        assert_eq!(
            written
                .pointer("/auth/refreshToken")
                .and_then(Value::as_str),
            Some("RT-NEW")
        );
        assert_eq!(
            written.pointer("/account/nickname").and_then(Value::as_str),
            Some("CLI TEST")
        );
        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn client_capture_allows_newer_envelope_to_replace_old_plaintext() {
        use crate::modules::region::Region;
        let (dir, guard) = temp_home("hold-envelope");
        let region = Region::Cn;
        let now = now_ms();
        let old = json!({
            "id": "acc-env",
            "uid": "u-env",
            "access_token": "AT-OLD",
            "refresh_token": "RT-OLD",
            "expiresAt": now + 1_000_000,
            "refreshedAt": now - 10_000
        });
        crate::modules::account::save_collected_account_for(region, old).expect("seed");
        let envelope = json!({
            "id": "acc-env",
            "uid": "u-env",
            "access_token": {"$wbEncrypted": 1, "envelope": "ENC-AT"},
            "refresh_token": {"$wbEncrypted": 1, "envelope": "ENC-RT"},
            "expiresAt": now + 9_000_000,
            "auth_raw": {"auth": {"lastRefreshTime": now + 5_000}}
        });
        // 普通导入仍保留未过期明文。
        crate::modules::account::save_collected_account_for(region, envelope.clone())
            .expect("generic");
        let stored = crate::modules::account::find_account_for(region, "acc-env").unwrap();
        assert_eq!(stored["access_token"], "AT-OLD");
        // 同 uid 客户端回捕允许新信封替换旧明文。
        crate::modules::account::save_client_captured_account_for(region, envelope)
            .expect("capture");
        let stored = crate::modules::account::find_account_for(region, "acc-env").unwrap();
        assert!(
            stored["access_token"].is_object(),
            "新信封应替换旧明文: {stored:?}"
        );
        assert_eq!(stored["credentialSource"], "client-capture");
        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn cli_env_bridge_syncs_active_account_token() {
        use crate::modules::region::Region;
        let (dir, guard) = temp_home("hold-cli-env");
        let region = Region::Cn;
        let now = now_ms();
        let account = json!({
            "id": "acc-env-bridge",
            "uid": "u-env-bridge",
            "access_token": "AT-NEW",
            "refresh_token": "RT-NEW",
            "expiresAt": now + 1_000_000
        });
        crate::modules::account::save_accounts_for(region, &[account.clone()]).expect("seed");
        let settings = dir.join(".codebuddy/settings.json");
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(
            &settings,
            json!({"env": {"CODEBUDDY_AUTH_TOKEN": "AT-OLD"}}).to_string(),
        )
        .unwrap();
        let rotate = dir.join(".codebuddy-rotate/state.json");
        std::fs::create_dir_all(rotate.parent().unwrap()).unwrap();
        std::fs::write(
            &rotate,
            json!({"activeAccountId": "acc-env-bridge"}).to_string(),
        )
        .unwrap();
        assert!(codebuddy_cli::sync_env_token_for_account(&account).expect("sync"));
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(
            written
                .pointer("/env/CODEBUDDY_AUTH_TOKEN")
                .and_then(Value::as_str),
            Some("AT-NEW")
        );
        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
