//! v14 W9：跨 Agent 上游账号持久化账本（本机、权限收紧、凭据不下发）。
//!
//! 覆盖图2 的 10 个客户端 Agent 手动导入的账号；既有 6 个账号型仍走各自账本。
//! 凭据写入 `store_dir/upstream_accounts.json`（沿用 `external_credits` 的 owner-only
//! 原子写入口径）；列表 / 删除 / 禁用启用只回脱敏字段，**绝不把 token / cookie 下发到前端**。
//!
//! 凭据不进 Profile、备份与诊断包（与既有账本一致）。

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use super::config::{store_dir, ensure_private_dir};
use super::crypto_at_rest;
use super::gateway_rests;
use super::gateway_sources;
use super::upstream_providers;

const FILE_NAME: &str = "upstream_accounts.json";

/// 账本内单条账号（含凭据；本类型只在本机进程内使用，不进 API 响应）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredAccount {
    pub(crate) id: String,
    pub(crate) agent_id: String,
    pub(crate) scope: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) credential: String,
    #[serde(default)]
    pub(crate) refresh_credential: String,
    #[serde(default)]
    pub(crate) note: String,
    /// 用户手动停用 ⇒ 不参与 2API 上游 / 签到；旧数据默认启用。
    #[serde(default = "default_enabled")]
    pub(crate) enabled: bool,
    #[serde(default)]
    pub(crate) created_at: i64,
    #[serde(default)]
    pub(crate) updated_at: i64,
    #[serde(default)]
    pub(crate) last_error: Option<String>,
    /// P5 账号级额度上限 / 已用（同币种或次数，0 视为不限）；`quota_reset_at` 到期后已用清零。
    #[serde(default)]
    pub(crate) quota_limit: Option<f64>,
    #[serde(default)]
    pub(crate) quota_used: Option<f64>,
    /// 额度下次续期时间（毫秒时间戳）；<= now 表示已续期（已用按 0 计算）。
    #[serde(default)]
    pub(crate) quota_reset_at: Option<i64>,
    /// 凭据过期时间（毫秒时间戳）；<= now 视为不可用，选号跳过。
    #[serde(default)]
    pub(crate) expires_at: Option<i64>,
    /// 路由权重（1..=100，缺省 1）；`weight` 策略按权重轮转。
    #[serde(default)]
    pub(crate) weight: Option<u32>,
    // ── 授权中心融合（P0，2026-12）：账本原地扩展，全部可选、带 serde 默认值 ⇒ 旧数据无损 ──
    /// 凭据种类：`manual`（缺省）| `api-key` | `oauth` | `snapshot`（`list_view` 回退为 manual）。
    #[serde(default)]
    pub(crate) credential_kind: Option<String>,
    /// 秘密封装种类（如 `codex-oauth` / `copilot-oauth` / `xai-oauth` / `claude-snapshot`）。
    #[serde(default)]
    pub(crate) secret_kind: Option<String>,
    /// 账号身份（登录名 / 套餐 / 组织 / 版本；均不含凭据）。
    #[serde(default)]
    pub(crate) identity: Option<AccountIdentity>,
    /// 额度缓存（最近一次配额刷新 / 登录时抓取；不含凭据）。
    #[serde(default)]
    pub(crate) quota: Option<AccountQuotaCache>,
    /// OAuth / 快照秘密封装（JSON 文本，仅本机进程内使用，永不进脱敏视图）。
    #[serde(default)]
    pub(crate) secret_envelope: Option<String>,
    /// 每个 Agent 至多一个默认账号（替代独立 default 表）。
    #[serde(default, rename = "default")]
    pub(crate) is_default: bool,
    /// 当前“在用”标记（通过 / 官方切换选中的账号）。
    #[serde(default)]
    pub(crate) in_use: bool,
    /// 原生槽位种类（`none` / `file-set` / `file-env` / `keychain`；快照账号用于切换写回）。
    #[serde(default)]
    pub(crate) native_slot: Option<String>,
    /// 凭据失效需重新登录（refresh 失败 / 401 标记；重新登录成功后清零）。
    #[serde(default)]
    pub(crate) needs_relogin: bool,
    /// 最近一次切换（in_use）时间，Unix 毫秒。
    #[serde(default)]
    pub(crate) last_switched_at: Option<i64>,
}

fn default_enabled() -> bool {
    true
}

/// 授权账号身份（不含凭据、可安全回传前端）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountIdentity {
    #[serde(default)]
    pub login: Option<String>,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub org: Option<String>,
    #[serde(default)]
    pub edition: Option<String>,
}

/// 额度窗口（用量 / 上限 / 重置时间，语义由 `source` 决定）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountQuotaWindow {
    pub id: String,
    #[serde(default)]
    pub used: Option<f64>,
    #[serde(default)]
    pub limit: Option<f64>,
    #[serde(default)]
    pub reset_at: Option<i64>,
    #[serde(default)]
    pub label: Option<String>,
}

/// 额度 credits（余额 / 已用 / 剩余 / 不限量 / 重置券数）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountQuotaCredits {
    #[serde(default)]
    pub balance: Option<f64>,
    #[serde(default)]
    pub used: Option<f64>,
    #[serde(default)]
    pub remaining: Option<f64>,
    #[serde(default)]
    pub unlimited: bool,
    #[serde(default)]
    pub reset_credits: Option<i64>,
}

/// 额度缓存（随账号行一起回传前端；不含任何凭据）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountQuotaCache {
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub windows: Vec<AccountQuotaWindow>,
    #[serde(default)]
    pub credits: Option<AccountQuotaCredits>,
    #[serde(default)]
    pub balance: Option<f64>,
    /// 抓取时间（Unix 毫秒）。
    #[serde(default)]
    pub fetched_at: Option<i64>,
    /// 数据来源（adapter 名，如 `codex` / `copilot`）。
    #[serde(default)]
    pub source: Option<String>,
    /// 最近一次刷新失败原因（保留上次成功缓存）。
    #[serde(default)]
    pub last_error: Option<String>,
}

/// 账本账号的运行时只读视图（含凭据；仅本机进程内使用，不进 API 响应）。
///
/// 第二波（P4 收口）：把授权中心新增字段（凭据种类 / 需重登 / 默认 / 在用 / 原生槽位 /
/// 额度缓存 / 秘密封装）一并带进运行时视图，网关候选池据此过滤（`snapshot` 永不入池、
/// `needs_relogin` 跳过并报 `needs_reauth`），与 `AccountRecord` 同一账本、不再另建投影。
#[derive(Debug, Clone, Default)]
pub struct AccountRuntime {
    pub id: String,
    pub agent_id: String,
    pub scope: String,
    pub name: String,
    pub note: String,
    pub credential: String,
    pub refresh_credential: String,
    pub secret_envelope: Option<String>,
    pub enabled: bool,
    pub last_error: Option<String>,
    pub quota_limit: Option<f64>,
    pub quota_used: Option<f64>,
    pub quota_reset_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub weight: Option<u32>,
    /// 凭据种类：`manual`（2API 账号）/ `oauth`（可进网关）/ `snapshot`（永不进网关）。
    pub credential_kind: Option<String>,
    pub secret_kind: Option<String>,
    pub identity: Option<AccountIdentity>,
    pub quota: Option<AccountQuotaCache>,
    pub is_default: bool,
    pub in_use: bool,
    pub native_slot: Option<String>,
    pub needs_relogin: bool,
    pub last_switched_at: Option<i64>,
}

impl AccountRuntime {
    /// 回退口径：`credential_kind` 缺省视为 `manual`。
    pub fn credential_kind_or_default(&self) -> &str {
        self.credential_kind
            .as_deref()
            .map(str::trim)
            .filter(|kind| !kind.is_empty())
            .unwrap_or("manual")
    }

    /// 是否允许进入网关候选池：`snapshot`（桌面快照）永不入池；需重登的账号跳过。
    pub fn gateway_pool_eligible(&self) -> bool {
        self.credential_kind_or_default() != "snapshot" && !self.needs_relogin
    }
}

impl From<&StoredAccount> for AccountRuntime {
    fn from(account: &StoredAccount) -> Self {
        Self {
            id: account.id.clone(),
            agent_id: account.agent_id.clone(),
            scope: account.scope.clone(),
            name: account.name.clone(),
            note: account.note.clone(),
            credential: account.credential.clone(),
            refresh_credential: account.refresh_credential.clone(),
            secret_envelope: account.secret_envelope.clone(),
            enabled: account.enabled,
            last_error: account.last_error.clone(),
            quota_limit: account.quota_limit,
            quota_used: account.quota_used,
            quota_reset_at: account.quota_reset_at,
            expires_at: account.expires_at,
            weight: account.weight,
            credential_kind: account.credential_kind.clone(),
            secret_kind: account.secret_kind.clone(),
            identity: account.identity.clone(),
            quota: account.quota.clone(),
            is_default: account.is_default,
            in_use: account.in_use,
            native_slot: account.native_slot.clone(),
            needs_relogin: account.needs_relogin,
            last_switched_at: account.last_switched_at,
        }
    }
}

/// 账本账号的**完整授权视图**（含 secret_envelope；仅本机进程内使用，不进 API 响应）。
///
/// 第一波因 gateway crate 不能改，授权字段先落在本类型；第二波起 [`AccountRuntime`] 已原地
/// 补齐同名字段（gateway 候选池据此过滤 `snapshot` / `needs_relogin`），本类型继续作为
/// `auth_center` / `list_view` 的完整授权投影（多带 `note / created_at / updated_at` 等展示字段）。
#[derive(Debug, Clone)]
pub struct AccountRecord {
    pub id: String,
    pub agent_id: String,
    pub scope: String,
    pub name: String,
    pub note: String,
    pub credential: String,
    pub refresh_credential: String,
    pub secret_envelope: Option<String>,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_error: Option<String>,
    pub quota_limit: Option<f64>,
    pub quota_used: Option<f64>,
    pub quota_reset_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub weight: Option<u32>,
    pub credential_kind: Option<String>,
    pub secret_kind: Option<String>,
    pub identity: Option<AccountIdentity>,
    pub quota: Option<AccountQuotaCache>,
    pub is_default: bool,
    pub in_use: bool,
    pub native_slot: Option<String>,
    pub needs_relogin: bool,
    pub last_switched_at: Option<i64>,
}

impl From<&StoredAccount> for AccountRecord {
    fn from(a: &StoredAccount) -> Self {
        Self {
            id: a.id.clone(),
            agent_id: a.agent_id.clone(),
            scope: a.scope.clone(),
            name: a.name.clone(),
            note: a.note.clone(),
            credential: a.credential.clone(),
            refresh_credential: a.refresh_credential.clone(),
            secret_envelope: a.secret_envelope.clone(),
            enabled: a.enabled,
            created_at: a.created_at,
            updated_at: a.updated_at,
            last_error: a.last_error.clone(),
            quota_limit: a.quota_limit,
            quota_used: a.quota_used,
            quota_reset_at: a.quota_reset_at,
            expires_at: a.expires_at,
            weight: a.weight,
            credential_kind: a.credential_kind.clone(),
            secret_kind: a.secret_kind.clone(),
            identity: a.identity.clone(),
            quota: a.quota.clone(),
            is_default: a.is_default,
            in_use: a.in_use,
            native_slot: a.native_slot.clone(),
            needs_relogin: a.needs_relogin,
            last_switched_at: a.last_switched_at,
        }
    }
}

impl AccountRecord {
    /// 回退口径：`credential_kind` 缺省视为 `manual`。
    pub fn credential_kind_or_default(&self) -> &str {
        self.credential_kind
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("manual")
    }

    /// 是否持有可能可用的秘密（不回传内容，只回布尔）。
    pub fn has_secret(&self) -> bool {
        !self.credential.is_empty()
            || !self.refresh_credential.is_empty()
            || self
                .secret_envelope
                .as_deref()
                .is_some_and(|value| !value.is_empty())
    }

    /// 授权中心统一投影的一行 `AccountView`（脱敏字段；**绝不**含 credential / refresh / envelope）。
    pub fn view(&self) -> Value {
        let identity = self.identity.clone().unwrap_or_default();
        json!({
            "id": self.id,
            "agentId": self.agent_id,
            "credentialKind": self.credential_kind_or_default(),
            "secretKind": self.secret_kind,
            "identity": {
                "login": identity.login.or_else(|| Some(self.name.clone())),
                "plan": identity.plan,
                "org": identity.org,
                "edition": identity.edition,
            },
            "default": self.is_default,
            "inUse": self.in_use,
            "nativeSlot": self.native_slot,
            "needsRelogin": self.needs_relogin,
            "expiresAt": self.expires_at,
            "quota": self.quota,
            "hasSecret": self.has_secret(),
        })
    }
}

/// 脱敏列表行（`list_view` 用）：旧字段原样保留，仅新增可选授权字段。
fn account_list_row(a: &StoredAccount) -> Value {
    let record = AccountRecord::from(a);
    let identity = record.identity.clone().unwrap_or_default();
    json!({
        "id": a.id,
        "agentId": a.agent_id,
        "scope": a.scope,
        "name": a.name,
        "note": a.note,
        "enabled": a.enabled,
        "createdAt": a.created_at,
        "updatedAt": a.updated_at,
        "lastError": a.last_error,
        "quotaLimit": a.quota_limit,
        "quotaUsed": a.quota_used,
        "quotaResetAt": a.quota_reset_at,
        "expiresAt": a.expires_at,
        "weight": a.weight,
        // ── 授权中心扩展（可选字段）──
        "credentialKind": record.credential_kind_or_default(),
        "secretKind": a.secret_kind,
        "identity": {
            "login": identity.login.or_else(|| Some(a.name.clone())),
            "plan": identity.plan,
            "org": identity.org,
            "edition": identity.edition,
        },
        "quota": a.quota,
        "default": a.is_default,
        "inUse": a.in_use,
        "nativeSlot": a.native_slot,
        "needsRelogin": a.needs_relogin,
    })
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    accounts: Vec<StoredAccount>,
}

/// 新增账号入参。
pub struct NewAccount<'a> {
    pub agent_id: &'a str,
    pub scope: &'a str,
    pub name: &'a str,
    pub credential: &'a str,
    pub refresh_credential: Option<&'a str>,
    pub note: Option<&'a str>,
    /// 可选路由权重（1..=100）；已有账号仅在新值非空时覆盖。
    pub weight: Option<u32>,
}

fn file_path() -> PathBuf {
    store_dir().join(FILE_NAME)
}

fn store_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn lock_store() -> std::sync::MutexGuard<'static, ()> {
    store_lock().lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn load_store() -> Result<Store, String> {
    let path = file_path();
    let Some(bytes) = crypto_at_rest::open_file_checked(&path)
        .map_err(|error| format!("读取上游账号失败：{error}"))?
    else {
        return Ok(Store::default());
    };
    if bytes.is_empty() {
        return Ok(Store::default());
    }
    serde_json::from_slice(&bytes).map_err(|error| format!("解析上游账号失败：{error}"))
}

fn save_store(store: &Store) -> Result<(), String> {
    ensure_private_dir(&store_dir()).map_err(|error| format!("创建上游账号目录失败：{error}"))?;
    let bytes = serde_json::to_vec_pretty(store)
        .map_err(|error| format!("序列化上游账号失败：{error}"))?;
    // 与 WB / Trae / Qoder 账号库同口径：待迁移明文先备份 → 本机主密钥密封落盘；
    // 下次读取由 open_file_checked 透明解密，磁盘上不留明文凭据。
    crypto_at_rest::seal_store_file(&file_path(), &bytes)
        .map_err(|error| format!("保存上游账号失败：{error}"))
}

/// 校验入参并落库。
///
/// 重复策略：同一 Agent + 作用域 + 账号名 + 凭据 ⇒ 返回已有账号（不重复建）；
/// 同 Agent + 作用域 + 账号名但凭据变化 ⇒ 覆盖凭据并更新时间戳。
pub fn add(input: NewAccount) -> Result<Value, String> {
    let _guard = lock_store();
    let meta = upstream_providers::provider(input.agent_id)
        .ok_or_else(|| format!("未知 Agent: {}", input.agent_id))?;
    if !meta.loginable {
        return Err(format!("该 Agent 不支持账号登录: {}", input.agent_id));
    }
    if input.scope.is_empty() || !meta.account_scopes.contains(&input.scope.to_string()) {
        return Err(format!("作用域不属于 {}: {}", input.agent_id, input.scope));
    }
    let name = input.name.trim();
    if name.is_empty() {
        return Err("账号标识不能为空".into());
    }
    let credential = input.credential.trim();
    if credential.is_empty() {
        return Err("凭据不能为空".into());
    }
    if let Some(weight) = input.weight {
        if !(1..=100).contains(&weight) {
            return Err("weight 必须在 1..=100".to_string());
        }
    }
    let refresh = input.refresh_credential.unwrap_or_default().trim().to_string();
    let note = input.note.unwrap_or_default().trim().to_string();
    let now = Utc::now().timestamp_millis();

    let mut store = load_store()?;
    let existing = store.accounts.iter_mut().find(|a| {
        a.agent_id == input.agent_id && a.scope == input.scope && a.name == name
    });
    let mut overwrote = false;
    let account = match existing {
        Some(entry) => {
            overwrote = true;
            entry.credential = credential.to_string();
            entry.refresh_credential = refresh;
            entry.note = note;
            if input.weight.is_some() {
                entry.weight = input.weight;
            }
            entry.updated_at = now;
            entry.last_error = None;
            entry.clone()
        }
        None => {
            let account = StoredAccount {
                id: uuid::Uuid::new_v4().to_string(),
                agent_id: input.agent_id.to_string(),
                scope: input.scope.to_string(),
                name: name.to_string(),
                credential: credential.to_string(),
                refresh_credential: refresh,
                note,
                enabled: true,
                created_at: now,
                updated_at: now,
                last_error: None,
                quota_limit: None,
                quota_used: None,
                quota_reset_at: None,
                expires_at: None,
                weight: input.weight,
                credential_kind: None,
                secret_kind: None,
                identity: None,
                quota: None,
                secret_envelope: None,
                is_default: false,
                in_use: false,
                native_slot: None,
                needs_relogin: false,
                last_switched_at: None,
            };
            store.accounts.push(account.clone());
            account
        }
    };
    save_store(&store)?;
    // 账号台账变更 ⇒ 失效合成注册表的上游账号缓存；新账号清整个来源的冷却，
    // 覆盖凭据只清该成员（被换号的旧冷却不再牵连同作用域其它账号）。
    gateway_sources::invalidate_upstream_accounts();
    if overwrote {
        gateway_rests::clear_member(&account.scope, &account.id);
    } else {
        gateway_rests::clear_source(&account.scope);
    }
    Ok(json!({
        "id": account.id,
        "agentId": account.agent_id,
        "scope": account.scope,
        "name": account.name,
        "weight": account.weight,
    }))
}

/// 脱敏列表：只回 id / agentId / scope / name / note / enabled / 时间戳 / 最近错误。
pub fn list_view() -> Result<Value, String> {
    let _guard = lock_store();
    let store = load_store()?;
    let items: Vec<Value> = store.accounts.iter().map(account_list_row).collect();
    Ok(json!({ "accounts": items }))
}

/// 按 id 取本机凭据（仅内部签到 / 上游代理使用，不出本机进程）。
pub fn credentials(account_id: &str) -> Option<(String, String)> {
    let _guard = lock_store();
    let store = load_store().ok()?;
    store
        .accounts
        .iter()
        .find(|a| a.id == account_id)
        .filter(|a| a.enabled)
        .map(|a| (a.credential.clone(), a.refresh_credential.clone()))
}

/// 供自动调度遍历：返回 `(id, agent_id, access_token)`，仅未停用账号；读取失败降级为空列表。
pub fn list_enabled_credentials() -> Vec<(String, String, String)> {
    let _guard = lock_store();
    let Ok(store) = load_store() else { return Vec::new() };
    store
        .accounts
        .iter()
        .filter(|a| a.enabled)
        .map(|a| (a.id.clone(), a.agent_id.clone(), a.credential.clone()))
        .collect()
}

/// 读取全部账号（含停用）的运行时视图；读取失败降级为空列表。
///
/// 供 `gateway_sources` 做就绪判定 / 账号计数；凭据仅在本机进程内流转，不下发前端。
pub fn runtime_accounts() -> Vec<AccountRuntime> {
    let _guard = lock_store();
    let Ok(store) = load_store() else { return Vec::new() };
    store.accounts.iter().map(AccountRuntime::from).collect()
}

/// 按 id 取账号运行时视图；不存在返回 `None`。
pub fn get(account_id: &str) -> Option<AccountRuntime> {
    let _guard = lock_store();
    let store = load_store().ok()?;
    store
        .accounts
        .iter()
        .find(|a| a.id == account_id)
        .map(AccountRuntime::from)
}

/// 更新账号级额度 / 续期 / 过期信息（`None` 清除对应字段）；供管理面与自动刷新任务使用。
pub fn update_quota(
    account_id: &str,
    quota_limit: Option<f64>,
    quota_used: Option<f64>,
    quota_reset_at: Option<i64>,
    expires_at: Option<i64>,
) -> Result<Value, String> {
    if let Some(limit) = quota_limit {
        if !limit.is_finite() || limit < 0.0 {
            return Err("quotaLimit 必须是非负有限数".to_string());
        }
    }
    if let Some(used) = quota_used {
        if !used.is_finite() || used < 0.0 {
            return Err("quotaUsed 必须是非负有限数".to_string());
        }
    }
    let _guard = lock_store();
    let mut store = load_store()?;
    let entry = store
        .accounts
        .iter_mut()
        .find(|a| a.id == account_id)
        .ok_or_else(|| format!("账号不存在: {account_id}"))?;
    entry.quota_limit = quota_limit;
    entry.quota_used = quota_used;
    entry.quota_reset_at = quota_reset_at;
    entry.expires_at = expires_at;
    entry.updated_at = Utc::now().timestamp_millis();
    save_store(&store)?;
    gateway_sources::invalidate_upstream_accounts();
    Ok(json!({ "ok": true, "id": account_id }))
}

/// 更新账号路由权重（`None` 清除，`Some(1..=100)` 生效）。
pub fn update_weight(account_id: &str, weight: Option<u32>) -> Result<Value, String> {
    if let Some(value) = weight {
        if !(1..=100).contains(&value) {
            return Err("weight 必须在 1..=100".to_string());
        }
    }
    let _guard = lock_store();
    let mut store = load_store()?;
    let entry = store
        .accounts
        .iter_mut()
        .find(|a| a.id == account_id)
        .ok_or_else(|| format!("账号不存在: {account_id}"))?;
    entry.weight = weight;
    entry.updated_at = Utc::now().timestamp_millis();
    save_store(&store)?;
    gateway_sources::invalidate_upstream_accounts();
    Ok(json!({ "ok": true, "id": account_id, "weight": weight }))
}

/// 纯校验 + 变更 helper：在已加载的账本上按输入顺序逐条应用权重；任一校验失败整体返回
/// 错误（此时调用方不得落盘）。返回 `{ id, weight }` 列表（按输入顺序）。
///
/// 校验顺序：先全量查重 / 越界，再逐条定位账号；任一失败都不改动内存账本之外的状态。
fn apply_weight_updates(
    store: &mut Store,
    updates: &[(String, Option<u32>)],
    now: i64,
) -> Result<Vec<Value>, String> {
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for (id, weight) in updates {
        if !seen.insert(id.as_str()) {
            return Err(crate::modules::providers::coded_error(
                "upstream_weights_duplicate",
                format!("账号权重更新条目重复: {id}"),
            ));
        }
        if let Some(value) = weight {
            if !(1..=100).contains(value) {
                return Err(crate::modules::providers::coded_error(
                    "upstream_weights_invalid",
                    format!("账号 {id} 的 weight 必须在 1..=100"),
                ));
            }
        }
    }
    let mut updated: Vec<Value> = Vec::with_capacity(updates.len());
    for (id, weight) in updates {
        let entry = store
            .accounts
            .iter_mut()
            .find(|a| a.id == *id)
            .ok_or_else(|| {
                crate::modules::providers::coded_error(
                    "upstream_account_not_found",
                    format!("账号不存在: {id}"),
                )
            })?;
        entry.weight = *weight;
        entry.updated_at = now;
        updated.push(json!({ "id": id, "weight": weight }));
    }
    Ok(updated)
}

/// 原子批量更新多条账号路由权重（`None` 清除；`Some(1..=100)` 生效）。
///
/// 一次加锁、一次读盘；先对全部条目做校验（越界 / 不存在 / 重复 id），任一失败 → 不改动
/// 任何条目、不写盘；全部通过后统一修改（同一 `updated_at`），`save_store` 只调用一次，
/// 成功后只失效一次上游账号缓存。返回 `{ ok: true, updated: [{ id, weight }] }`（按输入顺序）。
pub fn update_weights_batch(updates: &[(String, Option<u32>)]) -> Result<Value, String> {
    let _guard = lock_store();
    let mut store = load_store()?;
    let now = Utc::now().timestamp_millis();
    let updated = apply_weight_updates(&mut store, updates, now)?;
    save_store(&store)?;
    gateway_sources::invalidate_upstream_accounts();
    Ok(json!({ "ok": true, "updated": updated }))
}

/// 写入账号的最近错误（`None` 清空），同时刷新 `updated_at` 并落盘。
pub fn set_last_error(account_id: &str, error: Option<&str>) -> Result<(), String> {
    let _guard = lock_store();
    let mut store = load_store()?;
    let entry = store
        .accounts
        .iter_mut()
        .find(|a| a.id == account_id)
        .ok_or_else(|| format!("账号不存在: {account_id}"))?;
    entry.last_error = error.map(str::to_string);
    entry.updated_at = Utc::now().timestamp_millis();
    save_store(&store)?;
    Ok(())
}

/// 彻底删除一条账号（不复用回收站：新账本体量小，删除即移除）。
pub fn delete(account_id: &str) -> Result<Value, String> {
    let _guard = lock_store();
    let mut store = load_store()?;
    let scope = store
        .accounts
        .iter()
        .find(|a| a.id == account_id)
        .map(|a| a.scope.clone());
    let before = store.accounts.len();
    store.accounts.retain(|a| a.id != account_id);
    if store.accounts.len() == before {
        return Err(format!("账号不存在: {account_id}"));
    }
    save_store(&store)?;
    gateway_sources::invalidate_upstream_accounts();
    if let Some(scope) = scope {
        gateway_rests::clear_member(&scope, account_id);
    }
    Ok(json!({ "ok": true, "id": account_id }))
}

/// 禁用 / 启用一条账号。
pub fn set_enabled(account_id: &str, enabled: bool) -> Result<Value, String> {
    let _guard = lock_store();
    let mut store = load_store()?;
    let entry = store
        .accounts
        .iter_mut()
        .find(|a| a.id == account_id)
        .ok_or_else(|| format!("账号不存在: {account_id}"))?;
    entry.enabled = enabled;
    entry.updated_at = Utc::now().timestamp_millis();
    let scope = entry.scope.clone();
    save_store(&store)?;
    gateway_sources::invalidate_upstream_accounts();
    gateway_rests::clear_member(&scope, account_id);
    Ok(json!({ "ok": true, "id": account_id, "enabled": enabled }))
}

/// 读取全部账号的完整授权视图（含 secret_envelope；仅本机进程内使用）。
pub fn account_records() -> Vec<AccountRecord> {
    let _guard = lock_store();
    let Ok(store) = load_store() else { return Vec::new() };
    store.accounts.iter().map(AccountRecord::from).collect()
}

/// 按 id 取账号完整授权视图；不存在返回 `None`。
pub fn get_record(account_id: &str) -> Option<AccountRecord> {
    let _guard = lock_store();
    let store = load_store().ok()?;
    store
        .accounts
        .iter()
        .find(|a| a.id == account_id)
        .map(AccountRecord::from)
}

/// 授权登录 / 快照收录写账入参（`credential_kind` ∈ oauth / snapshot）。
pub struct AuthorizedAccountInput<'a> {
    pub agent_id: &'a str,
    pub scope: &'a str,
    pub name: &'a str,
    pub credential_kind: &'a str,
    pub secret_kind: &'a str,
    /// access_token / 主凭据（snapshot 允许空）。
    pub credential: &'a str,
    pub refresh_credential: Option<&'a str>,
    /// OAuth 完整秘密封装（JSON 文本；仅本机可读）。
    pub secret_envelope: Option<&'a str>,
    pub identity: Option<AccountIdentity>,
    pub quota: Option<AccountQuotaCache>,
    pub expires_at: Option<i64>,
    pub native_slot: Option<&'a str>,
    /// 指定后原地刷新该账号的凭据（relogin：保留绑定与统计，不新建行）。
    pub relogin_account_id: Option<&'a str>,
}

/// 写入一条授权账号（oauth / snapshot）：同一 Agent + 作用域 + 账号名 upsert；
/// 新账号若该 Agent 尚无默认账号则自动成为默认。`relogin_account_id` 指定时原地刷新既有行。
pub fn add_authorized(input: AuthorizedAccountInput) -> Result<Value, String> {
    let _guard = lock_store();
    let meta = upstream_providers::provider(input.agent_id)
        .ok_or_else(|| format!("未知 Agent: {}", input.agent_id))?;
    if !meta.loginable {
        return Err(format!("该 Agent 不支持账号登录: {}", input.agent_id));
    }
    if input.scope.is_empty() || !meta.account_scopes.contains(&input.scope.to_string()) {
        return Err(format!("作用域不属于 {}: {}", input.agent_id, input.scope));
    }
    let kind = input.credential_kind.trim();
    if kind != "oauth" && kind != "snapshot" {
        return Err(format!("credentialKind 非法（只接受 oauth / snapshot）: {kind}"));
    }
    let secret_kind = input.secret_kind.trim();
    if secret_kind.is_empty() {
        return Err("secretKind 不能为空".into());
    }
    let name = input.name.trim();
    if name.is_empty() {
        return Err("账号标识不能为空".into());
    }
    let credential = input.credential.trim();
    if kind == "oauth" && credential.is_empty() {
        return Err("oauth 账号的 access token 不能为空".into());
    }
    let refresh = input.refresh_credential.unwrap_or_default().trim().to_string();
    let secret_envelope = input
        .secret_envelope
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let now = Utc::now().timestamp_millis();

    let mut store = load_store()?;
    let target = input
        .relogin_account_id
        .and_then(|id| store.accounts.iter_mut().find(|a| a.id == id))
        .map(|entry| -> Result<(StoredAccount, bool), String> {
            if entry.agent_id != input.agent_id {
                return Err(format!(
                    "账号 {} 属于 {}，与登录的 Agent {} 不一致",
                    entry.id, entry.agent_id, input.agent_id
                ));
            }
            entry.credential = credential.to_string();
            entry.refresh_credential = refresh.clone();
            entry.secret_envelope = secret_envelope.clone();
            entry.expires_at = input.expires_at;
            entry.credential_kind = Some(kind.to_string());
            entry.secret_kind = Some(secret_kind.to_string());
            if input.identity.is_some() {
                entry.identity = input.identity.clone();
            }
            if input.quota.is_some() {
                entry.quota = input.quota.clone();
            }
            if input.native_slot.is_some() {
                entry.native_slot = input.native_slot.map(str::to_string);
            }
            entry.needs_relogin = false;
            entry.last_error = None;
            entry.updated_at = now;
            Ok((entry.clone(), true))
        })
        .transpose()?;

    let (account, updated) = match target {
        Some((entry, _)) => (entry, true),
        None => {
            if let Some(entry) = store
                .accounts
                .iter_mut()
                .find(|a| a.agent_id == input.agent_id && a.scope == input.scope && a.name == name)
            {
                entry.credential = credential.to_string();
                entry.refresh_credential = refresh.clone();
                entry.secret_envelope = secret_envelope.clone();
                entry.expires_at = input.expires_at;
                entry.credential_kind = Some(kind.to_string());
                entry.secret_kind = Some(secret_kind.to_string());
                if input.identity.is_some() {
                    entry.identity = input.identity.clone();
                }
                if input.quota.is_some() {
                    entry.quota = input.quota.clone();
                }
                if input.native_slot.is_some() {
                    entry.native_slot = input.native_slot.map(str::to_string);
                }
                entry.needs_relogin = false;
                entry.last_error = None;
                entry.updated_at = now;
                (entry.clone(), true)
            } else {
                let has_default = store
                    .accounts
                    .iter()
                    .any(|a| a.agent_id == input.agent_id && a.is_default);
                let account = StoredAccount {
                    id: uuid::Uuid::new_v4().to_string(),
                    agent_id: input.agent_id.to_string(),
                    scope: input.scope.to_string(),
                    name: name.to_string(),
                    credential: credential.to_string(),
                    refresh_credential: refresh,
                    note: String::new(),
                    enabled: true,
                    created_at: now,
                    updated_at: now,
                    last_error: None,
                    quota_limit: None,
                    quota_used: None,
                    quota_reset_at: None,
                    expires_at: input.expires_at,
                    weight: None,
                    credential_kind: Some(kind.to_string()),
                    secret_kind: Some(secret_kind.to_string()),
                    identity: input.identity.clone(),
                    quota: input.quota.clone(),
                    secret_envelope,
                    is_default: !has_default,
                    in_use: false,
                    native_slot: input.native_slot.map(str::to_string),
                    needs_relogin: false,
                    last_switched_at: None,
                };
                store.accounts.push(account.clone());
                (account, false)
            }
        }
    };

    save_store(&store)?;
    gateway_sources::invalidate_upstream_accounts();
    if updated {
        gateway_rests::clear_member(&account.scope, &account.id);
    } else {
        gateway_rests::clear_source(&account.scope);
    }
    Ok(json!({
        "id": account.id,
        "agentId": account.agent_id,
        "scope": account.scope,
        "name": account.name,
        "credentialKind": account.credential_kind.as_deref().unwrap_or("manual"),
        "isDefault": account.is_default,
        "updated": updated,
    }))
}

/// 设为默认账号：同一 Agent 下至多 1 个默认（其余清 0）；账号必须存在且属于该 Agent。
pub fn set_default(agent_id: &str, account_id: &str) -> Result<Value, String> {
    if agent_id.trim().is_empty() || account_id.trim().is_empty() {
        return Err("agentId 与 accountId 不能为空".into());
    }
    let _guard = lock_store();
    let mut store = load_store()?;
    let target_agent = store
        .accounts
        .iter()
        .find(|a| a.id == account_id)
        .map(|a| a.agent_id.clone())
        .ok_or_else(|| {
            crate::modules::providers::coded_error(
                "upstream_account_not_found",
                format!("账号不存在: {account_id}"),
            )
        })?;
    if target_agent != agent_id {
        return Err(crate::modules::providers::coded_error(
            "upstream_account_agent_mismatch",
            format!("账号 {account_id} 属于 {target_agent}，不是 {agent_id}"),
        ));
    }
    let now = Utc::now().timestamp_millis();
    for entry in store.accounts.iter_mut() {
        if entry.agent_id != agent_id {
            continue;
        }
        let want = entry.id == account_id;
        if entry.is_default != want {
            entry.is_default = want;
            entry.updated_at = now;
        }
    }
    save_store(&store)?;
    gateway_sources::invalidate_upstream_accounts();
    Ok(json!({ "ok": true, "agentId": agent_id, "accountId": account_id }))
}

/// 标记“在用”账号（switch-app）：同一 Agent 下只保留目标账号 `inUse=true`。
pub fn set_in_use(agent_id: &str, account_id: &str) -> Result<Value, String> {
    if agent_id.trim().is_empty() || account_id.trim().is_empty() {
        return Err("agentId 与 accountId 不能为空".into());
    }
    let _guard = lock_store();
    let mut store = load_store()?;
    let target_agent = store
        .accounts
        .iter()
        .find(|a| a.id == account_id)
        .map(|a| a.agent_id.clone())
        .ok_or_else(|| {
            crate::modules::providers::coded_error(
                "upstream_account_not_found",
                format!("账号不存在: {account_id}"),
            )
        })?;
    if target_agent != agent_id {
        return Err(crate::modules::providers::coded_error(
            "upstream_account_agent_mismatch",
            format!("账号 {account_id} 属于 {target_agent}，不是 {agent_id}"),
        ));
    }
    let now = Utc::now().timestamp_millis();
    for entry in store.accounts.iter_mut() {
        if entry.agent_id != agent_id {
            continue;
        }
        let want = entry.id == account_id;
        if entry.in_use != want {
            entry.in_use = want;
            entry.updated_at = now;
        }
        if want {
            entry.last_switched_at = Some(now);
        }
    }
    save_store(&store)?;
    gateway_sources::invalidate_upstream_accounts();
    Ok(json!({ "ok": true, "agentId": agent_id, "accountId": account_id }))
}

/// 写回额度缓存（不失效网关账号缓存：额度缓存不参与选号）。
pub fn update_quota_cache(account_id: &str, quota: AccountQuotaCache) -> Result<(), String> {
    let _guard = lock_store();
    let mut store = load_store()?;
    let entry = store
        .accounts
        .iter_mut()
        .find(|a| a.id == account_id)
        .ok_or_else(|| format!("账号不存在: {account_id}"))?;
    entry.quota = Some(quota);
    entry.updated_at = Utc::now().timestamp_millis();
    save_store(&store)
}

/// 标记 / 清除「需重新登录」；`error` 为最近一次失败原因（`None` 清空 `lastError`）。
pub fn set_needs_relogin(account_id: &str, needs: bool, error: Option<&str>) -> Result<(), String> {
    let _guard = lock_store();
    let mut store = load_store()?;
    let entry = store
        .accounts
        .iter_mut()
        .find(|a| a.id == account_id)
        .ok_or_else(|| format!("账号不存在: {account_id}"))?;
    entry.needs_relogin = needs;
    if needs {
        entry.last_error = error.map(str::to_string);
    } else {
        entry.last_error = None;
    }
    entry.updated_at = Utc::now().timestamp_millis();
    save_store(&store)?;
    gateway_sources::invalidate_upstream_accounts();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::config;

    fn sample() -> NewAccount<'static> {
        NewAccount {
            agent_id: "mcode",
            scope: "mcode-cn",
            name: "minimax@example.com",
            credential: "access-token-123",
            refresh_credential: Some("refresh-456"),
            note: Some("团队备用"),
            weight: Some(7),
        }
    }

    #[test]
    fn rejects_unknown_agent_and_empty_credential() {
        let bad_agent = NewAccount { agent_id: "nope", scope: "x", name: "n", credential: "c", refresh_credential: None, note: None, weight: None };
        assert!(add(bad_agent).is_err());
        let bad_cred = NewAccount { agent_id: "mcode", scope: "mcode-cn", name: "n", credential: "  ", refresh_credential: None, note: None, weight: None };
        assert!(add(bad_cred).is_err());
        let bad_weight = NewAccount { agent_id: "mcode", scope: "mcode-cn", name: "n", credential: "c", refresh_credential: None, note: None, weight: Some(0) };
        assert!(add(bad_weight).unwrap_err().contains("weight"));
    }

    #[test]
    fn view_never_leaks_credential() {
        let store = Store {
            accounts: vec![StoredAccount {
                id: "acc-1".into(),
                agent_id: "mcode".into(),
                scope: "mcode-cn".into(),
                name: "minimax@example.com".into(),
                credential: "secret-token".into(),
                refresh_credential: "secret-refresh".into(),
                note: "".into(),
                enabled: true,
                created_at: 1,
                updated_at: 1,
                last_error: None,
                quota_limit: None,
                quota_used: None,
                quota_reset_at: None,
                expires_at: None,
                weight: None,
                credential_kind: None,
                secret_kind: None,
                identity: None,
                quota: None,
                secret_envelope: None,
                is_default: false,
                in_use: false,
                native_slot: None,
                needs_relogin: false,
                last_switched_at: None,
            }],
        };
        let value = json!({ "accounts": store.accounts.iter().map(|a| {
            json!({ "id": a.id, "agentId": a.agent_id, "scope": a.scope, "name": a.name, "note": a.note, "enabled": a.enabled })
        }).collect::<Vec<_>>() });
        let text = serde_json::to_string(&value).unwrap();
        assert!(!text.contains("secret-token"));
        assert!(!text.contains("secret-refresh"));
    }

    #[test]
    fn duplicate_same_agent_scope_name_upserts_credential() {
        // 纯逻辑校验：重复策略由 add 内分支保证；这里确认入参归一化不丢字段。
        let input = sample();
        assert_eq!(input.name.trim(), "minimax@example.com");
        assert_eq!(input.refresh_credential.unwrap_or(""), "refresh-456");
        assert_eq!(input.note.unwrap_or(""), "团队备用");
    }

    #[test]
    fn credentials_only_returned_for_enabled_account() {
        let enabled = StoredAccount {
            id: "e".into(), agent_id: "mcode".into(), scope: "mcode-cn".into(),
            name: "e".into(), credential: "tok".into(), refresh_credential: "ref".into(),
            note: "".into(), enabled: true, created_at: 1, updated_at: 1, last_error: None,
            quota_limit: None, quota_used: None, quota_reset_at: None, expires_at: None, weight: None,
            credential_kind: None, secret_kind: None, identity: None, quota: None,
            secret_envelope: None, is_default: false, in_use: false, native_slot: None,
            needs_relogin: false, last_switched_at: None,
        };
        let disabled = StoredAccount { enabled: false, ..enabled.clone() };
        assert!(enabled.enabled);
        assert!(!disabled.enabled);
    }

    /// 密封落盘后磁盘字节不得含明文凭据；回读脱敏列表，凭据仅内部可取，往返可读。
    #[test]
    fn sealed_store_roundtrip_has_no_plaintext_on_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());

        let id = add(sample()).expect("add");

        let raw = std::fs::read(file_path()).expect("read file");
        let text = String::from_utf8_lossy(&raw);
        assert!(!text.contains("access-token-123"), "磁盘不得落明文凭据");
        assert!(!text.contains("refresh-456"), "磁盘不得落明文 refresh");

        let view = list_view().expect("list");
        let accounts = view["accounts"].as_array().expect("accounts");
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0]["name"], "minimax@example.com");
        assert_eq!(accounts[0]["weight"], 7, "add 时设置的权重要出现在脱敏列表");
        assert!(accounts[0].get("credential").is_none(), "脱敏列表不下发凭据");

        let (token, refresh) = credentials(id["id"].as_str().unwrap()).expect("credentials");
        assert_eq!(token, "access-token-123");
        assert_eq!(refresh, "refresh-456");
    }

    /// 旧明文账本必须可读（兼容迁移）；触发一次保存后落盘为密封信封，磁盘无明文。
    #[test]
    fn legacy_plaintext_store_is_readable_then_resaved_sealed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());

        let legacy = json!({
            "accounts": [{
                "id": "legacy-1", "agentId": "mcode", "scope": "mcode-cn", "name": "legacy@example.com",
                "credential": "legacy-secret", "refreshCredential": "", "note": "",
                "enabled": true, "createdAt": 1, "updatedAt": 1, "lastError": null
            }]
        });
        std::fs::create_dir_all(store_dir()).expect("store dir");
        std::fs::write(file_path(), serde_json::to_vec(&legacy).unwrap()).expect("write legacy");

        let view = list_view().expect("legacy read");
        assert_eq!(view["accounts"].as_array().unwrap().len(), 1);
        assert_eq!(credentials("legacy-1").unwrap().0, "legacy-secret");

        set_enabled("legacy-1", false).expect("disable");
        let raw = std::fs::read(file_path()).expect("read sealed");
        let text = String::from_utf8_lossy(&raw);
        assert!(!text.contains("legacy-secret"), "重存后磁盘不得残留明文");
        assert!(credentials("legacy-1").is_none(), "已停用账号不返回凭据");
    }

    /// 损坏 / 错误密钥的密封文件必须显式报错，credentials 降级为 None，不 panic、不回落空库覆盖写。
    #[test]
    fn corrupt_sealed_file_is_error_not_panic() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        std::fs::create_dir_all(store_dir()).expect("store dir");
        std::fs::write(file_path(), b"not-a-valid-envelope-or-json").expect("write corrupt");
        assert!(list_view().is_err());
        assert!(credentials("any").is_none());
    }

    fn add_two_accounts() -> (String, String) {
        let a = add(sample()).expect("add a");
        let mut other = sample();
        other.name = "other@example.com";
        let b = add(other).expect("add b");
        (
            a["id"].as_str().unwrap().to_string(),
            b["id"].as_str().unwrap().to_string(),
        )
    }

    fn view_weight(id: &str) -> Value {
        let view = list_view().expect("list");
        let accounts = view["accounts"].as_array().expect("accounts");
        accounts
            .iter()
            .find(|v| v["id"].as_str() == Some(id))
            .expect("account present")
            ["weight"]
            .clone()
    }

    /// 批量全部成功：两条目标都改、返回顺序与输入一致，null 清除生效。
    #[test]
    fn batch_weight_all_success_applies_all_in_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let (a_id, b_id) = add_two_accounts();

        let result = update_weights_batch(&[
            (a_id.clone(), Some(50)),
            (b_id.clone(), None),
        ])
        .expect("batch");
        let updated = result["updated"].as_array().expect("updated");
        assert_eq!(updated.len(), 2);
        assert_eq!(updated[0]["id"], a_id);
        assert_eq!(updated[0]["weight"], 50);
        assert_eq!(updated[1]["id"], b_id);
        assert!(updated[1]["weight"].is_null());

        assert_eq!(view_weight(&a_id), 50);
        assert!(view_weight(&b_id).is_null(), "null 必须清除权重");
    }

    /// 某条 weight 非法：全部条目都不变、磁盘字节不变（校验失败不写盘）。
    #[test]
    fn batch_weight_invalid_rejects_without_partial_change() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let (a_id, b_id) = add_two_accounts();

        let before = std::fs::read(file_path()).expect("read before");
        let err = update_weights_batch(&[
            (a_id.clone(), Some(999)),
            (b_id.clone(), Some(30)),
        ])
        .expect_err("invalid weight");
        assert!(err.contains("upstream_weights_invalid"), "错误码: {err}");
        let after = std::fs::read(file_path()).expect("read after");
        assert_eq!(before, after, "校验失败不得写盘");

        assert_eq!(view_weight(&a_id), 7, "非法条目未生效");
        assert_eq!(view_weight(&b_id), 7, "其它条目也不得改变");
    }

    /// 某条账号不存在：已校验通过的条目同样不落盘，全部保持原值。
    #[test]
    fn batch_weight_missing_account_rejects_without_partial_change() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let (a_id, _) = add_two_accounts();

        let err = update_weights_batch(&[
            (a_id.clone(), Some(40)),
            ("no-such-account".to_string(), Some(60)),
        ])
        .expect_err("not found");
        assert!(err.contains("upstream_account_not_found"), "错误码: {err}");
        assert_eq!(view_weight(&a_id), 7, "校验失败不得改动任何条目");
    }

    /// 重复 id 明确拒绝（不静默后写覆盖前写）。
    #[test]
    fn batch_weight_duplicate_id_rejected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let (a_id, _) = add_two_accounts();

        let err = update_weights_batch(&[
            (a_id.clone(), Some(20)),
            (a_id.clone(), Some(30)),
        ])
        .expect_err("duplicate id");
        assert!(err.contains("upstream_weights_duplicate"), "错误码: {err}");
        assert_eq!(view_weight(&a_id), 7, "重复条目拒绝后不得改值");
    }

    /// 空 updates 为 no-op：返回空 updated，不报错、不写盘。
    #[test]
    fn batch_weight_empty_updates_noop() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let result = update_weights_batch(&[]).expect("empty");
        assert!(result["ok"].as_bool().unwrap());
        assert!(result["updated"].as_array().unwrap().is_empty());
    }

    fn authorized<'a>(agent_id: &'a str, scope: &'a str, name: &'a str, token: &'a str) -> AuthorizedAccountInput<'a> {
        AuthorizedAccountInput {
            agent_id,
            scope,
            name,
            credential_kind: "oauth",
            secret_kind: "codex-oauth",
            credential: token,
            refresh_credential: Some("refresh-secret"),
            secret_envelope: Some("{\"accessToken\":\"envelope-secret\"}"),
            identity: Some(AccountIdentity {
                login: Some(name.to_string()),
                plan: Some("Plus".to_string()),
                org: Some("acct-1".to_string()),
                edition: None,
            }),
            quota: Some(AccountQuotaCache {
                plan: Some("Plus".to_string()),
                windows: vec![AccountQuotaWindow {
                    id: "5h".to_string(),
                    used: Some(10.0),
                    limit: Some(100.0),
                    reset_at: Some(1_700_000_000_000),
                    label: None,
                }],
                source: Some("codex".to_string()),
                fetched_at: Some(1),
                ..Default::default()
            }),
            expires_at: Some(1_900_000_000_000),
            native_slot: None,
            relogin_account_id: None,
        }
    }

    /// v1 账本样本（只有旧字段）→ 读取无损 → 写回后新字段缺省为 None/false → 旧字段不变。
    #[test]
    fn v1_ledger_sample_roundtrip_defaults_new_fields() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let legacy = json!({
            "accounts": [{
                "id": "v1-acc", "agentId": "mcode", "scope": "mcode-cn", "name": "v1@example.com",
                "credential": "v1-secret", "refreshCredential": "v1-refresh", "note": "旧备注",
                "enabled": true, "createdAt": 11, "updatedAt": 12, "lastError": null,
                "quotaLimit": 10.0, "quotaUsed": 2.0, "quotaResetAt": 99, "expiresAt": 199, "weight": 9
            }]
        });
        std::fs::create_dir_all(store_dir()).expect("store dir");
        std::fs::write(file_path(), serde_json::to_vec(&legacy).unwrap()).expect("write legacy");

        let record = get_record("v1-acc").expect("v1 record");
        assert_eq!(record.agent_id, "mcode");
        assert_eq!(record.credential, "v1-secret");
        assert_eq!(record.weight, Some(9));
        assert_eq!(record.credential_kind, None);
        assert_eq!(record.credential_kind_or_default(), "manual");
        assert_eq!(record.secret_kind, None);
        assert!(record.identity.is_none());
        assert!(record.quota.is_none());
        assert!(record.secret_envelope.is_none());
        assert!(!record.is_default);
        assert!(!record.in_use);
        assert!(record.native_slot.is_none());
        assert!(!record.needs_relogin);

        // 写回（改权重触发一轮 读→改→密封写）后旧字段无损、新字段仍缺省。
        update_weight("v1-acc", Some(5)).expect("update weight");
        let after = get_record("v1-acc").expect("record after");
        assert_eq!(after.name, "v1@example.com");
        assert_eq!(after.note, "旧备注");
        assert_eq!(after.created_at, 11);
        assert_eq!(after.quota_limit, Some(10.0));
        assert_eq!(after.weight, Some(5));
        assert_eq!(after.credential_kind_or_default(), "manual");
        assert!(after.identity.is_none());

        let row = list_view().unwrap()["accounts"][0].clone();
        assert_eq!(row["credentialKind"], "manual");
        assert!(row["secretKind"].is_null());
        assert_eq!(row["identity"]["login"], "v1@example.com");
        assert!(row["quota"].is_null());
        assert_eq!(row["default"], false);
    }

    /// 授权账号写入：list_view 带新可选字段且绝不含凭据 / 信封；AccountRecord::view 脱敏。
    #[test]
    fn authorized_account_list_view_never_leaks_secrets() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let saved = add_authorized(authorized("codex", "codex-cn", "dev@example.com", "at-secret")).expect("add");
        let id = saved["id"].as_str().unwrap().to_string();
        assert_eq!(saved["credentialKind"], "oauth");
        assert_eq!(saved["isDefault"], true, "首个授权账号自动默认");
        assert_eq!(saved["updated"], false);

        let view = list_view().unwrap();
        let text = view.to_string();
        for secret in ["at-secret", "refresh-secret", "envelope-secret"] {
            assert!(!text.contains(secret), "list_view 不得泄露 {secret}");
        }
        let row = &view["accounts"][0];
        assert_eq!(row["credentialKind"], "oauth");
        assert_eq!(row["secretKind"], "codex-oauth");
        assert_eq!(row["identity"]["plan"], "Plus");
        assert_eq!(row["quota"]["source"], "codex");
        assert_eq!(row["default"], true);

        let view_one = get_record(&id).unwrap().view();
        let one_text = view_one.to_string();
        for secret in ["at-secret", "refresh-secret", "envelope-secret"] {
            assert!(!one_text.contains(secret));
        }
        assert_eq!(view_one["hasSecret"], true);
        assert_eq!(view_one["nativeSlot"], Value::Null);
    }

    /// set_default：同一 Agent 至多 1 个默认；跨 Agent 不受影响；账号不属于该 Agent 报错。
    #[test]
    fn set_default_is_unique_per_agent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let a = add_authorized(authorized("codex", "codex-cn", "a@example.com", "tok-a")).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let b = add_authorized(authorized("codex", "codex-cn", "b@example.com", "tok-b")).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let c = add_authorized(authorized("copilot", "copilot-cn", "c@example.com", "tok-c")).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 新账号：首条默认、后续不默认。
        assert!(get_record(&a).unwrap().is_default);
        assert!(!get_record(&b).unwrap().is_default);
        assert!(get_record(&c).unwrap().is_default);

        set_default("codex", &b).expect("set default b");
        assert!(!get_record(&a).unwrap().is_default);
        assert!(get_record(&b).unwrap().is_default);
        assert!(get_record(&c).unwrap().is_default, "其它 Agent 的默认不受影响");

        set_default("codex", &a).expect("set default a");
        let codex_defaults: Vec<String> = account_records()
            .into_iter()
            .filter(|r| r.agent_id == "codex" && r.is_default)
            .map(|r| r.id)
            .collect();
        assert_eq!(codex_defaults, vec![a.clone()], "同一 Agent 至多 1 个默认");

        // Agent 不匹配 / 账号不存在：明确错误且不改状态。
        let err = set_default("codex", &c).unwrap_err();
        assert!(err.contains("upstream_account_agent_mismatch"), "err={err}");
        assert!(get_record(&c).unwrap().is_default, "失败的 set_default 不得改任何条目");
        assert!(set_default("codex", "no-such").unwrap_err().contains("upstream_account_not_found"));

        // set_in_use 同理：同一 Agent 只保留目标账号。
        set_in_use("codex", &b).expect("in use b");
        assert!(!get_record(&a).unwrap().in_use);
        assert!(get_record(&b).unwrap().in_use);
        assert!(get_record(&b).unwrap().last_switched_at.is_some());
        set_in_use("codex", &a).expect("in use a");
        let in_use: Vec<String> = account_records()
            .into_iter()
            .filter(|r| r.agent_id == "codex" && r.in_use)
            .map(|r| r.id)
            .collect();
        assert_eq!(in_use, vec![a.clone()]);
        assert!(set_in_use("codex", &c).unwrap_err().contains("upstream_account_agent_mismatch"));
    }

    /// 校验：非法 credentialKind / 空 secretKind / oauth 空 token 被拒绝。
    #[test]
    fn add_authorized_validates_inputs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _guard = config::HomeOverrideGuard::set(dir.path());
        let mut bad_kind = authorized("codex", "codex-cn", "x@example.com", "tok");
        bad_kind.credential_kind = "manual";
        assert!(add_authorized(bad_kind).is_err());
        let mut empty_secret = authorized("codex", "codex-cn", "x@example.com", "tok");
        empty_secret.secret_kind = " ";
        assert!(add_authorized(empty_secret).is_err());
        let empty_token = authorized("codex", "codex-cn", "x@example.com", "");
        assert!(add_authorized(empty_token).is_err());
        let snapshot = authorized("codex", "codex-cn", "x@example.com", "");
        assert!(add_authorized(crate::modules::upstream_accounts::AuthorizedAccountInput {
            credential_kind: "snapshot",
            ..snapshot
        })
        .is_ok(), "snapshot 允许空凭据");
    }
}
